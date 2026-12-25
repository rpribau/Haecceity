//! T54B (docs/design/notes/T54B.md §3 c): the children the engine starts to run a model's or a
//! config's code (`bash`, hooks, MCP and LSP servers, a command's `` !`cmd` ``, the Claude Code
//! CLI) have no controlling terminal, so they cannot type into the person's terminal (`TIOCSTI`)
//! or open `/dev/tty`. The `hae` binary registers itself ([`set_launcher`]) and starts each such
//! child as `hae __session <program> <args>…`, which calls `setsid` and then `exec`s the program:
//! the same pid, the leader of its own session and group. A `pre_exec` `setsid` would do the same
//! with one process less, but it makes std fork instead of `posix_spawn`, and on macOS a pipe made
//! by another thread meanwhile is not yet close-on-exec, so concurrent spawns leak descriptors
//! (a hang, a lost exec error: measured). Without a launcher (a library's own tests) a child gets
//! its own process group as before.

//!
//! SB0 (docs/design/SANDBOX-CHILDREN.md §4.1, §4.2): every launch also carries the isolation
//! decided for this process, `hae __session --iso=<off | policy> <program> <args>…`. The engine
//! decides once ([`set_isolation`]); a child started before that, or with the argument missing,
//! is refused by the launcher (exit 126), never started open.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The launcher's first argument (a hidden subcommand of `hae`).
pub const LAUNCH_ARG: &str = "__session";

/// The launcher's second argument, before its value: `off` or a [`Policy`] as JSON ([`encode`]).
pub const ISO_ARG: &str = "--iso=";

/// The launcher's exit code when the isolation was not decided or cannot be read.
pub const NOT_DECIDED: u8 = 126;

static LAUNCHER: OnceLock<PathBuf> = OnceLock::new();

/// This process's launcher: the running `hae` binary (`main` sets it once).
pub fn set_launcher(exe: PathBuf) {
    let _ = LAUNCHER.set(exe);
}

/// This process's launcher, once [`set_launcher`] ran (SB1: the start-up probe runs one child
/// through it exactly as a `Model` child is run).
pub fn launcher() -> Option<&'static Path> {
    LAUNCHER.get().map(PathBuf::as_path)
}

/// A place a [`Policy`] names. Paths are resolved (the engine's `isolation::policies`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Place {
    /// A folder and everything under it.
    Folder(PathBuf),
    /// One file.
    File(PathBuf),
    /// Every `<under>/<one folder>/<name>` (the team publishing keys, the team clones).
    Named { under: PathBuf, name: String },
}

/// What a child may not touch. Built once per process by `hae_core::isolation::policies`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Policy {
    /// Neither read nor written.
    pub no_read: Vec<Place>,
    /// Read, never written (create, change, delete, rename).
    pub no_write: Vec<PathBuf>,
    /// Places below a `no_write` folder that stay writable (the team clone's git only).
    /// SB0: [`Place`], not a path, so a team's clone (`<team>/<id>/repo`) is one row.
    pub writable: Vec<Place>,
    /// Folders of sockets that run commands for whoever connects: no read, write or connect.
    pub brokers: Vec<PathBuf>,
    /// Folders that must keep their name: every ancestor of the places above up to `/`, as
    /// spelled and as resolved (macOS only, M5).
    pub anchors: Vec<PathBuf>,
}

/// Which policy a child runs under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// A model's or a config's code: `bash` and its syntax check, hooks, `` !`cmd` ``, MCP and
    /// LSP servers, git on the project, the PDF extractor, the Claude Code CLI and its probe.
    /// The default of [`command`].
    Model,
    /// The team clone's git and its askpass: `Model` with the forge sign-in folder readable and
    /// writable and each team's clone folder writable.
    EngineGit,
    /// No policy: the browser openers, and what the person named to run outside.
    Outside,
}

/// Why the isolation is not (fully) on. Each has one fixed sentence ([`Reason::sentence`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// `"isolation": {"children": "off"}` in the person's config.
    Disabled,
    /// `HAE_ISOLATION=off` in this process's environment.
    Env,
    /// Not built for this system (Windows; Linux and, until SB1, macOS).
    NotBuilt,
    /// macOS: this process already runs in a sandbox, which cannot sandbox again.
    AlreadySandboxed,
    /// macOS: `/usr/bin/sandbox-exec` is missing.
    NoSandboxExec,
    /// Linux: the kernel has no Landlock.
    NoLandlock,
    /// Linux: user and mount namespaces are refused (a container, Ubuntu's restriction).
    NoNamespaces,
    /// The process runs as root, whose children can undo the policy.
    Root,
    /// The start-up probe did not see the policy hold; the text says what failed.
    ProbeFailed(String),
}

impl Reason {
    /// The reason in a few words, for the start line and `hae doctor`.
    pub fn sentence(&self) -> String {
        match self {
            Self::Disabled => "turned off in your config (isolation.children)".into(),
            Self::Env => "turned off for this process (HAE_ISOLATION=off)".into(),
            Self::NotBuilt => "not built for this system".into(),
            Self::AlreadySandboxed => "Haecceity already runs inside a sandbox".into(),
            Self::NoSandboxExec => "/usr/bin/sandbox-exec is missing".into(),
            Self::NoLandlock => "the kernel has no Landlock".into(),
            Self::NoNamespaces => "user namespaces are not allowed here".into(),
            Self::Root => "Haecceity runs as root".into(),
            Self::ProbeFailed(why) => format!("the start-up check failed ({why})"),
        }
    }
}

/// The isolation of this process's children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Files and processes: the policy holds for every child.
    Full,
    /// Linux without namespaces: children cannot reach other processes; files are as today.
    ProcessOnly(Reason),
    /// No policy: children run as before, behind the lexical gates.
    Off(Reason),
}

impl Mode {
    /// The start line every front end shows when the mode is not [`Mode::Full`].
    pub fn start_line(&self) -> Option<String> {
        match self {
            Self::Full => None,
            Self::ProcessOnly(why) => Some(format!(
                "isolation: partly on: {}. Commands the agent runs cannot reach other processes, \
                 but can read your stored keys.",
                why.sentence()
            )),
            Self::Off(why) => Some(format!(
                "isolation: off: {}. Commands the agent runs can read your stored keys and change \
                 Haecceity's settings; hae doctor says more.",
                why.sentence()
            )),
        }
    }
}

/// The decision and the launcher arguments of each class, made once.
struct Decided {
    mode: Mode,
    model: String,
    engine_git: String,
    /// The two policies as decided, when on: [`set_secret_files`] adds rows to them later.
    policies: Option<(Policy, Policy)>,
}

/// T90-003: config files that hold a secret, a `no_read` row of every later child of both
/// classes while the isolation is on (the start's rows hold them too; this covers a key written
/// after the start). Not probed: the rows are the same kind as the start's `File` rows.
static SECRET_FILES: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// T90-003: the config files that hold a secret now (replaces the last list).
pub fn set_secret_files(files: Vec<PathBuf>) {
    *SECRET_FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = files;
}

static ISOLATION: OnceLock<Decided> = OnceLock::new();

/// Once, by the front end, after the config is loaded (as [`set_launcher`]): `mode` and the two
/// policies of this process. A policy that cannot be written as the launcher's argument (a
/// folder name that is not UTF-8) makes the mode `Off(ProbeFailed)`. Later calls change nothing.
pub fn set_isolation(mode: Mode, model: Policy, engine_git: Policy) {
    let decided = match mode {
        Mode::Off(_) => Decided {
            mode,
            model: OFF.into(),
            engine_git: OFF.into(),
            policies: None,
        },
        on => match (encode(&model), encode(&engine_git)) {
            (Some(model_arg), Some(git_arg)) => Decided {
                mode: on,
                model: model_arg,
                engine_git: git_arg,
                policies: Some((model, engine_git)),
            },
            _ => Decided {
                mode: Mode::Off(Reason::ProbeFailed("a folder name is not UTF-8".into())),
                model: OFF.into(),
                engine_git: OFF.into(),
                policies: None,
            },
        },
    };
    let _ = ISOLATION.set(decided);
}

/// The mode [`set_isolation`] decided; `None` before.
pub fn isolation() -> Option<&'static Mode> {
    ISOLATION.get().map(|d| &d.mode)
}

const OFF: &str = "off";

/// The launcher's view of its `--iso=` argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Iso {
    Off,
    Policy(Policy),
}

/// `policy` as the value of `--iso=`; `None` when a path is not UTF-8.
pub fn encode(policy: &Policy) -> Option<String> {
    serde_json::to_string(policy).ok()
}

/// The launcher's second argument read back: `None` when it is missing or unreadable.
pub fn decode(arg: &OsStr) -> Option<Iso> {
    let value = arg.to_str()?.strip_prefix(ISO_ARG)?;
    if value == OFF {
        return Some(Iso::Off);
    }
    serde_json::from_str(value).ok().map(Iso::Policy)
}

/// The `--iso=` argument of a child of `class`; `None` before [`set_isolation`] (the launcher
/// then refuses the child).
fn iso_arg(class: Class) -> Option<String> {
    let decided = ISOLATION.get()?;
    let value = match class {
        Class::Model => &decided.model,
        Class::EngineGit => &decided.engine_git,
        Class::Outside => OFF,
    };
    // T90-003: a policy with rows (not the empty one of `ProcessOnly`) also hides the config
    // files that hold a secret now.
    let secret = SECRET_FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let (Some((model, git)), false) = (&decided.policies, secret.is_empty()) {
        let policy = match class {
            Class::Model => Some(model),
            Class::EngineGit => Some(git),
            Class::Outside => None,
        };
        if let Some(policy) = policy.filter(|p| !p.no_read.is_empty()) {
            let mut policy = policy.clone();
            for file in secret {
                let place = Place::File(file.canonicalize().unwrap_or(file));
                if !policy.no_read.contains(&place) {
                    policy.no_read.push(place);
                }
            }
            if let Some(arg) = encode(&policy) {
                return Some(format!("{ISO_ARG}{arg}"));
            }
        }
    }
    Some(format!("{ISO_ARG}{value}"))
}

/// The launcher and its arguments before `program`'s, when this process has a launcher. `[SA2]`
/// Once there is one, every child goes through it: a program the engine does not find is passed
/// as given and fails inside the launcher (exit 127), never started bare.
fn launched(
    program: &OsStr,
    class: Class,
    cwd: Option<&Path>,
) -> Option<(&'static PathBuf, Vec<OsString>, bool)> {
    let launcher = LAUNCHER.get()?;
    // T60-002, T84-003: a program [`outside_program`] refuses starts inside (the engine says so
    // at start, `isolation::outside_warnings`).
    let (class, outside) = match (class, ISOLATION.get().map(|d| &d.mode)) {
        (Class::Outside, Some(Mode::Full | Mode::ProcessOnly(_))) => match outside_program(program)
        {
            Ok(path) => (class, Some(path.into_os_string())),
            Err(_) => (Class::Model, None),
        },
        _ => (class, None),
    };
    let mut args = vec![OsString::from(LAUNCH_ARG)];
    args.extend(iso_arg(class).map(OsString::from));
    let starts_outside = outside.is_some();
    args.push(
        outside.unwrap_or_else(|| found(program, cwd, None).unwrap_or_else(|| program.to_owned())),
    );
    Some((launcher, args, starts_outside))
}

/// The system folders: the `PATH` of a child outside when nothing of the person's is left.
const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Every project this process loaded, with the worktrees seen of it. One seen once stays: a
/// command can delete git's record of a worktree.
static PROJECTS: Mutex<BTreeMap<PathBuf, BTreeSet<PathBuf>>> = Mutex::new(BTreeMap::new());

/// A folder a model's commands work in, and what it is now (`None`: missing).
type Workplace = (Option<FileId>, PathBuf);

/// The folders a model's commands work in, whose programs are never run outside (T84-003): each
/// project of this process (`loaded` is a new one, from [`crate::load`]), its worktrees and the
/// temporary folders.
pub(crate) fn workplaces(loaded: Option<&Path>) -> Vec<Workplace> {
    let mut known = PROJECTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(root) = loaded {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.into());
        known.entry(root).or_default();
    }
    for (root, trees) in known.iter_mut() {
        trees.extend(worktrees(root));
    }
    let temp = [
        std::env::temp_dir(),
        "/tmp".into(),
        "/var/tmp".into(),
        "/dev/shm".into(),
        // macOS: each account's own, also when `TMPDIR` names another.
        "/var/folders".into(),
    ];
    let temp = temp.into_iter().filter(|dir| dir.is_absolute());
    let known = (known.iter()).flat_map(|(root, trees)| std::iter::once(root).chain(trees));
    let places = known.cloned().chain(temp);
    places.map(|p| (file_id(&p), p)).collect()
}

/// The other working trees of `root`'s repository, as its git files say now. Those files are a
/// command's to write: a false one only takes more folders off the `PATH` of a child outside.
fn worktrees(root: &Path) -> Vec<PathBuf> {
    let line = |file: PathBuf| -> Option<String> {
        use std::io::Read;
        // Not a pipe a command left there, whose open would never return.
        std::fs::metadata(&file).ok().filter(|m| m.is_file())?;
        let mut text = String::new();
        let file = std::fs::File::open(file).ok()?;
        file.take(8192).read_to_string(&mut text).ok()?;
        Some(text.trim().to_owned())
    };
    let dot = root.join(".git");
    // A linked worktree's `.git` is a file: `gitdir: <common>/worktrees/<name>`.
    let git = line(dot.clone())
        .and_then(|text| Some(root.join(text.strip_prefix("gitdir:")?.trim())))
        .unwrap_or(dot);
    let common = line(git.join("commondir")).map_or(git.clone(), |text| git.join(text));
    let main = std::fs::canonicalize(&common)
        .ok()
        .filter(|common| common.ends_with(".git"));
    let linked = std::fs::read_dir(common.join("worktrees"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|tree| Some(tree.path().join(line(tree.path().join("gitdir"))?)));
    main.into_iter()
        .chain(linked)
        .filter_map(|dot| resolved(dot.parent()?))
        .collect()
}

/// `path` with its links followed, a dangling one too, and what does not exist kept as named.
/// `None`: a loop of links, or `..` after a missing folder.
// shortcut: 99 links and missing folders; a longer path is `None` too, which every caller refuses.
fn resolved(path: &Path) -> Option<PathBuf> {
    let (mut at, mut rest) = (path.to_owned(), PathBuf::new());
    for _ in 0..99 {
        if let Ok(real) = std::fs::canonicalize(&at) {
            return Some(real.join(rest));
        }
        let target = std::fs::read_link(&at);
        if target.is_err() {
            rest = Path::new(at.file_name()?).join(rest);
        }
        at.pop();
        at.extend(target);
    }
    None
}

/// Whether the absolute `path` leads into one of `places`; a missing one is judged by its nearest
/// existing folder.
fn leads_into(path: &Path, places: &[Workplace]) -> bool {
    let Some(real) = resolved(path) else {
        return true;
    };
    real.ancestors().any(|at| {
        let id = file_id(at);
        (places.iter()).any(|(place_id, place)| place == at || (id.is_some() && id == *place_id))
    })
}

/// What a path names whatever its spelling: another case, or macOS's `/System/Volumes/Data/…`.
#[cfg(unix)]
type FileId = (u64, u64);
#[cfg(not(unix))]
type FileId = PathBuf;

#[cfg(unix)]
fn file_id(path: &Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn file_id(path: &Path) -> Option<FileId> {
    std::fs::canonicalize(path).ok()
}

/// The `PATH` of a child that starts with no policy, and where its program is looked up when it
/// has no `/` (T84-003): the engine's, without its relative and empty entries and without every
/// entry that leads into one of the [`workplaces`], judged now. A caller that sets `PATH` itself
/// afterwards (the person's `environment` of a server) keeps its own.
///
/// A folder that stays may be one the person's account can write (Homebrew's, `~/.local/bin`).
/// [`outside_program`] refuses a program there; what a child outside then starts by name (a shell
/// from its `-c` line) it finds there itself: T84-003's known limit.
pub fn outside_path() -> OsString {
    let path = std::env::var_os("PATH").unwrap_or_default();
    kept_path(&path, &workplaces(None))
}

fn kept_path(path: &OsStr, places: &[Workplace]) -> OsString {
    let kept =
        std::env::split_paths(path).filter(|dir| dir.is_absolute() && !leads_into(dir, places));
    // Never an empty `PATH`: a shell reads it as the folder it is in.
    match std::env::join_paths(kept) {
        Ok(kept) if !kept.is_empty() => kept,
        _ => SYSTEM_PATH.into(),
    }
}

/// The file the bare name `program` is on [`outside_path`].
pub fn on_outside_path(program: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(&outside_path())
        .map(|dir| dir.join(program))
        .find(|p| is_executable(p))
}

/// The absolute path an outside item's `program` starts by, or why it cannot start with no policy
/// (T60-002, T84-003). One rule for both spellings: a bare name is looked up once, here, on
/// [`outside_path`] (`sh`, a hook's shell, is always the system's), a path must be absolute, and
/// then the program, the interpreter of a script, and every folder and link on the way to them
/// must be [`out_of_reach`] of the person's own commands: otherwise a command writes there and the
/// next start runs it with no policy. `env` is refused, as the program and as a script's
/// interpreter: it looks what it starts up on the child's `PATH`.
///
/// The path is as named, not a link's target: no link on it can change, and some programs read the
/// name they are started by.
// shortcut: only the first interpreter of a chain is read (not a script's interpreter's own
// interpreter), and a file is judged by what its permissions say now.
pub fn outside_program(program: &OsStr) -> Result<PathBuf, String> {
    let named = if program == "sh" {
        PathBuf::from("/bin/sh")
    } else if program.to_string_lossy().contains('/') {
        PathBuf::from(program)
    } else {
        on_outside_path(program).ok_or_else(|| {
            format!(
                "{} is in no folder of your PATH outside your projects and temporary folders",
                program.display()
            )
        })?
    };
    out_of_reach(&named)?;
    if named.ends_with("env") {
        return Err(format!(
            "{} looks up by name what it starts, and the agent could put another program there",
            named.display()
        ));
    }
    if let Some(head) = script_head(&named) {
        let interpreter = head.split_whitespace().next().unwrap_or_default();
        if interpreter.rsplit('/').next() == Some("env") {
            return Err(format!(
                "{} starts with #!{head}, and env finds its program on PATH",
                named.display()
            ));
        }
        out_of_reach(Path::new(interpreter))
            .map_err(|why| format!("{} starts with #!{head}, and {why}", named.display()))?;
    }
    Ok(named)
}

/// The line after `#!` of a file that starts with it.
fn script_head(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = [0u8; 256];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let line = head[..n].strip_prefix(b"#!")?;
    let line = line.split(|b| *b == b'\n').next()?;
    Some(String::from_utf8_lossy(line).trim().to_owned())
}

/// `path` is an absolute path to something, and neither that, nor a folder or link on the way to
/// it, is the person's commands' to replace.
fn out_of_reach(path: &Path) -> Result<(), String> {
    let named = path.display();
    if !path.is_absolute() {
        return Err(format!(
            "{named} is not an absolute path (name the program by its full path)"
        ));
    }
    // Missing, or a loop of links.
    std::fs::canonicalize(path).map_err(|e| format!("{named}: {e}"))?;
    #[cfg(unix)]
    {
        if let Some(at) = path.ancestors().find(|at| replaceable(at)) {
            let what = if at == path {
                &"it" as &dyn std::fmt::Display
            } else {
                &named
            };
            return Err(format!(
                "{} can be written by your own commands, so the agent could replace {what}",
                at.display()
            ));
        }
        // None of these links can change now, so what each says is where the way goes on.
        for link in path.ancestors() {
            if let (Some(dir), Ok(target)) = (link.parent(), std::fs::read_link(link)) {
                out_of_reach(&dir.join(target))
                    .map_err(|why| format!("{} is a link, and {why}", link.display()))?;
            }
        }
    }
    Ok(())
}

/// Whether the person's commands can write `path`, now or after a `chmod` of what is theirs.
#[cfg(unix)]
fn replaceable(path: &Path) -> bool {
    use nix::unistd::{AccessFlags, access, geteuid};
    use std::os::unix::fs::MetadataExt;
    access(path, AccessFlags::W_OK).is_ok()
        || std::fs::metadata(path).is_ok_and(|m| m.uid() == geteuid().as_raw())
}

/// `program` as a child the engine starts, of class [`Class::Model`]. Through the launcher
/// whenever there is one (T54-024: a program the engine cannot find, because the child's `PATH`
/// or folder differs, is the launcher's to fail to `exec`, never started bare); otherwise
/// `program` itself.
pub fn command(program: impl AsRef<OsStr>) -> tokio::process::Command {
    command_in_as(program, None, Class::Model)
}

/// [`command`] for a child the caller will start in `cwd`: a relative program (`./srv.sh`) is
/// looked for there, as `exec` will find it, not in the engine's folder.
pub fn command_in(program: impl AsRef<OsStr>, cwd: Option<&Path>) -> tokio::process::Command {
    command_in_as(program, cwd, Class::Model)
}

/// `program` as a child of `class`: through the launcher when there is one (the program found on
/// `PATH` when it has no `/`, else as given); otherwise `program` itself, so a library's own
/// tests start it as before.
pub fn command_as(program: impl AsRef<OsStr>, class: Class) -> tokio::process::Command {
    command_in_as(program, None, class)
}

/// [`command_as`] for a child the caller will start in `cwd` (as [`command_in`]).
pub fn command_in_as(
    program: impl AsRef<OsStr>,
    cwd: Option<&Path>,
    class: Class,
) -> tokio::process::Command {
    let program = program.as_ref();
    match launched(program, class, cwd) {
        Some((launcher, args, outside)) => {
            let mut cmd = tokio::process::Command::new(launcher);
            cmd.args(args);
            if outside {
                cmd.env("PATH", outside_path());
            }
            cmd
        }
        None => tokio::process::Command::new(program),
    }
}

/// [`command`] as a `std::process::Command`, for the engine's synchronous children (probes, openers,
/// `git`). T54-017: every child the engine starts goes through the launcher, except one that must
/// keep the terminal on purpose (none today).
pub fn std_command(program: impl AsRef<OsStr>) -> std::process::Command {
    std_command_as(program, Class::Model)
}

/// [`command_as`] as a `std::process::Command`.
pub fn std_command_as(program: impl AsRef<OsStr>, class: Class) -> std::process::Command {
    let program = program.as_ref();
    match launched(program, class, None) {
        Some((launcher, args, outside)) => {
            let mut cmd = std::process::Command::new(launcher);
            cmd.args(args);
            if outside {
                cmd.env("PATH", outside_path());
            }
            cmd
        }
        None => std::process::Command::new(program),
    }
}

/// `xdg-open` from `/usr/bin` or `/bin`, never from a `PATH` folder a command could write (the
/// openers of §4.4 run outside the isolation).
pub fn system_xdg_open() -> Option<&'static str> {
    ["/usr/bin/xdg-open", "/bin/xdg-open"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
}

/// Why a child that would start in `cwd` with `path` as its `PATH` (else the engine's) has no
/// `program` to run: `None` when there is one, else the error kind a spawn would give. For a
/// caller that words the failure itself (an MCP or language server that is not installed).
pub fn missing(
    program: impl AsRef<OsStr>,
    cwd: Option<&Path>,
    path: Option<&OsStr>,
) -> Option<std::io::ErrorKind> {
    let program = program.as_ref();
    if found(program, cwd, path).is_some() {
        return None;
    }
    let named = Path::new(program);
    let at = cwd.map_or_else(|| named.to_path_buf(), |dir| dir.join(named));
    Some(if program.to_string_lossy().contains('/') && at.is_file() {
        std::io::ErrorKind::PermissionDenied
    } else {
        std::io::ErrorKind::NotFound
    })
}

/// `program` as `exec` will find it now (a path is read from `cwd` when given, a bare name on
/// `path` when given, else on the engine's `PATH`): itself when it names a path that exists, else
/// the first executable file of that name.
fn found(program: &OsStr, cwd: Option<&Path>, path: Option<&OsStr>) -> Option<OsString> {
    let named = Path::new(program);
    if program.to_string_lossy().contains('/') {
        let at = cwd.map_or_else(|| named.to_path_buf(), |dir| dir.join(named));
        return is_executable(&at).then(|| program.to_owned());
    }
    let search = path
        .map(OsStr::to_owned)
        .or_else(|| std::env::var_os("PATH"))?;
    // A relative `PATH` folder is the child's: read from `cwd`, passed relative for its `execvp`.
    std::env::split_paths(&search)
        .map(|dir| dir.join(program))
        .find(|p| match cwd {
            Some(cwd) if p.is_relative() => is_executable(&cwd.join(p)),
            _ => is_executable(p),
        })
        .map(PathBuf::into_os_string)
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// The `process_wrap` wrapper of a [`command`] child: its own process group, killed and waited as
/// one (`ProcessGroupChild`, pgid = pid). With the launcher the child makes the group itself
/// (`setsid`); without one it is spawned as a group leader.
// shortcut: a kill sent before the launcher's first instructions ran finds no group yet (ESRCH);
// a child is signalled that early only when its spawn is dropped at once.
#[cfg(unix)]
#[derive(Debug, Clone, Copy)]
pub struct OwnGroup;

#[cfg(unix)]
impl process_wrap::tokio::CommandWrapper for OwnGroup {
    fn pre_spawn(
        &mut self,
        command: &mut tokio::process::Command,
        _core: &process_wrap::tokio::CommandWrap,
    ) -> std::io::Result<()> {
        let launched = LAUNCHER
            .get()
            .is_some_and(|l| command.as_std().get_program() == l);
        if !launched {
            command.process_group(0);
        }
        Ok(())
    }

    fn wrap_child(
        &mut self,
        inner: Box<dyn process_wrap::tokio::ChildWrapper>,
        core: &process_wrap::tokio::CommandWrap,
    ) -> std::io::Result<Box<dyn process_wrap::tokio::ChildWrapper>> {
        process_wrap::tokio::ProcessSession.wrap_child(inner, core)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_iso_argument_reads_back_and_refuses_anything_else() {
        let policy = Policy {
            no_read: vec![
                Place::Folder("/d/model-keys".into()),
                Place::File("/d/mcp-catalog.key".into()),
                Place::Named {
                    under: "/d/team".into(),
                    name: "publish.key".into(),
                },
            ],
            no_write: vec!["/c".into(), "/d".into()],
            writable: vec![Place::Folder("/d/forge-auth".into())],
            brokers: vec!["/tmp/tmux-501".into()],
            anchors: vec!["/".into()],
        };
        let arg = format!("{ISO_ARG}{}", encode(&policy).unwrap());
        assert_eq!(decode(arg.as_ref()), Some(Iso::Policy(policy)));
        assert_eq!(decode("--iso=off".as_ref()), Some(Iso::Off));
        for bad in ["", "--iso=", "--iso=on", "--iso={", "off", "/bin/sh"] {
            assert_eq!(decode(bad.as_ref()), None, "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn missing_reads_the_childs_path_and_folder() {
        let findable =
            |p: &OsStr, path: Option<&OsStr>, cwd: Option<&Path>| missing(p, cwd, path).is_none();
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let server = bin.join("only-here-sb0");
        std::fs::write(&server, "#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
        let name = OsStr::new("only-here-sb0");
        assert!(!findable(name, None, None));
        assert!(findable(name, Some(bin.as_os_str()), None));
        assert!(findable(
            "./bin/only-here-sb0".as_ref(),
            None,
            Some(tmp.path())
        ));
        assert!(!findable("./bin/only-here-sb0".as_ref(), None, None));
        assert!(findable(server.as_os_str(), None, None));
    }

    /// T84-003: which entries stay on the `PATH` of a child outside. The project is the only place
    /// judged here, so no entry goes for being under a temporary folder too.
    #[cfg(unix)]
    #[test]
    fn the_outside_path_loses_every_entry_that_leads_into_a_project() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (project, own) = (root.join("Project"), root.join("own"));
        std::fs::create_dir_all(project.join("bin")).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        symlink(project.join("bin"), own.join("linked")).unwrap();
        symlink("../Project/later", own.join("dangling")).unwrap();
        symlink("loop", own.join("loop")).unwrap();
        let places = [(file_id(&project), project.clone())];
        let kept = |entries: &[PathBuf]| {
            let kept = kept_path(&std::env::join_paths(entries).unwrap(), &places);
            std::env::split_paths(&kept).collect::<Vec<_>>()
        };
        let system: Vec<PathBuf> = std::env::split_paths(SYSTEM_PATH).collect();
        let mut gone = vec![
            project.clone(),
            project.join("bin"),
            project.join("not/yet"),
            own.join("linked"),
            own.join("dangling"),
            own.join("dangling/bin"),
            own.join("../Project/bin"),
            own.join("missing/../../Project"),
            own.join("loop"),
            "bin".into(),
            ".".into(),
            "".into(),
        ];
        if cfg!(target_os = "macos") {
            gone.push(root.join("PROJECT/BIN"));
            let data = Path::new("/System/Volumes/Data");
            gone.push(data.join(project.strip_prefix("/").unwrap()).join("bin"));
        }
        for entry in &gone {
            // Alone it leaves nothing, and a child never gets an empty `PATH`.
            assert_eq!(kept(std::slice::from_ref(entry)), system, "{entry:?}");
        }
        // What stays, in its order and as it is spelled.
        let stay = [own.join("missing"), "/usr/bin".into(), own.clone()];
        assert_eq!(kept(&[&gone[..], &stay[..]].concat()), stay);
    }

    /// T84-003: a project's worktrees are its workplaces from both sides, and one seen once stays
    /// one after a command deleted git's record of it.
    #[cfg(unix)]
    #[test]
    fn a_projects_worktrees_are_workplaces_and_stay_so() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (main, tree) = (root.join("main"), root.join("tree"));
        let record = main.join(".git/worktrees/tree");
        std::fs::create_dir_all(&record).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        let dot = tree.join(".git");
        std::fs::write(&dot, format!("gitdir: {}\n", record.display())).unwrap();
        std::fs::write(record.join("commondir"), "../..\n").unwrap();
        // As git writes it, and with `worktree.useRelativePaths`.
        for gitdir in [dot.display().to_string(), "../../../../tree/.git".into()] {
            std::fs::write(record.join("gitdir"), gitdir + "\n").unwrap();
            for side in [&main, &tree] {
                let seen = worktrees(side);
                assert!(seen.contains(&main) && seen.contains(&tree), "{seen:?}");
            }
        }
        let known = |loaded| workplaces(loaded).iter().any(|(_, place)| *place == tree);
        assert!(known(Some(&main)));
        std::fs::remove_dir_all(&record).unwrap();
        assert!(known(None));
        // A pipe where git keeps a file: read as nothing, never waited for.
        std::fs::remove_file(&dot).unwrap();
        nix::unistd::mkfifo(&dot, nix::sys::stat::Mode::S_IRWXU).unwrap();
        assert!(!worktrees(&tree).contains(&main));
    }

    /// T60-002: what may start with no policy.
    #[cfg(unix)]
    #[test]
    fn an_outside_program_is_a_resolved_system_file_nobody_can_write() {
        use std::os::unix::fs::PermissionsExt;
        // `sh` is the system's; any other bare name is looked up on `outside_path` (T84-003).
        let sh = PathBuf::from("/bin/sh");
        assert_eq!(outside_program("sh".as_ref()), Ok(sh.clone()));
        assert_eq!(outside_program("/bin/sh".as_ref()), Ok(sh));
        assert!(outside_program("/usr/bin/true".as_ref()).is_ok());
        for bad in [
            "./true",
            "bin/true",
            "no-such-program-t60",
            "/no/such/program",
            "env",
            "/usr/bin/env",
        ] {
            assert!(outside_program(bad.as_ref()).is_err(), "{bad}");
        }
        // A file the person's commands own, or one under a folder they own, is refused, and so is a
        // link there to a system file: a command can point it at `/bin/sh` (T84-003).
        let tmp = tempfile::tempdir().unwrap();
        let mine = tmp.path().join("srv");
        std::fs::write(&mine, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            outside_program(mine.as_os_str())
                .unwrap_err()
                .contains("can be written")
        );
        let link = tmp.path().join("true");
        std::os::unix::fs::symlink("/usr/bin/true", &link).unwrap();
        assert!(
            outside_program(link.as_os_str())
                .unwrap_err()
                .contains("can be written")
        );
        // Closed by its mode, but the person's: a command can `chmod` it back.
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(replaceable(&mine) && !replaceable(Path::new("/usr/bin/true")));
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The interpreter line is read; `env` is refused, as is a writable interpreter.
        std::fs::write(&mine, "#!/usr/bin/env node\nx\n").unwrap();
        assert_eq!(script_head(&mine).as_deref(), Some("/usr/bin/env node"));
        std::fs::write(&mine, "#!/bin/sh\n").unwrap();
        assert_eq!(script_head(&mine).as_deref(), Some("/bin/sh"));
        assert_eq!(script_head(Path::new("/bin/sh")), None);
    }

    #[test]
    fn a_mode_not_full_has_a_start_line() {
        assert_eq!(Mode::Full.start_line(), None);
        let off = Mode::Off(Reason::NotBuilt).start_line().unwrap();
        assert!(
            off.starts_with("isolation: off: not built for this system. ")
                && off.ends_with("hae doctor says more."),
            "{off}"
        );
        let partly = Mode::ProcessOnly(Reason::NoNamespaces)
            .start_line()
            .unwrap();
        assert!(partly.starts_with("isolation: partly on: "), "{partly}");
    }
}
