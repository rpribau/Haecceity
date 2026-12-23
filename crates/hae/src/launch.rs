//! The launcher of the engine's children (`hae_config::child`, docs/design/SANDBOX-CHILDREN.md
//! §4.2): `hae __session --iso=<off | policy> <program> <args>…`. It runs before any runtime or
//! thread exists (`main`), calls `setsid` and `exec`s the program: the pid stays, so the caller's
//! group and kill bookkeeping hold. Without a readable `--iso=` it starts nothing (exit 126).

use std::process::ExitCode;

use hae_config::child::{self, Iso};

#[cfg(unix)]
pub(crate) fn run() -> ExitCode {
    use std::os::unix::ffi::OsStringExt;
    let mut args = std::env::args_os().skip(2);
    let Some(iso) = args.next().as_deref().and_then(child::decode) else {
        eprintln!("hae: isolation was not decided");
        return ExitCode::from(child::NOT_DECIDED);
    };
    let argv: Vec<std::ffi::CString> = args
        .filter_map(|a| std::ffi::CString::new(a.into_vec()).ok())
        .collect();
    if argv.is_empty() {
        eprintln!("hae: {} needs a program", child::LAUNCH_ARG);
        return ExitCode::from(127);
    }
    // Fails only for a group leader, which the engine never starts here.
    let _ = nix::unistd::setsid();
    let argv = match iso {
        Iso::Off => argv,
        Iso::Policy(policy) => match platform::under(&policy, argv) {
            Ok(argv) => argv,
            Err(e) => {
                eprintln!("hae: isolation: {e}");
                return ExitCode::from(child::NOT_DECIDED);
            }
        },
    };
    let Err(e) = nix::unistd::execvp(&argv[0], &argv);
    eprintln!("hae: cannot start {}: {e}", argv[0].to_string_lossy());
    ExitCode::from(127)
}

/// `[SA14]` A descriptor opened before the policy reads through every rule (measured), and
/// macOS has no atomic `pipe2`: a pipe another thread of the engine made a moment before the
/// spawn reaches the child open (measured: two in a hook). The launcher is one thread and
/// owns nothing yet, so everything above stdio is closed before the policy applies (SB2: on
/// Linux too, where a descriptor the engine inherited without close-on-exec reads through a mount).
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn close_inherited() {
    let fds: Vec<i32> = std::fs::read_dir("/dev/fd")
        .map(|dir| {
            dir.flatten()
                .filter_map(|e| e.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    for fd in fds.into_iter().filter(|fd| *fd > 2) {
        // The listing's own descriptor is already closed: EBADF, ignored.
        let _ = nix::unistd::close(fd);
    }
}

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use other as platform;

/// SB1 (docs/design/SANDBOX-CHILDREN.md §4.2): the child runs under `/usr/bin/sandbox-exec` (that
/// path only) with a Seatbelt profile built from the policy. Paths reach the profile only as
/// `-D` parameters, never as profile text. The pid is kept through both execs.
#[cfg(target_os = "macos")]
pub(crate) mod macos {
    use std::ffi::CString;

    use hae_config::child::{Place, Policy};

    /// The one `sandbox-exec` the launcher runs.
    pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    pub(super) fn under(policy: &Policy, argv: Vec<CString>) -> Result<Vec<CString>, String> {
        super::close_inherited();
        let (profile, params) = profile(policy);
        let mut out = vec![arg(SANDBOX_EXEC)?, arg("-p")?, arg(&profile)?];
        for (key, value) in params {
            out.push(arg("-D")?);
            out.push(arg(&format!("{key}={value}"))?);
        }
        out.extend(argv);
        Ok(out)
    }

    fn arg(s: &str) -> Result<CString, String> {
        CString::new(s).map_err(|_| "a path holds a NUL byte".to_owned())
    }

    /// The profile and its parameters. Order matters: in Seatbelt the last matching rule wins
    /// (`[SA4]`, measured), so the `no_read` rows come after the `writable` allows, and the
    /// anchors after both.
    pub(crate) fn profile(policy: &Policy) -> (String, Vec<(String, String)>) {
        let mut p = String::from("(version 1)\n(allow default)\n");
        let mut params: Vec<(String, String)> = Vec::new();
        let mut param = |prefix: &str, value: &std::path::Path| {
            let key = format!("{prefix}{}", params.len());
            params.push((key.clone(), value.to_string_lossy().into_owned()));
            key
        };
        for row in &policy.no_write {
            let w = param("W", row);
            p += &format!("(deny file-write* (subpath (param \"{w}\")))\n");
        }
        for place in &policy.writable {
            let filter = match place {
                Place::Folder(dir) | Place::File(dir) => {
                    format!("(subpath (param \"{}\"))", param("H", dir))
                }
                Place::Named { under, name } => {
                    let (t, n) = (param("T", under), param("N", std::path::Path::new(name)));
                    format!("{} {}", named(&t, &n, "$"), named(&t, &n, "/"))
                }
            };
            p += &format!("(allow file-write* {filter})\n");
        }
        for place in &policy.no_read {
            let filter = match place {
                Place::Folder(dir) => format!("(subpath (param \"{}\"))", param("R", dir)),
                Place::File(file) => format!("(literal (param \"{}\"))", param("F", file)),
                // The entry and, for a folder (a team's clone, CH8), everything below it: a path
                // rule on the folder alone leaves its files readable by their own path (T60).
                Place::Named { under, name } => {
                    let (t, n) = (param("T", under), param("N", std::path::Path::new(name)));
                    format!("{} {}", named(&t, &n, "$"), named(&t, &n, "/"))
                }
            };
            p += &format!("(deny file-read* file-write* {filter})\n");
        }
        for broker in &policy.brokers {
            let b = param("B", broker);
            p += &format!(
                "(deny file-read* file-write* network-outbound (subpath (param \"{b}\")))\n"
            );
        }
        for anchor in &policy.anchors {
            let a = param("A", anchor);
            p += &format!("(deny file-write-unlink (literal (param \"{a}\")))\n");
            // T60-004: an ancestor that does not exist yet cannot be made (as a link to a folder
            // of the command's own) until the engine makes it.
            if std::fs::symlink_metadata(anchor).is_err() {
                p += &format!("(deny file-write-create (literal (param \"{a}\")))\n");
            }
        }
        p += "(deny appleevent-send)\n(deny lsopen)\n";
        // T60-005: the disk daemon acts for its caller outside every path rule: through it a
        // command could unmount the volume of a protected folder and mount it elsewhere.
        p += "(deny mach-lookup (global-name \"com.apple.DiskArbitration.diskarbitrationd\"))\n";
        // `ps` is setuid, which no sandboxed process may exec (M10); it can only list processes.
        p += "(allow process-exec (literal \"/bin/ps\") (with no-sandbox))\n";
        (p, params)
    }

    /// `<T>/<one folder>/<N>` followed by `end` (`$`: the path itself; `/`: below it).
    fn named(t: &str, n: &str, end: &str) -> String {
        format!(
            "(regex (string-append \"^\" (regex-quote (param \"{t}\")) \"/[^/]+/\" \
             (regex-quote (param \"{n}\")) \"{end}\"))"
        )
    }
}

/// SB2 (docs/design/SANDBOX-CHILDREN.md §4.2, docs/design/notes/SB2.md): Linux. The launcher is
/// one thread with no runtime (`main`). It makes a user and mount namespace of its own and gives
/// the policy's places their view in it: every folder a command could rename made a mount point
/// (M5), each `no_write` row a read-only bind, each secret an empty unreadable tmpfs or a dead
/// `/dev/null`. Then it enters a Landlock domain, for one rule: a child cannot ptrace, or reach
/// through `/proc`, a process outside its domain, which is the only way around the mounts (L2,
/// L8). A policy with no rows (`ProcessOnly`) gets the domain only. Every failure names its step
/// and starts nothing; the engine's start-up probe reads the `namespace:` and `landlock:` ones.
#[cfg(target_os = "linux")]
pub(crate) mod linux {
    use std::ffi::CString;
    use std::path::{Path, PathBuf};

    use hae_config::child::{Place, Policy};
    use nix::mount::{MsFlags, mount};

    /// The prefix of a refused namespace (steps 2 and 3): a container's seccomp profile, Ubuntu's
    /// AppArmor rule for unprivileged user namespaces, a kernel built without them.
    pub(crate) const NAMESPACE: &str = "namespace";
    /// The prefix of a missing Landlock (before Linux 5.19, whose ABI 1 cannot grant `Refer`, or not enabled at boot).
    pub(crate) const LANDLOCK: &str = "landlock";

    /// Debug builds only: every step on stderr, for a test log read from CI alone.
    pub(crate) const TRACE_ENV: &str = "HAE_TEST_LAUNCH_TRACE";

    pub(super) fn under(policy: &Policy, argv: Vec<CString>) -> Result<Vec<CString>, String> {
        super::close_inherited();
        one_thread()?;
        if *policy != Policy::default() {
            links_hold(policy)?;
            namespace(policy)?;
        }
        domain()?;
        Ok(argv)
    }

    fn trace(what: &str) {
        #[cfg(debug_assertions)]
        if std::env::var_os(TRACE_ENV).is_some() {
            eprintln!("hae: launch: {what}");
        }
        #[cfg(not(debug_assertions))]
        let _ = what;
    }

    /// `unshare(CLONE_NEWUSER)` is refused to a process with threads; `main` starts the launcher
    /// before any runtime, and this says so if that ever changes.
    fn one_thread() -> Result<(), String> {
        let threads = std::fs::read_dir("/proc/self/task").map_or(0, |d| d.count());
        if threads == 1 {
            Ok(())
        } else {
            Err(format!(
                "the launcher has {threads} threads (a user namespace needs one)"
            ))
        }
    }

    /// A link among the anchors (a config folder linked into a dotfiles repository) must still
    /// name a place of this policy. A command can re-point a link in a folder it may write and no
    /// mount can stop that (Linux cannot pin a directory entry; macOS's rule does), so once one
    /// moved every child is refused, the probe included (fail closed).
    fn links_hold(policy: &Policy) -> Result<(), String> {
        for anchor in &policy.anchors {
            if !std::fs::symlink_metadata(anchor).is_ok_and(|m| m.file_type().is_symlink()) {
                continue;
            }
            let to = std::fs::canonicalize(anchor)
                .map_err(|e| format!("{} was moved: {e}", anchor.display()))?;
            if !policy.anchors.contains(&to) && !policy.no_write.contains(&to) {
                return Err(format!(
                    "{} was moved: it now names {}",
                    anchor.display(),
                    to.display()
                ));
            }
        }
        Ok(())
    }

    /// Steps 2 to 5 of §4.2.
    fn namespace(policy: &Policy) -> Result<(), String> {
        use nix::sched::{CloneFlags, unshare};
        let (uid, gid) = (nix::unistd::getuid(), nix::unistd::getgid());
        unshare(CloneFlags::CLONE_NEWUSER | CloneFlags::CLONE_NEWNS)
            .map_err(|e| format!("{NAMESPACE}: unshare: {e}"))?;
        // The child keeps its uid; setgroups is denied first, which an unprivileged gid_map needs.
        for (file, text) in [
            ("/proc/self/setgroups", "deny".to_owned()),
            ("/proc/self/uid_map", format!("{uid} {uid} 1")),
            ("/proc/self/gid_map", format!("{gid} {gid} 1")),
        ] {
            std::fs::write(file, text).map_err(|e| format!("{NAMESPACE}: {file}: {e}"))?;
        }
        // Nothing done here reaches the engine's namespace, and nothing of it reaches here.
        mount(
            None::<&str>,
            "/",
            None::<&str>,
            MsFlags::MS_REC | MsFlags::MS_PRIVATE,
            None::<&str>,
        )
        .map_err(|e| format!("{NAMESPACE}: private /: {e}"))?;
        trace(&format!("namespace made (uid {uid}, gid {gid})"));
        for anchor in pinned(policy) {
            bind(&anchor)?;
        }
        // The writable places first: the `no_write` bind above them is recursive, so they ride
        // along writable, and its read-only remount changes that one mount only.
        for place in &policy.writable {
            for path in matches(place).into_iter().filter(|p| p.is_dir()) {
                bind(&path)?;
            }
        }
        for row in policy.no_write.iter().filter(|p| p.exists()) {
            bind(row)?;
            read_only(row, MsFlags::empty())?;
        }
        for place in &policy.no_read {
            for path in matches(place) {
                hide(&path)?;
            }
        }
        for broker in policy.brokers.iter().filter(|b| b.is_dir()) {
            hide(broker)?;
        }
        // The working folder inherited from the engine sits on the mount these now cover: a
        // relative path from it would read under the tmpfs and write under the read-only bind.
        // Entered again by its name, it is the one under the new mounts (or refused, inside a
        // hidden place).
        let cwd = std::env::current_dir().map_err(|e| format!("its folder: {e}"))?;
        std::env::set_current_dir(&cwd)
            .map_err(|e| format!("its folder {}: {e}", cwd.display()))?;
        // Until exec this process holds every capability of its namespace, so the `chdir` above
        // passes a hidden (mode 000) folder; `access` checks without them (the uid is not 0).
        nix::unistd::access(&cwd, nix::unistd::AccessFlags::X_OK)
            .map_err(|e| format!("its folder {}: {e}", cwd.display()))?;
        Ok(())
    }

    /// The anchors a command could rename (their parent is writable), each made a mount point of
    /// its own: `rename` and `rmdir` of a mount point are refused (EBUSY), so the paths of the
    /// rows below keep naming what they named at start (M5, `[SA5]`). Outer first. None inside a
    /// `no_write`, `no_read` or broker row: a mount of its own there would escape the read-only
    /// bind above it.
    fn pinned(policy: &Policy) -> Vec<PathBuf> {
        let rows: Vec<&Path> = (policy.no_write.iter().map(PathBuf::as_path))
            .chain(policy.brokers.iter().map(PathBuf::as_path))
            .chain(policy.no_read.iter().filter_map(|p| match p {
                Place::Folder(p) | Place::File(p) => Some(p.as_path()),
                Place::Named { .. } => None,
            }))
            .collect();
        let mut pins: Vec<PathBuf> = (policy.anchors.iter())
            .filter(|a| std::fs::symlink_metadata(a).is_ok_and(|m| m.is_dir()))
            .filter_map(|a| std::fs::canonicalize(a).ok())
            .filter(|a| {
                a.parent().is_some_and(|parent| {
                    nix::unistd::access(parent, nix::unistd::AccessFlags::W_OK).is_ok()
                })
            })
            .filter(|a| !rows.iter().any(|row| a.starts_with(row)))
            .collect();
        pins.sort_by_key(|a| (a.components().count(), a.clone()));
        pins.dedup();
        pins
    }

    /// The paths a place names now: itself when it exists; for a `Named` row every
    /// `<under>/<entry>/<name>` that exists (read at each launch).
    fn matches(place: &Place) -> Vec<PathBuf> {
        match place {
            Place::Folder(p) | Place::File(p) => {
                Some(p.clone()).filter(|p| p.exists()).into_iter().collect()
            }
            Place::Named { under, name } => (std::fs::read_dir(under).into_iter().flatten())
                .flatten()
                .map(|entry| entry.path().join(name))
                .filter(|p| p.exists())
                .collect(),
        }
    }

    fn bind(path: &Path) -> Result<(), String> {
        mount(
            Some(path),
            path,
            None::<&str>,
            MsFlags::MS_BIND | MsFlags::MS_REC,
            None::<&str>,
        )
        .map_err(|e| format!("bind {}: {e}", path.display()))?;
        trace(&format!("bound {}", path.display()));
        Ok(())
    }

    /// A folder: an empty tmpfs over it, read-only, mode 000 (`ls` and `cat` say "Permission
    /// denied", and nothing is under it). A file: `/dev/null` over it on a `nodev` mount, so
    /// opening it is refused rather than empty.
    fn hide(path: &Path) -> Result<(), String> {
        let fail = |e: nix::Error| format!("hide {}: {e}", path.display());
        if path.is_dir() {
            mount(
                Some("tmpfs"),
                path,
                Some("tmpfs"),
                MsFlags::MS_RDONLY | MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOEXEC,
                Some("mode=000,size=4k"),
            )
            .map_err(fail)?;
        } else {
            mount(
                Some("/dev/null"),
                path,
                None::<&str>,
                MsFlags::MS_BIND,
                None::<&str>,
            )
            .map_err(fail)?;
            read_only(
                path,
                MsFlags::MS_NODEV | MsFlags::MS_NOEXEC | MsFlags::MS_NOSUID,
            )?;
        }
        trace(&format!("hidden {}", path.display()));
        Ok(())
    }

    /// `path`'s mount made read-only (and `extra`), every flag it has kept: in a user namespace a
    /// remount that drops `nosuid`, `nodev` or `noexec`, or changes the access-time rule, of a
    /// mount it inherited is refused (the kernel's locked flags), so they are read back first.
    fn read_only(path: &Path, extra: MsFlags) -> Result<(), String> {
        use nix::sys::statvfs::{FsFlags, statvfs};
        let fail = |e: nix::Error| format!("read-only {}: {e}", path.display());
        let has = statvfs(path).map_err(fail)?.flags();
        let mut flags = MsFlags::MS_REMOUNT | MsFlags::MS_BIND | MsFlags::MS_RDONLY | extra;
        for (st, ms) in [
            (FsFlags::ST_NOSUID, MsFlags::MS_NOSUID),
            (FsFlags::ST_NODEV, MsFlags::MS_NODEV),
            (FsFlags::ST_NOEXEC, MsFlags::MS_NOEXEC),
            (FsFlags::ST_NOATIME, MsFlags::MS_NOATIME),
            (FsFlags::ST_NODIRATIME, MsFlags::MS_NODIRATIME),
            (FsFlags::ST_RELATIME, MsFlags::MS_RELATIME),
        ] {
            if has.contains(st) {
                flags |= ms;
            }
        }
        // A remount without an access-time flag means `relatime`; a `strictatime` mount must say so.
        if !has.intersects(FsFlags::ST_NOATIME | FsFlags::ST_RELATIME) {
            flags |= MsFlags::MS_STRICTATIME;
        }
        mount(None::<&str>, path, None::<&str>, flags, None::<&str>).map_err(fail)?;
        trace(&format!("read-only {}", path.display()));
        Ok(())
    }

    /// Step 6: a Landlock domain that handles one right nobody uses (making a block device) and
    /// grants it everywhere, enforced with `no_new_privs`. It restricts no file; it exists for
    /// the process rule of L2 and brings L3 (no `mount`, `umount`, `pivot_root`; setuid gains
    /// nothing). `Refer` is granted everywhere too: every domain refuses a link or rename into
    /// another folder (EXDEV) unless a rule grants it, and git stores each object that way
    /// (`objects/tmp_obj_*` linked into `objects/xx/`). ABI 1 (Linux 5.13 to 5.18) cannot grant
    /// it, so there the domain is not fully enforced and the answer is `NoLandlock`.
    /// Docs: https://docs.kernel.org/userspace-api/landlock.html (`LANDLOCK_ACCESS_FS_REFER`).
    fn domain() -> Result<(), String> {
        use landlock::{
            AccessFs, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus,
        };
        let fail = |e: &dyn std::fmt::Display| format!("{LANDLOCK}: {e}");
        let root = PathFd::new("/").map_err(|e| fail(&e))?;
        let status = Ruleset::default()
            .handle_access(AccessFs::MakeBlock | AccessFs::Refer)
            .map_err(|e| fail(&e))?
            .create()
            .map_err(|e| fail(&e))?
            .add_rule(PathBeneath::new(
                root,
                AccessFs::MakeBlock | AccessFs::Refer,
            ))
            .map_err(|e| fail(&e))?
            .restrict_self()
            .map_err(|e| fail(&e))?;
        trace(&format!(
            "landlock {:?}, no_new_privs {}",
            status.landlock, status.no_new_privs
        ));
        if status.ruleset != RulesetStatus::FullyEnforced || !status.no_new_privs {
            return Err(format!("{LANDLOCK}: not enforced ({:?})", status.landlock));
        }
        Ok(())
    }
}

/// Neither macOS nor Linux: the engine decides `Off(NotBuilt)` and never hands a policy.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other {
    pub(super) fn under(
        _policy: &hae_config::child::Policy,
        argv: Vec<std::ffi::CString>,
    ) -> Result<Vec<std::ffi::CString>, String> {
        Ok(argv)
    }
}
