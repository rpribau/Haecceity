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

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The launcher's first argument (a hidden subcommand of `hae`).
pub const LAUNCH_ARG: &str = "__session";

static LAUNCHER: OnceLock<PathBuf> = OnceLock::new();

/// This process's launcher: the running `hae` binary (`main` sets it once).
pub fn set_launcher(exe: PathBuf) {
    let _ = LAUNCHER.set(exe);
}

/// `program` as a child the engine starts. Through the launcher whenever there is one (T54-024:
/// a program the engine cannot find, because the child's `PATH` or folder differs, is the launcher's
/// to fail to `exec`, never started bare); otherwise `program` itself.
pub fn command(program: impl AsRef<OsStr>) -> tokio::process::Command {
    command_in(program, None)
}

/// [`command`] for a child the caller will start in `cwd`: a relative program (`./srv.sh`) is
/// looked for there, as `exec` will find it, not in the engine's folder.
pub fn command_in(program: impl AsRef<OsStr>, cwd: Option<&Path>) -> tokio::process::Command {
    let program = program.as_ref();
    match LAUNCHER.get() {
        Some(launcher) => {
            let mut cmd = tokio::process::Command::new(launcher);
            cmd.arg(LAUNCH_ARG)
                .arg(found(program, cwd, None).unwrap_or_else(|| program.to_owned()));
            cmd
        }
        None => tokio::process::Command::new(program),
    }
}

/// [`command`] as a `std::process::Command`, for the engine's synchronous children (probes, openers,
/// `git`). T54-017: every child the engine starts goes through the launcher, except one that must
/// keep the terminal on purpose (none today).
pub fn std_command(program: impl AsRef<OsStr>) -> std::process::Command {
    let program = program.as_ref();
    match LAUNCHER.get() {
        Some(launcher) => {
            let mut cmd = std::process::Command::new(launcher);
            cmd.arg(LAUNCH_ARG)
                .arg(found(program, None, None).unwrap_or_else(|| program.to_owned()));
            cmd
        }
        None => std::process::Command::new(program),
    }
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
    std::env::split_paths(&search)
        .map(|dir| dir.join(program))
        .find(|p| is_executable(p))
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
