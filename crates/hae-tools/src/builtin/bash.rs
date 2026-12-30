use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use hae_protocol::{ToolDefinition, keys};
use process_wrap::tokio::CommandWrap;
#[cfg(windows)]
use process_wrap::tokio::KillOnDrop;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::{Capture, Captured, PermissionAsk, Tool, ToolContext, ToolError, ToolOutput};

mod permission;

use permission::Analysis;
pub use permission::{INTERPRETER_INPUT, UNPARSED, shell_words, without_messages, without_text};

/// The patterns the permission ask of `command` carries (one per simple command, then the
/// [`UNPARSED`] / [`INTERPRETER_INPUT`] markers), for reading a stored call without running it
/// (`hae trace replay`). A heredoc the shell cannot close gives [`UNPARSED`].
pub fn command_patterns(command: &str) -> Vec<String> {
    match permission::analyze(command) {
        Analysis::Ask { patterns, .. } | Analysis::SyntaxError { patterns } => patterns,
        Analysis::Unterminated => vec![UNPARSED.into()],
    }
}

/// `bash`: `$SHELL -c` (non-interactive, stdin null, merged stdout+stderr), default timeout
/// 120 s, process-group kill on timeout/cancel, tail truncation. Permission `bash` with one
/// pattern per simple command, nested ones included (see `permission`); `always` = command
/// prefix + ` *`.
pub struct BashTool;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BashArgs {
    /// The command to execute
    pub command: String,
    /// Optional timeout in milliseconds
    pub timeout: Option<u64>,
    /// The working directory to run the command in. Defaults to the current directory. Use this instead of 'cd' commands.
    pub workdir: Option<String>,
    /// Clear, concise description of what this command does in 5-10 words
    pub description: Option<String>,
}

/// In the metadata of a command's ask, `false`: the folder it runs in was not asked about apart, so
/// no rule or earlier yes for the command alone answers it.
pub const FOLDER_ASKED: &str = "folder_asked";

const DEFAULT_TIMEOUT_MS: u64 = 120_000;
const MAX_METADATA_CHARS: usize = 30_000;

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
Executes a given bash command with optional timeout, ensuring proper handling and security measures.

All commands run in the current working directory by default. Use the `workdir` parameter if you need to run a command in a different directory. AVOID using `cd <directory> && <command>` patterns - use `workdir` instead.

IMPORTANT: This tool is for terminal operations like git, npm, docker, etc. DO NOT use it for file operations (reading, writing, editing, searching, finding files) - use the specialized tools for this instead.

Before executing the command, please follow these steps:

1. Directory Verification:
   - If the command will create new directories or files, first use `ls` to verify the parent directory exists and is the correct location
   - For example, before running \"mkdir foo/bar\", first use `ls foo` to check that \"foo\" exists and is the intended parent directory

2. Command Execution:
   - Always quote file paths that contain spaces with double quotes (e.g., rm \"path with spaces/file.txt\")
   - After ensuring proper quoting, execute the command.
   - Capture the output of the command.

Usage notes:
  - The command argument is required.
  - You can specify an optional timeout in milliseconds. If not specified, commands will time out after 120000ms.
  - If the output exceeds 2000 lines or 51200 bytes, it will be truncated and the full output will be written to a file. You can use Read with offset/limit to read specific sections or Grep to search the full content. Do NOT use `head`, `tail`, or other truncation commands to limit output; the full output will already be captured to a file for more precise searching.
  - Avoid using Bash with the `find`, `grep`, `cat`, `head`, `tail`, `sed`, `awk`, or `echo` commands, unless explicitly instructed or when these commands are truly necessary for the task. Instead, always prefer using the dedicated tools for these commands:
    - File search: Use Glob (NOT find or ls)
    - Content search: Use Grep (NOT grep or rg)
    - Read files: Use Read (NOT cat/head/tail)
    - Edit files: Use Edit (NOT sed/awk)
    - Write files: Use Write (NOT echo >/cat <<EOF)
    - Communication: Output text directly (NOT echo/printf)
  - When issuing multiple commands:
    - If the commands are independent and can run in parallel, make multiple bash tool calls in a single message.
    - If the commands depend on each other and must run sequentially, use a single Bash call with '&&' to chain them together.
    - Use ';' only when you need to run commands sequentially but don't care if earlier commands fail
    - DO NOT use newlines to separate commands (newlines are ok in quoted strings)
  - Heredocs: quote the delimiter (`<<'EOF'`) unless the body must expand variables; never put a heredoc inside `$(...)`. To run a script, write it to a file with Write and run the file, instead of feeding it to `python3 -`, `sh` or `node` on stdin.

# Git and GitHub
- Only commit, amend, push, or create PRs when explicitly requested.
- Before committing, inspect `git status`, `git diff`, and `git log --oneline -10`; stage only intended files and never commit secrets.
- Pass a commit message through a quoted heredoc on stdin: `git commit -F - <<'EOF'` then the message lines, then `EOF`. Do not use `git commit -m \"$(cat <<'EOF' ...)\"`.
- Do not update git config, skip hooks, use interactive `-i`, force-push, or create empty commits unless explicitly requested.
";

/// Commands whose permission prefix spans 2 tokens (`git commit -m x` → `git commit *`).
const ARITY_2: &[&str] = &[
    "git",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "cargo",
    "docker",
    "brew",
    "go",
    "pip",
    "pip3",
    "uv",
    "kubectl",
    "gh",
    "make",
    "poetry",
    "deno",
    "rustup",
    "systemctl",
    "apt",
    "apt-get",
];
/// T10-004: "always" is offered only for these programs (or program and subcommands), whose
/// operands name no command to run: read-only tools, and build, test and dependency shapes. A
/// build runs the project's own code and toolchain config, which is what approving it means;
/// tools with an option that runs a given command (`find -exec`, `go test -exec`, `make -f`,
/// `rg --pre`, `sort --compress-program`, `awk`, `sed`, `git rebase -x`) are left out, as is
/// every wrapper, runner and precommand modifier.
const ALWAYS: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "grep",
    "pwd",
    "echo",
    "which",
    "file",
    "stat",
    "du",
    "df",
    "tree",
    "diff",
    "cut",
    "uniq",
    "tr",
    "basename",
    "dirname",
    "realpath",
    "date",
    "cd",
    "mkdir",
    "git status",
    "git diff",
    "git log",
    "git show",
    "git branch",
    "git add",
    "git commit",
    "git rev-parse",
    "git ls-files",
    "cargo build",
    "cargo check",
    "cargo test",
    "cargo clippy",
    "cargo fmt",
    "cargo doc",
    "npm test",
    "npm install",
    "npm ci",
    "npm run",
    "pnpm test",
    "pnpm install",
    "pnpm run",
    "yarn test",
    "yarn install",
    "yarn run",
    "bun test",
    "bun install",
    "bun run",
    "uv sync",
    "pip install",
    "pip3 install",
    "docker build",
    "docker compose up",
    "docker compose down",
    "docker compose build",
    "docker compose ps",
    "docker compose logs",
];
/// Prefixes spanning 3 tokens (`npm run dev` → `npm run dev *`).
const ARITY_3: &[&str] = &[
    "npm run",
    "pnpm run",
    "yarn run",
    "bun run",
    "docker compose",
];

impl Tool for BashTool {
    fn name(&self) -> &str {
        "bash"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<BashArgs>("bash", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let args: BashArgs = super::parse(args)?;
            let workdir = match &args.workdir {
                Some(dir) => super::resolve(&ctx, dir),
                None => ctx.cwd.clone(),
            };
            if !workdir.is_dir() {
                let hint = match &args.workdir {
                    Some(dir) if !workdir.exists() => {
                        super::did_you_mean(&ctx, dir, &workdir).await
                    }
                    _ => String::new(),
                };
                return Err(ToolError::Failed(format!(
                    "workdir is not a directory: {}{hint}",
                    workdir.display()
                )));
            }
            // With no project the folder is judged beside the command, below (SIDEBAR.md R9), and the
            // ask names where it really is.
            let workdir = if ctx.no_project {
                (workdir.canonicalize()).map_err(|e| super::io_error(&workdir, e))?
            } else {
                super::check_external(&ctx, &workdir, true).await?;
                workdir
            };
            let (patterns, always) = match permission::analyze(&args.command) {
                Analysis::Ask { patterns, always } => (patterns, always),
                // A heredoc the shell cannot close: refused unasked, as no pattern can force a
                // prompt past an allow rule.
                Analysis::Unterminated => return Err(unterminated(None)),
                // tree-sitter's grammar has gaps, so the shell decides: its syntax error is
                // refused, anything it accepts asks (fail closed, never allowed by a command rule).
                Analysis::SyntaxError { patterns } => {
                    if let Some(error) = syntax_error(&args.command).await {
                        return Err(unterminated(Some(error)));
                    }
                    (patterns, false)
                }
            };
            let folder = (ctx.no_project)
                .then(|| super::external_ask(&ctx, &workdir, true))
                .flatten();
            if patterns.is_empty() {
                if let Some(folder) = folder {
                    ctx.permissions.ask(folder).await?;
                }
            } else {
                let mut always: Vec<String> = if always {
                    patterns.iter().filter_map(|p| always_pattern(p)).collect()
                } else {
                    Vec::new()
                };
                always.dedup();
                let mut metadata =
                    json!({ "command": args.command, "description": args.description });
                // T108-001: the gate reads the command's words from the folder it runs in.
                if ctx.no_project || workdir != ctx.project_root {
                    metadata["workdir"] = workdir.to_string_lossy().into();
                }
                let mut ask = PermissionAsk {
                    permission: keys::BASH.to_owned(),
                    patterns,
                    always,
                    metadata,
                };
                if let Some(folder) = folder {
                    if ctx.permissions.would_ask(&folder)? && ctx.permissions.would_ask(&ask)? {
                        // One question for both: it stays one whatever is allowed meanwhile.
                        ask.metadata[FOLDER_ASKED] = false.into();
                    } else {
                        ctx.permissions.ask(folder).await?;
                    }
                }
                ctx.permissions.ask(ask).await?;
            }

            let timeout_ms = args.timeout.unwrap_or(DEFAULT_TIMEOUT_MS);
            let run = run(&args.command, &workdir, timeout_ms, &ctx).await?;
            let Captured {
                mut text,
                truncated,
                preview,
            } = run.output;
            if text.is_empty() {
                text = "(no output)".into();
            }
            let mut output = text;
            if run.timed_out {
                output.push_str(&format!(
                    "\n\n<shell_metadata>\nshell tool terminated command after exceeding timeout {timeout_ms} ms. If this command is expected to take longer and is not waiting for interactive input, retry with a larger timeout value in milliseconds.\n</shell_metadata>"
                ));
                if run.left {
                    output.push_str(
                        "\nSomething the command started left its group and could not be stopped: \
                         it may still be running. Tell the person.",
                    );
                }
            } else if let Some(code) = run.exit.filter(|c| *c != 0) {
                // Metadata alone left the model reading failed builds as success (hard-baseline).
                output.push_str(&format!("\n<exit code {code}>"));
            } else if let Some(signal) = run.signal {
                output.push_str(&format!("\n<killed by signal {signal}>"));
            }
            let under_policy = matches!(
                hae_config::child::isolation(),
                Some(hae_config::child::Mode::Full | hae_config::child::Mode::ProcessOnly(_))
            );
            if let Some(hint) = self_sandbox_hint(&output, under_policy) {
                output.push('\n');
                output.push_str(hint);
            }
            if under_policy && env_refused(&output) {
                output.push_str(ENV_HINT);
                // git's own words when it stops at a tracked `.env` file that changed.
                if output.contains("fatal: cannot hash") || output.contains("unable to index file")
                {
                    output.push_str(ENV_GIT_HINT);
                }
            }
            Ok(ToolOutput {
                title: args.description.unwrap_or_else(|| args.command.clone()),
                output,
                metadata: json!({
                    "output": preview,
                    "exit": run.exit,
                    "truncated": truncated,
                    "timedOut": run.timed_out,
                }),
            })
        })
    }
}

struct RunResult {
    output: Captured,
    exit: Option<i32>,
    /// The signal that ended the shell, when it did not exit (unix only).
    signal: Option<i32>,
    timed_out: bool,
    /// The stop could not reach everything the command started.
    left: bool,
}

async fn run(
    command: &str,
    workdir: &std::path::Path,
    timeout_ms: u64,
    ctx: &ToolContext,
) -> Result<RunResult, ToolError> {
    #[cfg(unix)]
    let started = Instant::now();
    let (shell, flag) = shell();
    let child_env = ctx.permissions.child_env(workdir);
    let reads = ctx.permissions.env_reads();
    let mut cmd = CommandWrap::from(hae_config::child::command_reading(&shell, &reads));
    {
        let c = cmd.command_mut();
        c.arg(flag)
            .arg(command)
            .current_dir(workdir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in crate::hidden_from_children() {
            c.env_remove(name);
        }
        for (name, value) in &child_env {
            match value {
                Some(value) => c.env(name, value),
                None => c.env_remove(name),
            };
        }
    }
    // T54B: no controlling terminal (`hae_config::child`); its pid is its group id.
    #[cfg(unix)]
    cmd.wrap(hae_config::child::OwnGroup);
    // T114: on unix `hae_config::tree` stops the command, `KillOnDrop` would end the shell alone.
    #[cfg(windows)]
    cmd.wrap(process_wrap::tokio::JobObject).wrap(KillOnDrop);
    let mut child = cmd
        .spawn()
        .map_err(|e| ToolError::Failed(format!("failed to start {shell}: {e}")))?;

    // Declared after `child`: a dropped call (Esc, a Steer) stops the tree while the shell is there.
    #[cfg(unix)]
    let mut running = hae_config::tree::Running::new(child.id());
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        running.output(child.stdout().as_ref().map(AsFd::as_fd));
        running.output(child.stderr().as_ref().map(AsFd::as_fd));
    }
    // stdout and stderr are captured into one buffer as chunks arrive (T21-001: bounded by the
    // output limits). Taking it when the call returns seals it: a background job's later output is
    // still drained, but not kept.
    let buffer = Arc::new(Mutex::new(Some(Capture::new(&ctx.limits, &ctx.spill_dir))));
    let progress = Arc::new(AtomicUsize::new(0));
    let readers = [
        child
            .stdout()
            .take()
            .map(|s| pump(s, buffer.clone(), progress.clone())),
        child
            .stderr()
            .take()
            .map(|s| pump(s, buffer.clone(), progress.clone())),
    ];
    let mut readers: Vec<_> = readers.into_iter().flatten().collect();

    let (mut timed_out, mut cancelled) = (false, false);
    let status = {
        let finished = async {
            // The shell alone: `child.wait()` also waits for background jobs in the group.
            let status = child.inner_mut().wait().await;
            // A background job (`server &`) can hold the pipes open, so a reader is given a
            // grace period: it ends at EOF, or after 250 ms in which no byte was read (a reader
            // still draining what the shell wrote before it exited is not cut off under load).
            for reader in &mut readers {
                loop {
                    let seen = progress.load(Ordering::Relaxed);
                    if tokio::time::timeout(Duration::from_millis(250), &mut *reader)
                        .await
                        .is_ok()
                        || progress.load(Ordering::Relaxed) == seen
                    {
                        break;
                    }
                }
            }
            #[cfg(unix)]
            if let Some(left) = running.ended() {
                let job = hae_config::tree::Job {
                    session: ctx.session_id.clone(),
                    number: 0,
                    command: first_line(command).to_owned(),
                    started,
                };
                hae_config::tree::keep(left, Some(job));
            }
            status
        };
        tokio::select! {
            status = finished => Some(status),
            () = tokio::time::sleep(Duration::from_millis(timeout_ms)) => {
                timed_out = true;
                None
            }
            () = ctx.cancel.cancelled() => {
                cancelled = true;
                None
            }
        }
    };
    let mut left = false;
    let status = match status {
        Some(status) => status.ok(),
        None => {
            // A cancelled call leaves the stop to its thread; a timeout's result waits for it.
            #[cfg(unix)]
            if let Some(stop) = running.stop()
                && timed_out
            {
                let survivors = tokio::task::spawn_blocking(|| stop.join()).await;
                left = !matches!(survivors, Ok(Ok(pids)) if pids.is_empty());
            }
            #[cfg(windows)]
            let _ = child.start_kill();
            let status = tokio::time::timeout(Duration::from_secs(1), child.wait())
                .await
                .ok()
                .and_then(Result::ok);
            // Grandchildren in other groups may keep the pipes open; don't wait on them.
            for reader in &mut readers {
                left |= tokio::time::timeout(Duration::from_millis(500), reader)
                    .await
                    .is_err();
            }
            readers.iter().for_each(tokio::task::JoinHandle::abort);
            status
        }
    };
    if cancelled {
        return Err(ToolError::Cancelled);
    }
    let taken = buffer.lock().unwrap_or_else(|e| e.into_inner()).take();
    let output = match taken {
        Some(capture) => capture
            .finish(MAX_METADATA_CHARS)
            .map_err(|e| ToolError::Failed(format!("cannot save full output: {e}")))?,
        None => Captured::default(),
    };
    Ok(RunResult {
        output,
        exit: status.and_then(|s| s.code()),
        signal: status.and_then(signal),
        timed_out,
        left: timed_out && left,
    })
}

#[cfg(unix)]
fn signal(status: std::process::ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&status)
}

#[cfg(not(unix))]
fn signal(_status: std::process::ExitStatus) -> Option<i32> {
    None
}

/// Stops the background jobs that `bash` left running (and what a dropped call is still stopping),
/// at `hae`'s exit: `hae_config::tree`.
#[cfg(unix)]
pub async fn stop_background_jobs() {
    let _ = tokio::task::spawn_blocking(hae_config::tree::stop_background).await;
}

/// Windows: background jobs share a job object with their shell; nothing is tracked here.
#[cfg(not(unix))]
pub async fn stop_background_jobs() {}

/// A command that `bash` left running (`/tasks`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundJob {
    /// Its number in its chat, never given again: a button drawn earlier stops its own or nothing.
    pub number: u32,
    /// The first line of the command, as the model wrote it.
    pub command: String,
    pub started: Instant,
}

#[cfg(unix)]
impl From<hae_config::tree::Job> for BackgroundJob {
    fn from(job: hae_config::tree::Job) -> Self {
        Self {
            number: job.number,
            command: job.command,
            started: job.started,
        }
    }
}

/// What the `bash` calls of the session `chat`, and of its subagents' sessions `children`, left
/// running and still runs. Windows: nothing is tracked.
pub fn background_jobs(chat: &str, children: &[String]) -> Vec<BackgroundJob> {
    #[cfg(unix)]
    let jobs = hae_config::tree::jobs(chat, children);
    #[cfg(not(unix))]
    let jobs: Vec<BackgroundJob> = {
        let _ = (chat, children);
        Vec::new()
    };
    jobs.into_iter().map(Into::into).collect()
}

/// Stops one of [`background_jobs`]: the job and the pids that did not end, or `None` when no job
/// of this chat that still runs has the number. Blocks for at most some seconds.
pub fn stop_background_job(
    chat: &str,
    children: &[String],
    number: u32,
) -> Option<(BackgroundJob, Vec<i32>)> {
    #[cfg(unix)]
    return hae_config::tree::stop_job(chat, children, number)
        .map(|(job, left)| (job.into(), left));
    #[cfg(not(unix))]
    {
        let _ = (chat, children, number);
        None
    }
}

/// What the ended subagent `child` left running is `chat`'s.
pub fn adopt_background_jobs(child: &str, chat: &str) {
    #[cfg(unix)]
    hae_config::tree::adopt(child, chat);
    #[cfg(not(unix))]
    let _ = (child, chat);
}

#[cfg(unix)]
fn first_line(command: &str) -> &str {
    command.trim().lines().next().unwrap_or_default()
}

fn pump(
    mut source: impl AsyncRead + Unpin + Send + 'static,
    buffer: Arc<Mutex<Option<Capture>>>,
    progress: Arc<AtomicUsize>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut chunk = [0u8; 8192];
        // Reads to EOF even when sealed, so the job is not SIGPIPEd; sealed bytes are dropped.
        while let Ok(n @ 1..) = source.read(&mut chunk).await {
            progress.fetch_add(n, Ordering::Relaxed);
            let mut sink = buffer.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(capture) = sink.as_mut() {
                capture.push(&chunk[..n]);
            }
        }
    })
}

/// `$SHELL` when it is bash or zsh, else `bash` from `PATH` (`cmd /C` on Windows). The permission
/// check reads commands as bash does; dash and other `sh`s split some words differently (T8-004).
fn shell() -> (String, &'static str) {
    if cfg!(windows) {
        return ("cmd".into(), "/C");
    }
    let shell = std::env::var("SHELL").ok().filter(|s| {
        std::path::Path::new(s)
            .file_name()
            .is_some_and(|n| n == "bash" || n == "zsh")
    });
    (shell.unwrap_or_else(|| "bash".into()), "-c")
}

fn unterminated(detail: Option<String>) -> ToolError {
    let detail = detail.map(|d| format!(" ({d})")).unwrap_or_default();
    ToolError::Failed(format!(
        "unterminated quote or heredoc, or another syntax error{detail}: the command was not run"
    ))
}

/// The shell's own syntax check (`-n`: read, do not execute). `Some(message)` when it rejects
/// `command`; `None` when it accepts it or the check cannot run.
async fn syntax_error(command: &str) -> Option<String> {
    let (shell, flag) = shell();
    if cfg!(windows) {
        return None;
    }
    // T54-017, `[SA3]` (SB0): the syntax check starts a program as well, so through the launcher
    // and its policy, as the command itself.
    let mut check = hae_config::child::command(&shell);
    for name in crate::hidden_from_children() {
        check.env_remove(name);
    }
    let check = check
        .args(["-n", flag, command])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(5), check)
        .await
        .ok()?
        .ok()?;
    // 126 and 127: the launcher could not start the shell, so the check did not run.
    if matches!(out.status.code(), Some(126 | 127)) {
        return None;
    }
    (!out.status.success()).then(|| {
        let stderr = String::from_utf8_lossy(&out.stderr);
        stderr.lines().next().unwrap_or("").trim().to_string()
    })
}

/// `git commit -m x` → `git commit *`; `ls -la` → `ls *`. `None` unless the program and
/// subcommand are on [`ALWAYS`] and the prefix is plain words: anything else (a wrapper, an
/// assignment, an option before the subcommand, quoting, an expansion, a wildcard) could store a
/// rule that allows other commands.
fn always_pattern(command: &str) -> Option<String> {
    // The shell's blanks only: `ls\u{a0}-l` is one program to it (T8-009).
    let tokens: Vec<&str> = command
        .split([' ', '\t', '\n'])
        .filter(|t| !t.is_empty())
        .collect();
    // Names compared in lower case, as a case-insensitive file system finds them (T8-007).
    let mut words: Vec<String> = tokens.iter().map(|t| t.to_lowercase()).collect();
    let program = words.first()?.rsplit('/').next()?.to_string();
    words[0] = program.clone();
    let two = format!("{program} {}", words.get(1).map_or("", String::as_str));
    let arity = if ARITY_3.contains(&two.as_str()) {
        3
    } else if ARITY_2.contains(&program.as_str()) {
        2
    } else {
        1
    };
    let prefix = tokens.get(..arity)?;
    // The program may be a path (`./x`, `g++`); a subcommand is a plain name (not `+nightly`).
    let program_ok = prefix[0]
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._/+-".contains(&b));
    let subcommands_ok = prefix[1..].iter().all(|t| {
        t.starts_with(|c: char| c.is_ascii_alphanumeric())
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    });
    let listed = [arity.min(2), arity]
        .iter()
        .any(|&n| ALWAYS.contains(&words[..n].join(" ").as_str()));
    (listed && program_ok && subcommands_ok).then(|| format!("{} *", prefix.join(" ")))
}

/// SB1 `[SA13]`: a program that sandboxes itself (SwiftPM, Chromium) fails inside the isolation
/// with this text (M9); the result then says why and what to do, once. SwiftPM's macro plugins
/// (`@Test` of swift-testing) fail without it: "external macro implementation type … could not be
/// found" (measured, Swift 6.4: `swift test` inside, the same package passing outside).
fn self_sandbox_hint(output: &str, under_policy: bool) -> Option<&'static str> {
    let sandboxed = output.contains("sandbox_apply: Operation not permitted")
        // T104, Linux: bubblewrap and `unshare -m`, at their first mount.
        || output.contains("bwrap: Failed to make / slave: Operation not permitted")
        || output.contains("filesystem propagation: Operation not permitted")
        || (output.contains("external macro implementation type")
            && output.contains("could not be found"));
    (under_policy && sandboxed).then_some(
        "This program tried to sandbox itself, which the isolation does not allow. Use its own \
         switch (SwiftPM: `--disable-sandbox`; Chromium: `--no-sandbox`).",
    )
}

/// T95-001: what a command that ran into a closed `.env` file tells the model. T95-008: in a run
/// with nobody to ask, asking gains nothing, so it says that first.
const ENV_HINT: &str = "\nCommands cannot read or change .env files here unless the person allows it. \
    Go on without it and say in your answer what you needed. Only if the person is here to answer: a \
    command that names the file asks them; in an unattended run that is refused. Do not try to reach it \
    another way.";

/// T95-014: git needs the lines of a changed file for its diff, and stops at the first it cannot read.
const ENV_GIT_HINT: &str = "\ngit stopped at such a file and showed nothing of the others. Leave the \
    .env files out: `git diff -- ':(top)' ':(top,exclude,icase)*.env' ':(top,exclude,icase)*.env.*'` \
    (the same after `git add -A --`).";

/// Whether a line of `output` says a `.env` file was refused, as the usual programs word it.
fn env_refused(output: &str) -> bool {
    output
        .lines()
        .filter(|l| l.to_ascii_lowercase().contains("operation not permitted"))
        .flat_map(|l| l.split(|c: char| c.is_whitespace() || "'\"`:,()".contains(c)))
        .any(hae_config::guarded_read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_env_file_is_told_from_any_other_refusal() {
        for refused in [
            "grep: ./.env: Operation not permitted",
            "PermissionError: [Errno 1] Operation not permitted: '.env'",
            "Error: EPERM: operation not permitted, open '/w/app/.env.local'",
        ] {
            assert!(env_refused(refused), "{refused}");
        }
        for other in [
            "cat: /x/keys.json: Operation not permitted",
            "wrote .env\nps: Operation not permitted",
            "see .env.example",
        ] {
            assert!(!env_refused(other), "{other}");
        }
    }

    #[test]
    fn a_program_that_sandboxes_itself_gets_the_hint_only_under_the_policy() {
        let failed = "error: sandbox-exec: sandbox_apply: Operation not permitted\n<exit code 1>";
        let hint = self_sandbox_hint(failed, true).unwrap();
        assert!(hint.contains("--disable-sandbox") && hint.contains("--no-sandbox"));
        assert_eq!(self_sandbox_hint(failed, false), None);
        assert_eq!(self_sandbox_hint("Build complete!", true), None);
        let macro_failed = "error: external macro implementation type \
            'TestingMacros.TestDeclarationMacro' could not be found for macro 'Test'; plugin for \
            module 'TestingMacros' not found";
        assert_eq!(self_sandbox_hint(macro_failed, true), Some(hint));
    }

    /// T3-003: after the buffer is taken, a pipe is still read to EOF (no SIGPIPE) but nothing is kept.
    #[tokio::test]
    async fn pump_keeps_nothing_once_the_buffer_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let limits = crate::OutputLimits::default();
        let buffer = Arc::new(Mutex::new(Some(Capture::new(&limits, dir.path()))));
        pump(
            std::io::Cursor::new(b"kept".to_vec()),
            buffer.clone(),
            Arc::default(),
        )
        .await
        .unwrap();
        let output = buffer.lock().unwrap().take().unwrap().finish(10).unwrap();
        assert_eq!(output.text, "kept");
        pump(
            std::io::Cursor::new(vec![b'x'; 1 << 20]),
            buffer.clone(),
            Arc::default(),
        )
        .await
        .unwrap();
        assert!(buffer.lock().unwrap().is_none());
    }

    #[test]
    fn always_patterns_keep_the_command_prefix() {
        assert_eq!(always_pattern("git commit -m x").unwrap(), "git commit *");
        assert_eq!(
            always_pattern("npm run dev --port 1").unwrap(),
            "npm run dev *"
        );
        assert_eq!(always_pattern("ls -la").unwrap(), "ls *");
        assert_eq!(always_pattern("* x"), None);
        // T7-006: never a wrapper, an assignment, or a multi-level command without its subcommand.
        for command in [
            "sudo ls",
            "/usr/bin/env ls",
            "coproc ls",
            "B=2 ls",
            "git",
            "/usr/bin/git -C x status",
            "npm run --x",
            "'ls' x",
            "l\\s x",
            "${x}ls a",
            "cargo +nightly build",
            "git --no-pager log",
            "go ./... test",
            "watch ls",
            // T8-006: program runners and remote or container exec.
            "uv run pytest",
            "npx tsc",
            "docker compose exec app sh",
            "ssh host ls",
            // T8-007: names compared in lower case.
            "SUDO ls",
            "/usr/bin/ENV ls",
            // T8-009: only space, tab and newline split words.
            "ls\u{a0}-l",
            "git\u{3000}status x",
            // T10-004: only listed programs and subcommands; never a modifier, runner or exec shape.
            "noglob ls x",
            "- ls",
            "npm x tsc",
            "docker container exec c ls",
            "git bisect start",
            "git submodule status",
            "mise exec -- ls",
            "su -c ls",
            "find . -name x",
            "go test ./...",
            "make test",
            "sh -c x",
        ] {
            assert_eq!(always_pattern(command), None, "{command:?}");
        }
        assert_eq!(always_pattern("/bin/ls -l").unwrap(), "/bin/ls *");
        assert_eq!(always_pattern("docker build .").unwrap(), "docker build *");
        assert_eq!(always_pattern("uv sync").unwrap(), "uv sync *");
        assert_eq!(always_pattern("cargo test -p x").unwrap(), "cargo test *");
    }
}
