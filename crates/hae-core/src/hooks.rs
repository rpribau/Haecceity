//! User hooks (docs/design/V0.1-EXTENSIONS.md §B4): `sh -c` commands run on engine events.
//! A hook gets one JSON object on stdin and decides with its exit code: 0 proceeds, 2 blocks
//! (or appends, or continues the turn), anything else is a failure that never blocks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hae_config::child::Class;
use hae_config::{Config, HookConfig, HookEvent};
use process_wrap::tokio::CommandWrap;
#[cfg(windows)]
use process_wrap::tokio::KillOnDrop;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use crate::wildcard_match;

/// Bytes kept of a hook's stdout and of its stderr; the rest is read and discarded.
const OUTPUT_CAP: usize = 10 * 1024;

/// How long a finished hook's pipes stay open for reading. The output the hook wrote before it exited is read
/// whatever the load; this only bounds a job that still holds a pipe open, and what it read by then is kept.
/// (The bash tool keeps 250 ms: its output after the call returns is not kept, and tests pin that window.)
const PIPE_GRACE: Duration = Duration::from_secs(2);

/// What a hook run decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HookOutcome {
    /// Exit 0.
    Proceed,
    /// Exit 2, with its trimmed stderr.
    Block(String),
    /// Any other exit, a signal, a timeout, an interrupt or a spawn error: the reason.
    Failed(String),
}

#[derive(Debug)]
pub(crate) struct HookRun {
    pub outcome: HookOutcome,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    /// The signal that killed the shell, when one did (not on timeout or interrupt).
    pub signal: Option<i32>,
    pub duration_ms: u64,
    /// Up to [`OUTPUT_CAP`] bytes, `[truncated]` noted.
    pub stdout: String,
}

/// The enabled hooks of a session.
pub(crate) struct Hooks {
    hooks: BTreeMap<String, HookConfig>,
    /// `verify.command` in hook form (`turn_end`, `verify.timeout_ms`), run by the same runner,
    /// and whether a project layer set it (then it runs only while approved, TR2); `None`
    /// without one or with `verify.report` off (there is no verdict to decide).
    check: Option<(HookConfig, bool)>,
    /// Project hooks: each runs only while the trust state approves its current definition.
    project: BTreeSet<String>,
    /// Where they run: the project folder, or the home in a chat with no folder.
    dir: PathBuf,
    no_project: bool,
    /// Changed by [`Hooks::set_session`] when the engine switches sessions (CM6).
    session_id: Mutex<String>,
    /// The key's variables (`LoadedConfig::key_names`): removed from every hook's environment
    /// (a hook never needs the key).
    hidden_env: Vec<String>,
    /// SB4a: hook ids the person runs outside the isolation (`isolation.outside`, `hook:<id>`).
    outside: Vec<String>,
}

impl Hooks {
    pub fn from_config(
        config: &Config,
        project_hooks: &BTreeSet<String>,
        project_verify: bool,
        hidden_env: &BTreeSet<String>,
        dir: &Path,
        session_id: &str,
    ) -> Self {
        let hooks: BTreeMap<_, _> = config
            .hooks
            .iter()
            .filter(|(_, h)| h.enabled)
            .map(|(id, h)| (id.clone(), h.clone()))
            .collect();
        let project = hooks
            .keys()
            .filter(|id| project_hooks.contains(*id))
            .cloned()
            .collect();
        let verify = &config.verify;
        let check = (verify.command.clone())
            .filter(|_| verify.report)
            .map(|command| {
                let hook = HookConfig {
                    event: HookEvent::TurnEnd,
                    command,
                    tools: None,
                    timeout_ms: verify.timeout_ms,
                    enabled: true,
                    plugin_dir: None,
                };
                (hook, project_verify)
            });
        Self {
            hooks,
            check,
            project,
            dir: dir.to_path_buf(),
            no_project: false,
            session_id: Mutex::new(session_id.to_owned()),
            hidden_env: hidden_env.iter().cloned().collect(),
            outside: (config.isolation).outside_of("hook", config.hooks.keys(), project_hooks),
        }
    }

    /// In a chat with no folder: they run in `home` and get no `HAE_PROJECT_DIR` (SIDEBAR.md
    /// [S104]); there is no project to check either.
    pub fn with_no_project(self, home: &Path) -> Self {
        Self {
            dir: home.to_path_buf(),
            no_project: true,
            check: None,
            ..self
        }
    }

    /// The engine switched to session `id` (CM6); approvals are kept.
    pub fn set_session(&self, id: &str) {
        *self.session_id.lock().unwrap_or_else(|e| e.into_inner()) = id.to_owned();
    }

    fn session_id(&self) -> String {
        self.session_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// A project layer defines hook `id`.
    pub fn is_project(&self, id: &str) -> bool {
        self.project.contains(id)
    }

    /// Every project hook, in id order.
    pub fn project_hooks(&self) -> Vec<(String, HookConfig)> {
        (self.project.iter())
            .map(|id| (id.clone(), self.hooks[id].clone()))
            .collect()
    }

    /// The project and plugin files `hook`'s command names, with their hashes; `$HAE_PROJECT_DIR`
    /// and `$HAE_PLUGIN_DIR` read as the run sets them.
    pub fn files(&self, hook: &HookConfig) -> BTreeMap<String, String> {
        let project = self.dir.to_string_lossy();
        let plugin = hook.plugin_dir.as_ref().map(|d| d.to_string_lossy());
        let mut vars = Vec::new();
        if !self.no_project {
            vars.push(("HAE_PROJECT_DIR", project.as_ref()));
        }
        let mut dirs = vec![self.dir.as_path()];
        if let (Some(dir), Some(name)) = (&hook.plugin_dir, &plugin) {
            vars.push(("HAE_PLUGIN_DIR", name.as_ref()));
            dirs.push(dir);
        }
        crate::permission::bound_files(&hook.command, &self.dir, &dirs, &vars)
    }

    /// The declared check and whether a project layer set it.
    pub fn check(&self) -> Option<(HookConfig, bool)> {
        self.check.clone()
    }

    /// Some enabled hook, approved or not, is for `event`.
    pub fn has(&self, event: HookEvent) -> bool {
        self.hooks.values().any(|h| h.event == event)
    }

    /// The hooks of `event` for `tool` (pre/post_tool), in id order; project ones run only once
    /// the trust state approves them (`Engine::runnable_hooks`).
    pub fn matching(&self, event: HookEvent, tool: Option<&str>) -> Vec<(String, HookConfig)> {
        let tool = tool.map(str::to_lowercase);
        self.hooks
            .iter()
            .filter(|(_, h)| h.event == event)
            .filter(|(_, h)| match (&tool, &h.tools) {
                (Some(tool), Some(patterns)) => patterns
                    .iter()
                    .any(|p| wildcard_match(tool, &p.to_lowercase())),
                _ => true,
            })
            .map(|(id, h)| (id.clone(), h.clone()))
            .collect()
    }

    /// Run one hook with `input` (one JSON line) on stdin, in the project directory. Its whole
    /// process group is killed when it ends: on exit, timeout, `cancel`, or when this future is
    /// dropped (T28-002).
    pub async fn run(
        &self,
        hook: &HookConfig,
        input: &serde_json::Value,
        cancel: &CancellationToken,
    ) -> HookRun {
        self.run_as(Class::Model, hook, input, cancel).await
    }

    /// [`Hooks::run`] for the configured hook `id`: outside the isolation when the person listed
    /// it in `isolation.outside` (SB4a).
    pub async fn run_id(
        &self,
        id: &str,
        hook: &HookConfig,
        input: &serde_json::Value,
        cancel: &CancellationToken,
    ) -> HookRun {
        let class = if self.outside.iter().any(|o| o == id) {
            Class::Outside
        } else {
            Class::Model
        };
        self.run_as(class, hook, input, cancel).await
    }

    async fn run_as(
        &self,
        class: Class,
        hook: &HookConfig,
        input: &serde_json::Value,
        cancel: &CancellationToken,
    ) -> HookRun {
        let started = Instant::now();
        let finish = |outcome, exit_code, timed_out, signal, stdout| HookRun {
            outcome,
            exit_code,
            timed_out,
            signal,
            duration_ms: started.elapsed().as_millis() as u64,
            stdout,
        };
        let (class, line) = match class {
            // T84-003: a line whose program a command could replace starts inside, as a server
            // does; T118-001: so does one that runs git.
            Class::Outside => match crate::isolation::outside_line(&hook.command) {
                Ok(line) => (class, Some(line)),
                Err(_) => (Class::Model, None),
            },
            _ => (class, None),
        };
        // shortcut: POSIX `sh` only, as `command.rs::run_shell`; add `cmd /C` with Windows.
        let mut cmd = CommandWrap::from(hae_config::child::command_as("sh", class));
        {
            let c = cmd.command_mut();
            c.arg("-c")
                .arg(line.as_ref().unwrap_or(&hook.command))
                .current_dir(&self.dir)
                .env("HAE_SESSION_ID", self.session_id())
                .env("HAE_HOOK_EVENT", hook.event.as_str())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if self.no_project {
                c.env_remove("HAE_PROJECT_DIR");
            } else {
                c.env("HAE_PROJECT_DIR", &self.dir);
            }
            for name in &self.hidden_env {
                c.env_remove(name);
            }
            c.env(hae_protocol::UNDER_SESSION, "1");
            if let Some(dir) = &hook.plugin_dir {
                c.env("HAE_PLUGIN_DIR", dir);
            }
        }
        // T54B: no controlling terminal (`hae_config::child`); its pid is its group id.
        #[cfg(unix)]
        cmd.wrap(hae_config::child::OwnGroup);
        #[cfg(windows)]
        cmd.wrap(KillOnDrop);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                let outcome = HookOutcome::Failed(format!("cannot start: {e}"));
                return finish(outcome, None, false, None, String::new());
            }
        };
        // T114: a dropped hook takes its whole tree with it.
        #[cfg(unix)]
        let mut running = hae_config::tree::Running::new(child.id());
        #[cfg(unix)]
        {
            use std::os::fd::AsFd;
            running.output(child.stdout().as_ref().map(AsFd::as_fd));
            running.output(child.stderr().as_ref().map(AsFd::as_fd));
        }
        if let Some(mut stdin) = child.stdin().take() {
            let line = format!("{input}\n");
            // A hook that never reads its stdin must not block the engine on a full pipe.
            tokio::spawn(async move {
                let _ = stdin.write_all(line.as_bytes()).await;
            });
        }
        // Each pipe's bytes go to a buffer shared with its reader, so a reader cut off after the exit keeps them.
        let (out_kept, err_kept) = (Arc::default(), Arc::default());
        let stdout = child
            .stdout()
            .take()
            .map(|s| tokio::spawn(read_capped(s, Arc::clone(&out_kept))));
        let stderr = child
            .stderr()
            .take()
            .map(|s| tokio::spawn(read_capped(s, Arc::clone(&err_kept))));
        let (mut timed_out, mut cancelled) = (false, false);
        let status = tokio::select! {
            // The shell alone: a background job it left is killed with the group below.
            status = child.inner_mut().wait() => status.ok(),
            () = tokio::time::sleep(Duration::from_millis(hook.timeout_ms)) => {
                timed_out = true;
                None
            }
            () = cancel.cancelled() => {
                cancelled = true;
                None
            }
        };
        // A background job a finished hook left goes with it.
        #[cfg(unix)]
        if status.is_some() {
            if let Some(left) = running.ended() {
                hae_config::tree::stop_detached(left);
            }
        } else if let Some(stop) = running.stop()
            && timed_out
        {
            let _ = tokio::task::spawn_blocking(|| stop.join()).await;
        }
        #[cfg(windows)]
        if status.is_none() {
            let _ = child.start_kill();
        }
        if status.is_none() {
            let _ = tokio::time::timeout(Duration::from_secs(1), child.wait()).await;
        }
        drop(child);
        let read = |reader: Option<tokio::task::JoinHandle<()>>, kept: Arc<Mutex<Kept>>| async move {
            if let Some(mut reader) = reader
                && tokio::time::timeout(PIPE_GRACE, &mut reader).await.is_err()
            {
                // A job holds the pipe open in another session: stop reading it, keep what it gave.
                reader.abort();
            }
            let kept = std::mem::take(&mut *kept.lock().unwrap_or_else(|e| e.into_inner()));
            kept.text()
        };
        let (stdout, stderr) = (read(stdout, out_kept).await, read(stderr, err_kept).await);
        let exit_code = status.and_then(|s| s.code());
        #[cfg(unix)]
        let signal = status.and_then(|s| std::os::unix::process::ExitStatusExt::signal(&s));
        #[cfg(not(unix))]
        let signal = None;
        let outcome = match exit_code {
            _ if cancelled => HookOutcome::Failed("interrupted".to_owned()),
            _ if timed_out => {
                HookOutcome::Failed(format!("timed out after {} ms", hook.timeout_ms))
            }
            Some(0) => HookOutcome::Proceed,
            Some(2) => HookOutcome::Block(stderr.trim().to_owned()),
            Some(code) => {
                let line = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                HookOutcome::Failed(format!("exit {code}: {}", line.trim()))
            }
            None => HookOutcome::Failed("killed by a signal".to_owned()),
        };
        finish(outcome, exit_code, timed_out, signal, stdout)
    }
}

/// What a hook wrote to one pipe: at most [`OUTPUT_CAP`] bytes, and whether more was drained and dropped.
#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Kept {
    fn text(self) -> String {
        let mut text = String::from_utf8_lossy(&self.bytes).into_owned();
        if self.truncated {
            text.push_str("\n[truncated]");
        }
        text
    }
}

/// Reads a pipe to EOF into `kept` as it arrives, so the bytes are there even if the reader is aborted.
async fn read_capped(mut reader: impl AsyncRead + Unpin, kept: Arc<Mutex<Kept>>) {
    let mut buf = [0u8; 4096];
    while let Ok(n @ 1..) = reader.read(&mut buf).await {
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        let room = OUTPUT_CAP - kept.bytes.len();
        kept.truncated |= n > room;
        kept.bytes.extend_from_slice(&buf[..n.min(room)]);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    fn hooks(dir: &Path, config: serde_json::Value, project: &[&str]) -> Hooks {
        let config: Config = serde_json::from_value(json!({ "hooks": config })).unwrap();
        let project = project.iter().map(|s| s.to_string()).collect();
        Hooks::from_config(&config, &project, false, &BTreeSet::new(), dir, "ses_1")
    }

    fn hook(command: &str) -> HookConfig {
        serde_json::from_value(json!({"event": "pre_tool", "command": command})).unwrap()
    }

    async fn run(command: &str) -> HookRun {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(dir.path(), json!({}), &[]);
        h.run(&hook(command), &json!({"a": 1}), &CancellationToken::new())
            .await
    }

    /// SB4a `[SA8]`: only a listed hook of the person's own layers runs outside.
    #[test]
    fn outside_names_the_persons_listed_hooks_only() {
        let config: Config = serde_json::from_value(json!({
            "isolation": {"outside": ["hook:mine", "hook:proj", "lsp:other"]},
            "hooks": {
                "mine": {"event": "turn_end", "command": "true"},
                "proj": {"event": "turn_end", "command": "true"},
                "other": {"event": "turn_end", "command": "true"},
            }
        }))
        .unwrap();
        let project = ["proj".to_owned()].into();
        let dir = tempfile::tempdir().unwrap();
        let h = Hooks::from_config(&config, &project, false, &BTreeSet::new(), dir.path(), "s");
        assert_eq!(h.outside, ["mine"]);
    }

    #[tokio::test]
    async fn exit_codes_decide() {
        let ok = run("echo out; echo err >&2").await;
        assert_eq!(ok.outcome, HookOutcome::Proceed);
        assert_eq!((ok.exit_code, ok.stdout.as_str()), (Some(0), "out\n"));
        assert_eq!(
            run("echo ' no push ' >&2; exit 2").await.outcome,
            HookOutcome::Block("no push".into())
        );
        let failed = run("echo; echo first >&2; echo second >&2; exit 1").await;
        assert_eq!(failed.outcome, HookOutcome::Failed("exit 1: first".into()));
        assert_eq!(failed.exit_code, Some(1));
    }

    #[tokio::test]
    async fn stdin_env_and_directory() {
        let dir = tempfile::tempdir().unwrap();
        let hidden = ["PATH_IS_NOT_HIDDEN".to_owned(), "HOME".to_owned()].into();
        let h = Hooks::from_config(
            &Config::default(),
            &BTreeSet::new(),
            false,
            &hidden,
            dir.path(),
            "ses_9",
        );
        let out = h
            .run(
                &hook(
                    "cat; echo \"$HAE_SESSION_ID $HAE_HOOK_EVENT ${HOME-unset} $(pwd -P)\" \
                     \"$HAE_PROJECT_DIR\"",
                ),
                &json!({"tool_name": "bash"}),
                &CancellationToken::new(),
            )
            .await;
        let root = dir.path().canonicalize().unwrap();
        assert_eq!(
            out.stdout,
            format!(
                "{{\"tool_name\":\"bash\"}}\nses_9 pre_tool unset {} {}\n",
                root.display(),
                dir.path().display()
            )
        );
    }

    #[tokio::test]
    async fn output_is_capped() {
        let out =
            run("head -c 20000 /dev/zero | tr '\\0' a; head -c 30000 /dev/zero >&2; exit 2").await;
        assert_eq!(out.stdout.len(), OUTPUT_CAP + "\n[truncated]".len());
        assert!(out.stdout.ends_with("a\n[truncated]"));
        let HookOutcome::Block(stderr) = out.outcome else {
            panic!("{out:?}")
        };
        assert!(stderr.ends_with("[truncated]"), "{}", stderr.len());
    }

    /// A hook prints its decision, then leaves a job holding stdout open in another session (the group
    /// kill does not reach it). The output written before the exit is still read: a deny is not silent.
    #[tokio::test]
    async fn output_survives_a_job_that_holds_the_pipe() {
        // The shell waits until the job has left its group, so the group kill cannot reach the job.
        let out = run(r#"echo out; python3 -c 'import os,time; os.setsid(); open("ready","w").close(); time.sleep(1)' & while [ ! -e ready ]; do :; done"#).await;
        assert_eq!(out.outcome, HookOutcome::Proceed);
        assert_eq!(out.stdout, "out\n");
    }

    #[tokio::test]
    async fn timeout_kills_the_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(dir.path(), json!({}), &[]);
        let mut slow = hook("sleep 30 & echo $! > pid; wait");
        slow.timeout_ms = 300;
        let out = h.run(&slow, &json!({}), &CancellationToken::new()).await;
        assert!(out.timed_out);
        assert_eq!(out.exit_code, None);
        assert_eq!(
            out.outcome,
            HookOutcome::Failed("timed out after 300 ms".into())
        );
        let pid = std::fs::read_to_string(dir.path().join("pid")).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let alive = std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "background sleep {pid} survived");
    }

    /// T28-002: a dropped hook future (Esc drops the tool call) takes its whole group with it.
    #[tokio::test]
    async fn dropped_hook_kills_the_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(dir.path(), json!({}), &[]);
        let slow = hook("sleep 30 & echo $! > pid; wait");
        let (input, cancel) = (json!({}), CancellationToken::new());
        let run = h.run(&slow, &input, &cancel);
        let _ = tokio::time::timeout(Duration::from_millis(300), run).await;
        let pid = std::fs::read_to_string(dir.path().join("pid")).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let alive = std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "background sleep {pid} survived");
    }

    /// T114: a child of a child that ignores TERM, on a timeout and on a dropped hook.
    #[tokio::test]
    async fn a_stopped_hook_takes_its_grandchildren() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(dir.path(), json!({}), &[]);
        let command = r#"trap '' TERM; sh -c 'sleep 30 & echo $! >> pid; wait' & wait"#;
        let alive = || {
            std::process::Command::new("sh")
                .args([
                    "-c",
                    "for p in $(cat pid); do kill -0 $p && exit 0; done; exit 1",
                ])
                .current_dir(dir.path())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        let mut slow = hook(command);
        slow.timeout_ms = 1000;
        let (input, cancel) = (json!({}), CancellationToken::new());
        assert!(h.run(&slow, &input, &cancel).await.timed_out);
        assert!(!alive(), "after the timeout");

        std::fs::remove_file(dir.path().join("pid")).unwrap();
        let slow = hook(command);
        let _ = tokio::time::timeout(Duration::from_secs(1), h.run(&slow, &input, &cancel)).await;
        let start = Instant::now();
        while alive() {
            assert!(start.elapsed() < Duration::from_secs(8), "after the drop");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn cancel_kills_the_hook() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(dir.path(), json!({}), &[]);
        let cancel = CancellationToken::new();
        let later = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            later.cancel();
        });
        let out = h.run(&hook("sleep 30"), &json!({}), &cancel).await;
        assert_eq!(out.outcome, HookOutcome::Failed("interrupted".into()));
        assert!(out.duration_ms < 5_000);
    }

    #[tokio::test]
    async fn spawn_error_is_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(&dir.path().join("missing"), json!({}), &[]);
        let out = h
            .run(&hook("true"), &json!({}), &CancellationToken::new())
            .await;
        assert!(
            matches!(&out.outcome, HookOutcome::Failed(m) if m.starts_with("cannot start")),
            "{out:?}"
        );
    }

    #[test]
    fn matching_filters_event_and_tools_and_keeps_id_order() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(
            dir.path(),
            json!({
                "b": {"event": "pre_tool", "command": "b"},
                "a": {"event": "pre_tool", "command": "a", "tools": ["Edit", "web*"]},
                "c": {"event": "pre_tool", "command": "c", "enabled": false},
                "d": {"event": "post_tool", "command": "d"},
                "p": {"event": "pre_tool", "command": "p"},
            }),
            &["p", "d"],
        );
        let ids = |event, tool| {
            h.matching(event, tool)
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(HookEvent::PreTool, Some("edit")), ["a", "b", "p"]);
        assert_eq!(ids(HookEvent::PreTool, Some("webfetch")), ["a", "b", "p"]);
        assert_eq!(ids(HookEvent::PreTool, Some("bash")), ["b", "p"]);
        assert_eq!(ids(HookEvent::PostTool, Some("bash")), ["d"]);
        assert_eq!(
            h.project_hooks()
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            ["d", "p"]
        );
        assert!(h.is_project("p") && !h.is_project("b"));
    }
}
