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
        Iso::Policy(policy) => match platform::under(policy, argv) {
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

#[cfg(not(target_os = "macos"))]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

/// SB1 (docs/design/SANDBOX-CHILDREN.md §4.2): the child runs under `/usr/bin/sandbox-exec` (that
/// path only) with a Seatbelt profile built from the policy. Paths reach the profile only as
/// `-D` parameters, never as profile text. The pid is kept through both execs.
#[cfg(target_os = "macos")]
pub(crate) mod macos {
    use std::ffi::CString;

    use hae_config::child::{EnvFiles, Place, Policy};

    /// The one `sandbox-exec` the launcher runs.
    pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    pub(super) fn under(policy: Policy, argv: Vec<CString>) -> Result<Vec<CString>, String> {
        close_inherited();
        let (profile, params) = profile(&policy);
        let mut out = vec![arg(SANDBOX_EXEC)?, arg("-p")?, arg(&profile)?];
        for (key, value) in params {
            out.push(arg("-D")?);
            out.push(arg(&format!("{key}={value}"))?);
        }
        out.extend(argv);
        Ok(out)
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
        // Rule T (T113-001): a terminal is open only to a program that made it itself (`script`,
        // `openpty`), to which the kernel gives this extension until the terminal closes
        // (measured). The second name is that of the old BSD terminals.
        p += "(deny file-read* file-write* (require-all \
              (require-any (regex #\"^/dev/ttys[0-9]+$\") (regex #\"^/dev/tty[p-w][0-9a-f]$\")) \
              (require-not (extension \"com.apple.sandbox.pty\"))))\n";
        // Rule N (T67-002). `*`, not `localhost`, which lets `::ffff:127.0.0.1` through (measured).
        for port in hae_config::child::SERVE_PORTS {
            p += &format!("(deny network-outbound (remote tcp \"*:{port}\"))\n");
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

    /// `<T>/<one folder>/<N>` followed by `end` (`$`: the path itself; `/`: below it).
    fn named(t: &str, n: &str, end: &str) -> String {
        format!(
            "(regex (string-append \"^\" (regex-quote (param \"{t}\")) \"/[^/]+/\" \
             (regex-quote (param \"{n}\")) \"{end}\"))"
        )
    }
}

/// T104: Linux runs the program itself, behind the supervisor of `hae-isolation`.
#[cfg(not(target_os = "macos"))]
mod linux {
    use std::ffi::CString;

    pub(super) fn under(
        policy: hae_config::child::Policy,
        argv: Vec<CString>,
    ) -> Result<Vec<CString>, String> {
        hae_isolation::run(policy, &argv).map(|never| match never {})
    }
}
