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

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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
            Self::Disabled => "turned off in your settings".into(),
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
        },
        on => match (encode(&model), encode(&engine_git)) {
            (Some(model), Some(engine_git)) => Decided {
                mode: on,
                model,
                engine_git,
            },
            _ => Decided {
                mode: Mode::Off(Reason::ProbeFailed("a folder name is not UTF-8".into())),
                model: OFF.into(),
                engine_git: OFF.into(),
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

static MAKE: OnceLock<Vec<PathBuf>> = OnceLock::new();
static MADE: std::sync::Once = std::sync::Once::new();

/// SB2 (Linux): folders the engine makes (0700, with their parents) before its first child
/// under a policy, so a mount covers them: a `no_write` folder that does not exist yet has no
/// mount over it, and a command could make it, or a link in its place. Before the first child,
/// not at start: a command that starts none (`hae key set`) makes nothing. Once per process.
pub fn make_before_first_child(dirs: Vec<PathBuf>) {
    let _ = MAKE.set(dirs);
}

fn make_folders() {
    MADE.call_once(|| {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        for dir in MAKE.get().into_iter().flatten() {
            // A folder that cannot be made is a spawn that the launcher's mounts do not cover;
            // the start-up probe saw the rest hold, and a later write by the engine fails as before.
            let _ = builder.create(dir);
        }
    });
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
    // T60-002: a program that starts with no policy is never one a child can replace; one that
    // is, starts inside (the engine says so at start, `outside_problem`).
    let (class, outside) = match (class, ISOLATION.get().map(|d| &d.mode)) {
        (Class::Outside, Some(Mode::Full | Mode::ProcessOnly(_))) => match outside_program(program)
        {
            Ok(path) => (class, Some(path.into_os_string())),
            Err(_) => (Class::Model, None),
        },
        _ => (class, None),
    };
    if class != Class::Outside {
        make_folders();
    }
    let mut args = vec![OsString::from(LAUNCH_ARG)];
    args.extend(iso_arg(class).map(OsString::from));
    let starts_outside = outside.is_some();
    args.push(
        outside.unwrap_or_else(|| found(program, cwd, None).unwrap_or_else(|| program.to_owned())),
    );
    Some((launcher, args, starts_outside))
}

/// Where a program that starts with no policy is looked up when it has no `/`: system folders
/// only, never the engine's own `PATH` (T60-002). It is also the `PATH` such a child starts with
/// (T84-003): a program it runs by a bare name is never one a command planted. A caller that sets
/// `PATH` itself afterwards (the person's `environment` of a server) keeps its own.
pub const OUTSIDE_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// T60-002: the file an outside item's `program` is, by its resolved absolute path; or why it
/// cannot start with no policy. The program (a name with no `/` is looked up in
/// [`OUTSIDE_PATH`] only; a relative path is refused), the interpreter of a script and every
/// folder above them must be places the person's own commands cannot write (`access(2)`, links
/// followed): otherwise a command writes there and the next start runs it with no policy. A
/// script whose interpreter is `env` is refused (`env` looks the interpreter up on the child's
/// `PATH`).
// shortcut: only the first interpreter of a chain is read (not a script's interpreter's own
// interpreter), and a file is judged by what its permissions say now.
pub fn outside_program(program: &OsStr) -> Result<PathBuf, String> {
    let path = Path::new(program);
    let named = if program.to_string_lossy().contains('/') {
        if !path.is_absolute() {
            return Err("it is not an absolute path (name the program by its full path)".into());
        }
        path.to_owned()
    } else {
        std::env::split_paths(OUTSIDE_PATH)
            .map(|dir| dir.join(path))
            .find(|p| is_executable(p))
            .ok_or_else(|| format!("it is not in {OUTSIDE_PATH}"))?
    };
    let real = std::fs::canonicalize(&named).map_err(|e| format!("{}: {e}", named.display()))?;
    out_of_reach(&real)?;
    if let Some(head) = script_head(&real) {
        let interpreter = head.split_whitespace().next().unwrap_or_default();
        if interpreter.rsplit('/').next() == Some("env") {
            return Err(format!(
                "{} starts with #!{head}, and env finds its program on PATH",
                real.display()
            ));
        }
        let interpreter = std::fs::canonicalize(interpreter)
            .map_err(|e| format!("the interpreter of {}: {e}", real.display()))?;
        out_of_reach(&interpreter)?;
    }
    Ok(real)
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

/// `real` and every folder above it: not writable by this person's commands.
fn out_of_reach(real: &Path) -> Result<(), String> {
    #[cfg(unix)]
    for p in real.ancestors() {
        if nix::unistd::access(p, nix::unistd::AccessFlags::W_OK).is_ok() {
            return Err(format!(
                "{} can be written by your own commands, so the agent could replace it",
                p.display()
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = real;
    Ok(())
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
                cmd.env("PATH", OUTSIDE_PATH);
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
                cmd.env("PATH", OUTSIDE_PATH);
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

    /// T60-002: what may start with no policy.
    #[cfg(unix)]
    #[test]
    fn an_outside_program_is_a_resolved_system_file_nobody_can_write() {
        use std::os::unix::fs::PermissionsExt;
        // A bare name is looked up in the system folders only, never on this process's `PATH`.
        let sh = std::fs::canonicalize("/bin/sh").unwrap();
        assert_eq!(outside_program("sh".as_ref()), Ok(sh.clone()));
        assert_eq!(outside_program("/bin/sh".as_ref()), Ok(sh));
        assert!(outside_program("/usr/bin/true".as_ref()).is_ok());
        for bad in [
            "./true",
            "bin/true",
            "no-such-program-t60",
            "/no/such/program",
        ] {
            assert!(outside_program(bad.as_ref()).is_err(), "{bad}");
        }
        // A file the person's commands own, or one under a folder they own, is refused, a link
        // from there to a system file is not (the link is not what runs).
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
        assert_eq!(
            outside_program(link.as_os_str()),
            Ok(std::fs::canonicalize("/usr/bin/true").unwrap())
        );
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
