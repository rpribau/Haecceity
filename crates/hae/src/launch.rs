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
    if let Iso::Policy(policy) = iso {
        // No brokers: a policy that closes no sockets (`ProcessOnly`).
        let own = (!policy.brokers.is_empty()).then(sessions::own).flatten();
        let env = sessions::environment(!policy.brokers.is_empty(), own.as_deref());
        let Err(e) = platform::run(policy, own.as_deref(), &argv, &env);
        eprintln!("hae: isolation: {e}");
        return ExitCode::from(child::NOT_DECIDED);
    }
    let Err(e) = nix::unistd::execvp(&argv[0], &argv);
    eprintln!("hae: cannot start {}: {e}", argv[0].to_string_lossy());
    ExitCode::from(127)
}

/// T117-004: the folder of the multiplexer sessions a command under a policy starts itself.
#[cfg(unix)]
mod sessions {
    use std::ffi::{CString, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};

    use nix::unistd::{Pid, User, getpid, getuid};

    /// Where `screen`, `tmux`, `zellij` and `abduco` are told to keep their sockets.
    const FOLDERS: [&str; 4] = [
        "SCREENDIR",
        "TMUX_TMPDIR",
        "ZELLIJ_SOCKET_DIR",
        "ABDUCO_SOCKET_DIR",
    ];

    /// The session `hae` itself runs in: closed to the child, which would only try to nest in it.
    const SESSION: [&str; 8] = [
        "STY",
        "TMUX",
        "TMUX_PANE",
        "ZELLIJ",
        "ZELLIJ_SESSION_NAME",
        "ZELLIJ_PANE_ID",
        "ABDUCO_SESSION",
        "ABDUCO_SOCKET",
    ];

    /// The folders the multiplexers make below theirs. They are here before the command, which may
    /// make none: a folder moved in would bring the sockets it holds.
    pub(super) fn below() -> Vec<String> {
        let uid = getuid();
        let mut below = vec![format!("tmux-{uid}"), "contract_version_1".into()];
        if let Ok(Some(user)) = User::from_uid(uid) {
            below.extend(["abduco".into(), format!("abduco/{}", user.name)]);
        }
        below
    }

    /// A new folder for this one command: `/tmp`, since a socket's path has 104 bytes at most.
    pub(super) fn own() -> Option<PathBuf> {
        let temp = Path::new("/tmp").canonicalize().ok()?;
        let prefix = format!("hae-sessions-{}-", getuid());
        sweep(&temp, &prefix);
        let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        let own = temp.join(format!("{prefix}{}-{:x}", getpid(), now.as_micros()));
        // One that is there already is somebody else's.
        let make = |dir: &Path| std::fs::DirBuilder::new().mode(0o700).create(dir).ok();
        make(&own)?;
        for name in below() {
            make(&own.join(name))?;
        }
        Some(own)
    }

    /// Removes the empty folders of commands that ended. One a daemon still counts on is made by
    /// nobody again: the policy refuses its name.
    fn sweep(temp: &Path, prefix: &str) {
        for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let pid = (name.to_str())
                .and_then(|n| n.strip_prefix(prefix)?.split('-').next()?.parse().ok());
            let Some(pid) = pid.filter(|pid| *pid > 0) else {
                continue;
            };
            if nix::sys::signal::kill(Pid::from_raw(pid), None) == Err(nix::errno::Errno::ESRCH) {
                for name in below().iter().rev() {
                    let _ = std::fs::remove_dir(entry.path().join(name));
                }
                let _ = std::fs::remove_dir(entry.path());
            }
        }
    }

    /// This process's environment, with (`closed`) the person's own sessions taken out of it.
    pub(super) fn environment(closed: bool, own: Option<&Path>) -> Vec<CString> {
        let pair = |name: &OsStr, value: &OsStr| {
            CString::new([name.as_bytes(), b"=", value.as_bytes()].concat()).ok()
        };
        let persons = |name: &OsStr| {
            closed && (FOLDERS.iter().chain(&SESSION)).any(|persons| name == *persons)
        };
        let kept = std::env::vars_os().filter(|(name, _)| !persons(name));
        let mut env: Vec<CString> = kept.filter_map(|(n, v)| pair(&n, &v)).collect();
        if let Some(own) = own {
            env.extend((FOLDERS.iter()).filter_map(|n| pair(n.as_ref(), own.as_os_str())));
        }
        env
    }
}

#[cfg(not(target_os = "macos"))]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

/// SB1 (docs/design/SANDBOX-CHILDREN.md §4.2): the child runs under `/usr/bin/sandbox-exec` (that
/// path only) with a Seatbelt profile built from the policy. Paths reach the profile only as
/// `-D` parameters, never as profile text. The pid is kept through both execs.
#[cfg(target_os = "macos")]
pub(crate) mod macos {
    use std::convert::Infallible;
    use std::ffi::CString;
    use std::path::{Path, PathBuf};

    use hae_config::child::{EnvFiles, MULTIPLEXERS, Place, Policy};

    /// The one `sandbox-exec` the launcher runs.
    pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    /// Returns only when it could not start.
    pub(super) fn run(
        mut policy: Policy,
        own: Option<&Path>,
        argv: &[CString],
        env: &[CString],
    ) -> Result<Infallible, String> {
        close_inherited();
        let mut open = Vec::new();
        if !policy.brokers.is_empty() {
            let (sessions, others) = bound_sockets(local_git(argv));
            policy.brokers.extend(sessions);
            open = others;
        }
        // Another folder with such a name in it may not take the place of one of these.
        let above = |p: &PathBuf| {
            p.ancestors()
                .skip(1)
                .map(Path::to_owned)
                .collect::<Vec<_>>()
        };
        let rows = policy.brokers.iter().chain(&open);
        let mut anchors: Vec<PathBuf> = rows.flat_map(above).collect();
        anchors.append(&mut policy.anchors);
        anchors.sort();
        anchors.dedup();
        policy.anchors = anchors;
        let (profile, params) = profile(&policy, own, &open);
        let mut out = vec![arg(SANDBOX_EXEC)?, arg("-p")?, arg(&profile)?];
        for (key, value) in params {
            out.push(arg("-D")?);
            out.push(arg(&format!("{key}={value}"))?);
        }
        out.extend_from_slice(argv);
        nix::unistd::execve(&out[0], &out, env).map_err(|e| format!("{SANDBOX_EXEC}: {e}"))
    }

    /// The paths of the sockets this account's programs hold now: those of the multiplexers, and
    /// of the others those that are private (what [`profile`] closes unless it is named). With
    /// `few`, for a program that connects to nothing, those stay closed: asking costs an `lsof`.
    fn bound_sockets(few: bool) -> (Vec<PathBuf>, Vec<PathBuf>) {
        // T126-002: every command pays this, git's 2 s reads of the project included. So only the
        // sockets are walked (`-d cwd` would add every process), with no blocking calls (`-b`).
        let lsof = |of: &[&str]| {
            std::process::Command::new("/usr/sbin/lsof")
                .args(["-w", "-nP", "-b", "-l", "-Fpcftn"])
                .args(of)
                .env_clear()
                .env("LC_ALL", "C")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output()
                .map_or_else(|_| Vec::new(), |o| o.stdout)
        };
        let out = lsof(&["-U"]);
        let private = |p: &Path| {
            std::fs::metadata(p)
                .is_ok_and(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 7 == 0)
        };
        // A socket bound by a relative name is found from its program's folder, and a terminal's
        // other end among its program's files.
        let (mut sessions, mut others) = (parse_lsof(&out).0, Vec::new());
        let asked = holders(&out, |p| !few && private(p));
        if !asked.is_empty() {
            // Only from this answer: without it none of them is opened.
            let (more, known) = parse_lsof(&lsof(&["-p", &asked]));
            sessions.extend(more);
            others = known;
        }
        let there = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
            let real = paths.iter().filter_map(|p| p.canonicalize().ok());
            // A name that is not UTF-8 cannot be a row.
            real.filter(|p| p.to_str().is_some()).collect()
        };
        let others = there(others).into_iter().filter(|p| private(p)).collect();
        (there(sessions), others)
    }

    /// Whether this is git on what is on the disk, which the engine itself starts many times in a
    /// row, against a deadline (T126-002). Over the network its `ssh` may ask an agent's socket.
    fn local_git(argv: &[CString]) -> bool {
        const NETWORK: [&[u8]; 6] = [
            b"clone",
            b"fetch",
            b"ls-remote",
            b"pull",
            b"push",
            b"submodule",
        ];
        let program = argv[0].to_bytes().rsplit(|b| *b == b'/').next();
        program == Some(b"git") && !argv.iter().any(|a| NETWORK.contains(&a.to_bytes()))
    }

    /// The processes (`lsof -p`'s list) to ask for all their files: those that hold a socket bound by
    /// a relative name, or a `private` one, which stays open only if no terminal is found there.
    fn holders(out: &[u8], private: impl Fn(&Path) -> bool) -> String {
        let (mut pid, mut kind, mut found) = ("", "", Vec::new());
        let text = String::from_utf8_lossy(out);
        for line in text.lines() {
            let (field, value) = line.split_at(line.len().min(1));
            match field {
                "p" => pid = value,
                "t" => kind = value,
                "n" if kind == "unix"
                    && !value.is_empty()
                    && !value.starts_with("->")
                    && (!value.starts_with('/') || private(Path::new(value))) =>
                {
                    found.push(pid);
                }
                _ => {}
            }
        }
        found.dedup();
        found.join(",")
    }

    /// `lsof`'s fields `c` (the program), `f` (the descriptor, or `cwd`), `t` (its type) and `n` (the
    /// name). A bound socket's is its path, from the program's folder when relative; a peer's is
    /// `->…`. T134-004: the sockets of a program that holds the other end of a terminal
    /// (`/dev/ptmx`) are in neither list, so [`SESSION`] judges them: whatever it is called, it is a
    /// multiplexer or a terminal, and what it is sent may be typed into the person's window.
    fn parse_lsof(out: &[u8]) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let (mut sessions, mut others) = (Vec::new(), Vec::new());
        let (mut multiplexer, mut fd, mut kind, mut cwd) = (false, "", "", Path::new(""));
        let (mut pid, mut terminals) = ("", Vec::new());
        let text = String::from_utf8_lossy(out);
        for line in text.lines() {
            let (field, value) = line.split_at(line.len().min(1));
            match field {
                "p" => pid = value,
                "c" => {
                    multiplexer = MULTIPLEXERS.iter().any(|m| value.starts_with(m));
                    cwd = Path::new("");
                }
                "f" => (fd, kind) = (value, ""),
                "t" => kind = value,
                "n" if fd == "cwd" => cwd = Path::new(value),
                "n" if value == "/dev/ptmx" => terminals.push(pid),
                "n" if kind == "unix" && !value.starts_with("->") && !value.is_empty() => {
                    match multiplexer {
                        true => sessions.push(cwd.join(value)),
                        false => others.push((pid, cwd.join(value))),
                    }
                }
                _ => {}
            }
        }
        sessions.retain(|p| p.is_absolute());
        others.retain(|(pid, p)| p.is_absolute() && !terminals.contains(pid));
        (sessions, others.into_iter().map(|(_, p)| p).collect())
    }

    /// `[SA14]` A descriptor opened before the policy reads through every rule (measured), and
    /// macOS has no atomic `pipe2`: a pipe another thread of the engine made a moment before the
    /// spawn reaches the child open (measured: two in a hook). The launcher is one thread and
    /// owns nothing yet, so everything above stdio is closed before the profile applies.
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

    fn arg(s: &str) -> Result<CString, String> {
        CString::new(s).map_err(|_| "a path holds a NUL byte".to_owned())
    }

    /// T117-004: what a multiplexer's socket or pipe is, wherever it is and whenever it was made. A
    /// profile cannot ask who holds a socket, but `screen`, `tmux`, `dtach` and `abduco` make
    /// theirs with no permission for others in the same step as its name (read in their sources).
    /// `zellij` does so a moment later, so its folder's name counts too (`contract_version_1`,
    /// `0.43.1`). A private pipe is common, so only `screen`'s name for one counts: `<pid>.<name>`.
    // shortcut: a private socket another program makes after the command began is closed as well,
    // the command's own included, outside its sessions folder: the kernel tells none of them apart.
    const SESSION: &str = r##"(require-any
        (require-all (vnode-type SOCKET) (require-any
            (require-not (require-any
                (file-mode #o0001) (file-mode #o0002) (file-mode #o0004)))
            (regex #"/(contract_version_[0-9]+|[0-9]+\.[0-9]+\.[0-9]+)/[^/]+$")))
        (require-all (vnode-type FIFO) (regex #"/[0-9]+\.[^/]+$")
            (require-not (require-any
                (file-mode #o0001) (file-mode #o0002) (file-mode #o0004)))))"##;

    /// The sockets of ssh's and GnuPG's agents, which a script starts as it needs them. A private
    /// socket keeps its last name, so no session can take one of these.
    const AGENT: &str = r##"(regex #"/(agent\.[0-9]+|s\.[^/]+\.agent\.[^/]+|S\.(gpg-agent|scdaemon|keyboxd|dirmngr|uiserver)[^/]*)$")"##;

    /// The profile and its parameters. Order matters: in Seatbelt the last matching rule wins
    /// (`[SA4]`, measured), so the `no_read` rows come after the `writable` allows, and the
    /// anchors after both.
    ///
    /// `own`: the folder of the command's own multiplexer sessions; `open`: private sockets that
    /// other programs held before it (T117-004).
    fn profile(
        policy: &Policy,
        own: Option<&Path>,
        open: &[PathBuf],
    ) -> (String, Vec<(String, String)>) {
        let mut p = String::from("(version 1)\n(allow default)\n");
        let mut params: Vec<(String, String)> = Vec::new();
        let mut param = |prefix: &str, value: &std::path::Path| {
            let key = format!("{prefix}{}", params.len());
            params.push((key.clone(), value.to_string_lossy().into_owned()));
            key
        };
        // T95-001: `.env` files, before every other row, so what these open opens no protected
        // place. The kernel judges the opened file, so the name a command uses does not matter; a
        // rename, a removal and a hard link are refused with the read, since each leads to the same
        // content under another name; T95-003: a write to one that is there too (it asks as a read
        // does). Listing the file and making one stay possible.
        for rule in &policy.env {
            let (filter, folders) = match &rule.files {
                EnvFiles::File(file) => {
                    (format!("(literal (param \"{}\"))", param("E", file)), false)
                }
                EnvFiles::Named(pattern) => {
                    let regex = param("E", std::path::Path::new(&wildcard_regex(pattern)));
                    // `*.env.*` covers what a folder `x.env.d` holds: it keeps its name too. A
                    // folder named `.env` (a Python environment) is as any other.
                    (
                        format!("(regex (param \"{regex}\"))"),
                        pattern.ends_with('*'),
                    )
                }
            };
            let action = if rule.open { "allow" } else { "deny" };
            p += &format!(
                "({action} file-read-data file-write-data file-write-unlink file-link \
                 (require-all (vnode-type REGULAR-FILE) {filter}))\n"
            );
            if folders {
                p += &format!(
                    "({action} file-write-unlink \
                     (require-all (vnode-type DIRECTORY) {filter}))\n"
                );
            }
        }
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
        if !policy.brokers.is_empty() {
            let mut inside = String::new();
            if let Some(own) = own {
                let below = super::sessions::below();
                let folders = below.iter().map(|name| own.join(name));
                for folder in std::iter::once(own.to_owned()).chain(folders) {
                    let s = param("S", &folder);
                    p += &format!(
                        "(deny file-write-create file-write-unlink (literal (param \"{s}\")))\n"
                    );
                    inside += &format!(
                        " (regex (string-append \"^\" (regex-quote (param \"{s}\")) \"/[^/]+$\"))"
                    );
                }
            }
            // `connect` asks for the first; the rest keep such a file private, and at its name.
            p += &format!(
                "(deny network-outbound file-read-data file-write-data file-write-mode \
                 file-write-unlink file-link (require-all {SESSION} \
                 (require-not (require-any {AGENT}{inside}))))\n"
            );
            for socket in open {
                let s = param("S", socket);
                p += &format!("(allow network-outbound (literal (param \"{s}\")))\n");
            }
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
        // T124-001: services that connect for their caller, from processes rule N does not
        // cover: WebKit's network process (a `WKWebView`), the background URL sessions, and the
        // agent that fetches a proxy script from an address the caller names.
        p += "(deny mach-lookup (xpc-service-name-prefix \"com.apple.WebKit\"))\n";
        p += "(deny mach-lookup (global-name \"com.apple.nsurlsessiond\"))\n";
        p += "(deny mach-lookup (global-name \"com.apple.cfnetwork.cfnetworkagent\"))\n";
        // Rule T (T113-001): a terminal is open only to a program that made it itself (`script`,
        // `openpty`), to which the kernel gives this extension until the terminal closes
        // (measured). The second name is that of the old BSD terminals.
        p += "(deny file-read* file-write* (require-all \
              (require-any (regex #\"^/dev/ttys[0-9]+$\") (regex #\"^/dev/tty[p-w][0-9a-f]$\")) \
              (require-not (extension \"com.apple.sandbox.pty\"))))\n";
        // Rule N (T67-002). `*`, not `localhost`, which lets `::ffff:127.0.0.1` through (measured).
        for port in hae_config::child::SERVE_PORTS {
            p += &format!("(deny network-outbound (remote tcp \"*:{port}\"))\n");
            // Inbound refuses `listen`: `connectx` gives a socket its port without a bind (measured).
            p += &format!("(deny network-bind network-inbound (local tcp \"*:{port}\"))\n");
        }
        // `ps` is setuid, which no sandboxed process may exec (M10); it can only list processes.
        p += "(allow process-exec (literal \"/bin/ps\") (with no-sandbox))\n";
        (p, params)
    }

    /// A wildcard pattern (`*`, `?`) as the profile's regular expression, letters in any case. A
    /// leading `*` leaves the start open, so a line break in a folder's name hides nothing.
    fn wildcard_regex(pattern: &str) -> String {
        let (open, rest) = match pattern.strip_prefix('*') {
            Some(rest) => ("", rest),
            None => ("^", pattern),
        };
        let (rest, end) = match rest.strip_suffix('*') {
            Some(rest) => (rest, ""),
            None => (rest, "$"),
        };
        let mut regex = open.to_owned();
        for c in rest.chars() {
            match c {
                '*' => regex.push_str(".*"),
                '?' => regex.push('.'),
                c if c.is_ascii_alphabetic() => {
                    let (low, up) = (c.to_ascii_lowercase(), c.to_ascii_uppercase());
                    regex.push_str(&format!("[{low}{up}]"));
                }
                c if c.is_ascii_punctuation() => regex.extend(['\\', c]),
                c => regex.push(c),
            }
        }
        regex + end
    }

    /// T124-001: the rows, checked in the text: the daemon's alone also stops a `WKWebView`
    /// from loading, so `t124.rs`'s probes would not notice the other one gone.
    #[test]
    fn the_services_that_connect_for_a_caller_are_closed() {
        let (profile, _) = profile(&Policy::default(), None, &[]);
        for row in [
            "(deny mach-lookup (xpc-service-name-prefix \"com.apple.WebKit\"))",
            "(deny mach-lookup (global-name \"com.apple.nsurlsessiond\"))",
            "(deny mach-lookup (global-name \"com.apple.cfnetwork.cfnetworkagent\"))",
        ] {
            assert!(profile.contains(row), "{profile}");
        }
    }

    #[test]
    fn a_bound_socket_is_a_multiplexers_or_anothers() {
        let out = b"p1\nctmux\nfcwd\ntDIR\nn/d\nf3\ntunix\nn/a/tmux\nf4\ntunix\nn->0x1\nf5\ntunix\n\
                    nrel.sock\np2\ncssh-agent\nf3\ntunix\nn/s/agent.1\nf4\ntunix\nnrel\np3\ncSCREEN\n\
                    f3\ntunix\nn/s/1.x\n";
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let private = |p: &Path| p == Path::new("/private");
        assert_eq!(
            holders(b"p1\nf3\ntunix\nn/a\nf4\ntunix\nn->0x1\n", private),
            ""
        );
        assert_eq!(
            holders(
                b"p7\nf3\ntunix\nnr\nf4\ntunix\nns\np9\nf3\ntunix\nnt\np11\nf3\ntunix\nn/private\n",
                private
            ),
            "7,9,11"
        );
        let line = |words: &[&str]| -> Vec<CString> {
            words.iter().map(|w| CString::new(*w).unwrap()).collect()
        };
        assert!(local_git(&line(&["/usr/bin/git", "-c", "a=b", "status"])));
        assert!(!local_git(&line(&["git", "-c", "a=b", "fetch", "origin"])));
        assert!(!local_git(&line(&["/bin/sh", "-c", "git status"])));
        // T134-004: the terminal is listed after the socket, and in the second list only.
        let any_name = b"p5\ncanything\nf3\ntunix\nn/x/s\np6\ncdocker\nf3\ntunix\nn/x/d\n\
                         p5\ncanything\nf3\ntunix\nn/x/s\nf4\ntCHR\nn/dev/ptmx\n";
        assert_eq!(parse_lsof(any_name), (Vec::new(), paths(&["/x/d"])));
        assert_eq!(
            parse_lsof(out),
            (
                paths(&["/a/tmux", "/d/rel.sock", "/s/1.x"]),
                paths(&["/s/agent.1"])
            )
        );
    }

    /// `<T>/<one folder>/<N>` followed by `end` (`$`: the path itself; `/`: below it).
    fn named(t: &str, n: &str, end: &str) -> String {
        format!(
            "(regex (string-append \"^\" (regex-quote (param \"{t}\")) \"/[^/]+/\" \
             (regex-quote (param \"{n}\")) \"{end}\"))"
        )
    }
}

/// T104: Linux runs the program itself, behind the supervisor of `hae-isolation`, which asks at each
/// `connect` who holds the socket: the command's own sessions need no exception there.
#[cfg(not(target_os = "macos"))]
mod linux {
    pub(super) fn run(
        policy: hae_config::child::Policy,
        _own: Option<&std::path::Path>,
        argv: &[std::ffi::CString],
        env: &[std::ffi::CString],
    ) -> Result<std::convert::Infallible, String> {
        hae_isolation::run(policy, argv, env)
    }
}
