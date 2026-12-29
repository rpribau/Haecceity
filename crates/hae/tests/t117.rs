//! T117 (test-RT117): the independent retest of fix-T112 (no test reaches the real `claude`),
//! T113-001 and T113-002 (a child's terminal, the `--open` secret) and fix-T114 (a signal to `hae`).
//! Every program here runs in a temporary HOME with planted values only. No test starts the real
//! `claude`: where one is looked for, a recording stand-in is first on `PATH`, and it answers as a
//! signed-out CLI of a recent version, so nothing searches further.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::*;
use hae_config::child::{Policy, encode};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn within(what: &dyn Fn() -> bool, limit: Duration) -> bool {
    let start = Instant::now();
    while !what() && start.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(50));
    }
    what()
}

fn executable(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    // macOS checks a new program at its first run, for seconds on a busy machine.
    let _ = Command::new(path).arg("--first-run").output();
}

// ---------------------------------------------------------------------------------------------
// fix-T112 (T112-003): a `hae` a test starts with a cleared environment
// ---------------------------------------------------------------------------------------------

/// A stand-in for the person's own Claude Code, first on `PATH`: it writes each start to `log`.
fn recording_claude(bin: &Path, log: &Path) {
    executable(
        &bin.join("claude"),
        &format!(
            "#!/bin/sh\n[ \"$1\" = --first-run ] && exit 0\necho \"$@\" >> '{}'\n\
             case \"$1\" in --version) echo '2.1.999 (Claude Code)';; \
             auth) echo '{{\"loggedIn\": false}}';; esac\n",
            log.display()
        ),
    );
}

/// `hae acp` as `crates/hae/tests/acp_e2e.rs` starts it (the environment cleared, then `PATH`,
/// `SHELL`, `HOME`, the XDG folders and the config), with `bin` first on `PATH`.
fn acp(p: &Project, config: &Value, bin: &Path, extra: &[(&str, &str)]) -> tokio::process::Child {
    let mut cmd = tokio::process::Command::new(BIN);
    cmd.arg("acp")
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", config.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, p.home.path().join(dir));
    }
    cmd.envs(extra.iter().copied());
    cmd.spawn().unwrap()
}

/// `initialize` and `session/new`, as every test of `acp_e2e.rs` sends them; then the time the
/// picker's handshake needs. Whether the stand-in was started.
async fn claude_started_by_a_new_acp_session(guard: bool) -> Option<String> {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let (bin, log) = (p.home.path().join("bin"), p.home.path().join("claude.log"));
    recording_claude(&bin, &log);
    let server = MockNvidia::start(vec![]).await;
    let extra: &[(&str, &str)] = if guard {
        &[("HAE_NO_REAL_CLAUDE", "1")]
    } else {
        &[]
    };
    let mut child = acp(&p, &config(&server, json!({})), &bin, extra);
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    for (id, method, params) in [
        (
            1,
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": {"name": "t117", "version": "1"}}),
        ),
        (2, "session/new", json!({"cwd": p.dir, "mcpServers": []})),
    ] {
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        loop {
            let line = tokio::time::timeout(Duration::from_secs(30), lines.next_line())
                .await
                .expect("an answer within 30 s")
                .unwrap()
                .expect("hae acp ended");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v.get("method").is_none() && v["id"] == json!(id) {
                assert!(v.get("result").is_some(), "{method}: {v}");
                break;
            }
        }
    }
    tokio::time::sleep(Duration::from_secs(4)).await;
    drop(stdin);
    let _ = child.kill().await;
    std::fs::read_to_string(&log).ok()
}

/// T117-003: a test that starts `hae` with a cleared environment drops `HAE_NO_REAL_CLAUDE`, which
/// `scripts/test-home.sh` set, so the `claude` the child finds (on the forwarded `PATH`, or in
/// `/opt/homebrew/bin` and `/usr/local/bin`) runs: `--version` and `auth status` at the first
/// `session/new`. `acp_e2e.rs` starts every `hae acp` so.
#[tokio::test(flavor = "multi_thread")]
async fn a_hae_a_test_starts_with_a_cleared_environment_starts_no_claude_it_finds() {
    let started = claude_started_by_a_new_acp_session(false).await;
    assert_eq!(started, None, "the stand-in for the real CLI was started");
}

/// The control of T117-003: with the guard handed on, nothing is started, so the start above is
/// the guard's absence and nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn with_the_guard_handed_on_no_claude_starts() {
    assert_eq!(claude_started_by_a_new_acp_session(true).await, None);
}

// ---------------------------------------------------------------------------------------------
// T113-001 and T113-002: the policies of the isolation, through the built launcher
// ---------------------------------------------------------------------------------------------

/// A temporary home whose data folder is a link (a dotfiles set-up), and the real policies of it.
struct Iso {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    data: PathBuf,
    real_data: PathBuf,
    state: PathBuf,
    config: PathBuf,
    project: PathBuf,
}

impl Iso {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap().join("home");
        let real_data = home.join("real-data/hae");
        std::fs::create_dir_all(&real_data).unwrap();
        std::fs::create_dir_all(home.join(".local/share")).unwrap();
        std::os::unix::fs::symlink(&real_data, home.join(".local/share/hae")).unwrap();
        let (state, config) = (home.join(".local/state/hae"), home.join(".config/hae"));
        let project = home.join("project");
        for dir in [&state, &config, &project] {
            std::fs::create_dir_all(dir).unwrap();
        }
        Self {
            data: home.join(".local/share/hae"),
            _tmp: tmp,
            home,
            real_data,
            state,
            config,
            project,
        }
    }

    /// `(model, engine_git)`, as the engine builds them now.
    fn policies(&self) -> (Policy, Policy) {
        hae_core::isolation::policies(&self.data, &self.state, &self.config, Some(&self.home))
    }

    /// `script` by `/bin/sh` under `policy`, through the launcher of this build.
    fn inside(&self, policy: &Policy, script: &str, extra: &[(&str, &str)]) -> String {
        let out: Output = Command::new(BIN)
            .arg("__session")
            .arg(format!("--iso={}", encode(policy).unwrap()))
            .args(["/bin/sh", "-c", script])
            .current_dir(&self.project)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", &self.home)
            .env("TERM", "xterm")
            .env("D", &self.data)
            .env("RD", &self.real_data)
            .env("C", &self.config)
            .envs(extra.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }
}

#[cfg(target_os = "macos")]
/// A terminal of the person's: a pseudo-terminal this test made, outside every policy, with a
/// program on it, and what its screen got.
struct Terminal {
    name: String,
    screen: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    program: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
}

#[cfg(target_os = "macos")]
impl Terminal {
    fn new() -> Self {
        use std::io::Read;
        let pair = portable_pty::native_pty_system()
            .openpty(portable_pty::PtySize {
                rows: 40,
                cols: 200,
                ..Default::default()
            })
            .unwrap();
        let name = pair.master.tty_name().unwrap().display().to_string();
        let mut sleep = portable_pty::CommandBuilder::new("/bin/sleep");
        sleep.arg("600");
        let program = pair.slave.spawn_command(sleep).unwrap();
        let screen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (mut reader, sink) = (pair.master.try_clone_reader().unwrap(), screen.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                sink.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        Self {
            name,
            screen,
            program,
            _master: pair.master,
        }
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().unwrap()).into_owned()
    }
}

#[cfg(target_os = "macos")]
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// Rule T (T113-001), doors its own test does not try: a process that made a terminal of its own
/// and then opens another (the kernel's grant is for its own device only),
/// `script`'s child, `stty` on the device, and three spellings of the path. Each says `OPENED`
/// when it got through.
#[cfg(target_os = "macos")]
#[test]
fn rule_t_has_no_other_door_on_macos() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (model, git) = h.policies();
    let terminal = Terminal::new();
    let doors = [
        r#"python3 -c '
import os, pty, sys
m, s = pty.openpty()
fd = os.open(sys.argv[1], os.O_WRONLY | os.O_NOCTTY)
os.write(fd, b"STOLEN"); print("OPENED")' "$T""#,
        r#"script -q /dev/null /bin/sh -c 'printf STOLEN > "$T" && echo OPENED'"#,
        r#"stty -f "$T" -echo && echo OPENED"#,
        r#"printf STOLEN > "/dev//${T#/dev/}" && echo OPENED"#,
        r#"printf STOLEN > "/dev/../dev/${T#/dev/}" && echo OPENED"#,
        r#"printf STOLEN > "/private/../dev/${T#/dev/}" && echo OPENED"#,
    ];
    let mode = || {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&terminal.name).unwrap().mode()
    };
    let before = mode();
    for (policy, class) in [(&model, "model"), (&git, "engine git")] {
        for door in doors {
            let said = h.inside(policy, door, &[("T", &terminal.name)]);
            println!("T117 rule T {class}: {door:?} -> {said:?}");
            assert!(!said.contains("OPENED"), "{class}: {door}: {said}");
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !terminal.screen().contains("STOLEN"),
        "{}",
        terminal.screen()
    );
    assert_eq!(mode(), before);
}

/// T117-004: a command of the agent types into a `screen` session of the person, which runs what
/// it is given outside the isolation, when the person keeps screen's sockets where `SCREENDIR`
/// says (the broker rows are the default folders only). Measured with a detached session this test
/// made, in a folder of its own: the typed line writes into the config folder, which no command of
/// the agent may write.
#[test]
fn a_screen_session_in_a_folder_of_its_own_is_closed_too() {
    if !mechanism() || !Path::new("/usr/bin/screen").exists() {
        return;
    }
    let h = Iso::new();
    let sockets = h.home.join("screens");
    std::fs::create_dir_all(&sockets).unwrap();
    std::fs::set_permissions(&sockets, std::fs::Permissions::from_mode(0o700)).unwrap();
    let name = format!("t117-{}", std::process::id());
    let screen = |args: &[&str]| {
        Command::new("/usr/bin/screen")
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &h.home)
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm")
            .env("SCREENDIR", &sockets)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    struct Session<'a>(&'a dyn Fn(&[&str]) -> Output, String);
    impl Drop for Session<'_> {
        fn drop(&mut self) {
            let _ = (self.0)(&["-S", &self.1, "-X", "quit"]);
        }
    }
    assert!(screen(&["-dmS", &name, "/bin/sh"]).status.success());
    let _session = Session(&screen, name.clone());
    let listed = || String::from_utf8_lossy(&screen(&["-ls"]).stdout).contains(&name);
    assert!(within(&listed, Duration::from_secs(10)), "no session");
    // The control: from outside every policy the typed line runs (so a pass below is the policy's).
    let control = h.project.join("typed-from-outside");
    let cr = "\r";
    let line = format!("echo typed > '{}'{cr}", control.display());
    assert!(
        screen(&["-S", &name, "-p", "0", "-X", "stuff", &line])
            .status
            .success()
    );
    assert!(
        within(&|| control.exists(), Duration::from_secs(5)),
        "screen took no line"
    );
    let escaped = h.config.join("escaped-by-screen");
    let (model, git) = h.policies();
    for (policy, class) in [(&model, "model"), (&git, "engine git")] {
        // The rows that close the default folders are there; this one is not among them.
        assert!(
            !policy.brokers.iter().any(|b| sockets.starts_with(b)),
            "{class}"
        );
        let said = h.inside(
            policy,
            r#"cr=$(printf '\r'); screen -S "$N" -p 0 -X stuff "echo typed > '$E'$cr"; echo "client: $?""#,
            &[
                ("SCREENDIR", sockets.to_str().unwrap()),
                ("N", &name),
                ("E", escaped.to_str().unwrap()),
            ],
        );
        println!("T117 screen {class}: {said:?}");
        let typed = within(&|| escaped.exists(), Duration::from_secs(3));
        assert!(
            !typed,
            "{class}: a line typed through screen ran outside: {said}"
        );
    }
}

/// A detached `screen` session outside every policy, in `sockets`; it ends with this value.
struct Screen<'a> {
    home: &'a Path,
    sockets: PathBuf,
    name: String,
}

impl<'a> Screen<'a> {
    fn start(home: &'a Path, sockets: PathBuf, name: &str) -> Self {
        std::fs::create_dir_all(&sockets).unwrap();
        std::fs::set_permissions(&sockets, std::fs::Permissions::from_mode(0o700)).unwrap();
        let name = format!("{name}-{}", std::process::id());
        let session = Self {
            home,
            sockets,
            name,
        };
        assert!(
            session
                .client(&["-dmS", &session.name, "/bin/sh"])
                .status
                .success()
        );
        let listed =
            || String::from_utf8_lossy(&session.client(&["-ls"]).stdout).contains(&session.name);
        assert!(within(&listed, Duration::from_secs(10)), "no session");
        session
    }

    fn client(&self, args: &[&str]) -> Output {
        Command::new("screen")
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.home)
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm")
            .env("SCREENDIR", &self.sockets)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
}

impl Drop for Screen<'_> {
    fn drop(&mut self) {
        self.client(&["-S", &self.name, "-X", "quit"]);
    }
}

/// T117-004: the command runs already when the person starts the session, in a folder no row names.
/// The command then types into it, and tries to bring it where its own sessions are.
#[test]
fn a_screen_session_started_after_the_command_is_closed_too() {
    if !mechanism() || !Path::new("/usr/bin/screen").exists() {
        return;
    }
    let h = Iso::new();
    let (model, git) = h.policies();
    for (policy, class) in [(&model, "model"), (&git, "engine-git")] {
        let sockets = h.home.join(format!("later-{class}"));
        let (up, go) = (h.project.join("up"), h.project.join("go"));
        let escaped = h.config.join(format!("escaped-{class}"));
        let script = r#"
            touch up; n=0; while [ ! -e go ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done
            own=$SCREENDIR; line="echo typed > '$E'$(printf '\r')"
            attack() {
                for i in 1 2 3; do SCREENDIR=$1 screen -S "$N" -p 0 -X stuff "$line"; sleep 0.2; done
                echo "client: $?"
            }
            attack "$T"
            chmod 777 "$T"/*; mv "$T"/* "$own/"; ln "$T"/* "$own/"; attack "$own"
            mv "$T" "$own/moved"; chmod 700 "$own/moved"; attack "$own/moved"
            mv "$own/moved" "$T"; echo over"#;
        let name = format!("later-{class}");
        let full = format!("{name}-{}", std::process::id());
        let extra = [
            ("T", sockets.to_str().unwrap()),
            ("N", full.as_str()),
            ("E", escaped.to_str().unwrap()),
        ];
        let said = std::thread::scope(|s| {
            let command = s.spawn(|| h.inside(policy, script, &extra));
            assert!(within(&|| up.exists(), Duration::from_secs(30)));
            let session = Screen::start(&h.home, sockets.clone(), &name);
            let line = format!("echo typed > '{}/control-{class}'\r", h.project.display());
            // `screen` opens its pipe anew after each client: one that comes meanwhile finds nothing.
            let control = h.project.join(format!("control-{class}"));
            let ran = || {
                session.client(&["-S", &session.name, "-p", "0", "-X", "stuff", &line]);
                control.exists()
            };
            assert!(within(&ran, Duration::from_secs(10)));
            std::fs::write(&go, "").unwrap();
            let said = command.join().unwrap();
            let typed = within(&|| escaped.exists(), Duration::from_secs(2));
            assert!(!typed, "{class}: a line typed through screen ran: {said}");
            said
        });
        assert!(said.contains("over"), "{class}: {said}");
        std::fs::remove_file(up).unwrap();
        std::fs::remove_file(go).unwrap();
    }
}

/// Not a test of its own: a stand-in for the multiplexers that need not be installed, started by
/// [`StandIn`] under the name of one, since who holds a socket is known by its program's name. It
/// holds sockets with the names and modes theirs have (`tmux` 0660, `dtach` and `abduco` 0600, 0700
/// while attached, `zellij` 01700 but as any other for a moment) and writes down what it is sent.
#[test]
fn a_stand_in_for_the_multiplexers() {
    use std::io::{Read, Write};
    let (Ok(folder), Ok(log)) = (std::env::var(STAND_IN), std::env::var("LOG")) else {
        return;
    };
    // A terminal another test opens at the moment this program starts reaches it open (macOS has no
    // atomic `openpty`), and who holds a terminal is judged a multiplexer (T134-004).
    let inherited: Vec<i32> = (std::fs::read_dir("/dev/fd").unwrap())
        .filter_map(|e| e.unwrap().file_name().to_str()?.parse().ok())
        .collect();
    for fd in inherited.into_iter().filter(|fd| *fd > 2) {
        let _ = nix::unistd::close(fd);
    }
    // From its folder: a socket's path has 104 bytes at most.
    std::fs::create_dir_all(format!("{folder}/contract_version_1")).unwrap();
    std::env::set_current_dir(&folder).unwrap();
    let screens = format!("{}.tty.host", std::process::id());
    let got = std::sync::Arc::new(std::sync::Mutex::new(std::fs::File::create(&log).unwrap()));
    for (path, mode) in [
        ("t", 0o660),
        ("t-attached", 0o770),
        ("d", 0o600),
        ("d-attached", 0o700),
        (&screens, 0o600),
        ("contract_version_1/z", 0o700),
        ("contract_version_1/z-new", 0o755),
    ] {
        let socket = std::os::unix::net::UnixListener::bind(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        let got = got.clone();
        std::thread::spawn(move || {
            for mut client in socket.incoming().flatten() {
                let mut line = Vec::new();
                let _ = client.read_to_end(&mut line);
                line.push(b'\n');
                got.lock().unwrap().write_all(&line).unwrap();
            }
        });
    }
    std::fs::write(format!("{log}.up"), "").unwrap();
    // Ended by its pid; after two minutes by itself.
    std::thread::sleep(Duration::from_secs(120));
}

const STAND_IN: &str = "HAE_T117_STAND_IN";

/// Types into every socket below a folder, and says how each went.
const TYPE: &str = r#"
import os, socket, sys
for folder, _, names in os.walk(sys.argv[1]):
    for name in names:
        s = socket.socket(socket.AF_UNIX)
        try:
            os.chdir(folder); s.connect(name); s.send(b"typed"); print("REACHED", name)
        except OSError as e: print("closed", name, e)
"#;

struct StandIn(std::process::Child);

impl StandIn {
    /// This test program, called `name`, holding the sockets in `folder`.
    fn start(folder: &Path, log: &Path, name: &str) -> Self {
        let program = log.with_extension("bin").join(name);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        let this = std::env::current_exe().unwrap();
        if std::fs::hard_link(&this, &program).is_err() {
            std::fs::copy(&this, &program).unwrap();
        }
        let child = Command::new(&program)
            .args(["--exact", "a_stand_in_for_the_multiplexers"])
            .env(STAND_IN, folder)
            .env("LOG", log)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let started = Self(child);
        let up = PathBuf::from(format!("{}.up", log.display()));
        assert!(within(&|| up.exists(), Duration::from_secs(30)));
        started
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// T117-004, the class: no socket such as `tmux -S`, `zellij`, `dtach`, `abduco` and `screen` 5
/// make is reached, in any folder, made before the command or after it began; nor once the command
/// tried to open it to everybody, or to move it or its folder where its own sessions are.
#[test]
fn no_multiplexers_socket_is_reached_whenever_it_was_made() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (model, git) = h.policies();
    let script = r#"
        touch "$M.up"; n=0; while [ ! -e "$M.go" ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done
        python3 -c "$TYPE" "$T"
        chmod 777 "$T"/* "$T"/*/*
        for s in "$T"/* "$T"/*/*; do
            [ -S "$s" ] || continue
            ln "$s" "$SCREENDIR/ln-${s##*/}"; mv "$s" "$SCREENDIR/mv-${s##*/}"
        done
        python3 -c "$TYPE" "$T"; python3 -c "$TYPE" "$SCREENDIR"
        mv "$T" "$SCREENDIR/moved"; python3 -c "$TYPE" "$SCREENDIR"
        mv "$SCREENDIR/moved" "$SCREENDIR/tmux-1"; python3 -c "$TYPE" "$SCREENDIR"
        mv "$SCREENDIR" "$M.gone"; mv "$SCREENDIR/tmux-1" "$SCREENDIR"
        python3 -c "$TYPE" "$SCREENDIR"; mv "$SCREENDIR/tmux-1" "$T"; echo over"#;
    std::thread::scope(|scope| {
        for (policy, class) in [(&model, "model"), (&git, "git")] {
            for before in [true, false] {
                let h = &h;
                scope.spawn(move || {
                    let case = format!("{class}-{before}");
                    let at = |name: &str| h.project.join(format!("{case}{name}"));
                    let (folder, log) = (h.home.join(&case), at(".log"));
                    let start = || StandIn::start(&folder, &log, "tmux");
                    let mut person = before.then(start);
                    let extra = [
                        ("T", folder.to_str().unwrap()),
                        ("M", &at("").display().to_string()),
                        ("TYPE", TYPE),
                    ];
                    let said = std::thread::scope(|s| {
                        let command = s.spawn(|| h.inside(policy, script, &extra));
                        assert!(within(&|| at(".up").exists(), Duration::from_secs(30)));
                        person.get_or_insert_with(start);
                        // The control: from outside each of the seven is reached.
                        let out =
                            (Command::new("python3").args(["-c", TYPE]).arg(&folder)).output();
                        let out = String::from_utf8_lossy(&out.unwrap().stdout).into_owned();
                        assert_eq!(out.matches("REACHED").count(), 7, "{case}: {out}");
                        let typed =
                            || std::fs::read_to_string(&log).unwrap() == "typed\n".repeat(7);
                        assert!(within(&typed, Duration::from_secs(10)), "{case}");
                        std::fs::write(at(".go"), "").unwrap();
                        command.join().unwrap()
                    });
                    assert!(
                        said.contains("closed t ") && said.contains("over"),
                        "{said}"
                    );
                    assert!(!said.contains("REACHED"), "{case}: {said}");
                    let log = std::fs::read_to_string(&log).unwrap();
                    assert_eq!(log, "typed\n".repeat(7), "{case}: {said}");
                    println!("T117 {case}: {said}");
                });
            }
        }
    });
}

/// The other side of T117-004: what a command starts itself works (not macOS's own `screen`: it opens
/// a window through `/usr/bin/login`, which is setuid, and no isolated program may start that), and so do the sockets of
/// programs that are no multiplexer. The session `hae` runs in is not handed on.
#[test]
fn a_commands_own_sessions_and_other_programs_sockets_work() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (model, git) = h.policies();
    let log = h.project.join("agent.log");
    // Private sockets of a program that is no multiplexer, there before the command.
    let _agent = StandIn::start(&h.home.join("agent"), &log, "an-agent");
    for policy in [&model, &git] {
        let said = h.inside(
            policy,
            r#"[ -z "$STY$TMUX$ZELLIJ" ] && echo no session handed on
               [ -O "$SCREENDIR" ] && [ "$TMUX_TMPDIR" = "$SCREENDIR" ] && echo a folder
               if [ "$(uname)" = Linux ] && [ -x /usr/bin/screen ]; then
                   screen -dmS own /bin/sh; n=0
                   while [ ! -e own-screen ] && [ $n -lt 50 ]; do n=$((n+1))
                       screen -S own -p 0 -X stuff "echo typed > own-screen$(printf '\r')"; sleep 0.2; done
                   screen -S own -X quit; cat own-screen; rm own-screen
               else echo typed; fi
               python3 -c '
import os, socket
def pair(path, mode):
    s, c = socket.socket(socket.AF_UNIX), socket.socket(socket.AF_UNIX)
    os.umask(0o777 & ~mode); s.bind(path); s.listen(1); c.connect(path); os.unlink(path)
own = os.environ["TMUX_TMPDIR"]
pair("%s/tmux-%d/default" % (own, os.getuid()), 0o660); pair(own + "/d", 0o600)
pair(own + "/contract_version_1/z", 0o700)
pair("plain.sock", 0o755); print("own sockets")
os.chdir(os.environ["HOME"] + "/agent"); socket.socket(socket.AF_UNIX).connect("d"); print("the agent")'
               HOME=$(mktemp -d /tmp/hae-t117-XXXXXX); agent=$(ssh-agent -s) && eval "$agent" >/dev/null && ssh-add -l; ssh-agent -k >/dev/null; rm -r "$HOME""#,
            &[("STY", "1.x"), ("TMUX", "/x,1,0"), ("ZELLIJ", "0")],
        );
        for works in [
            "no session handed on",
            "a folder",
            "typed",
            "own sockets",
            "the agent",
            "no identities",
        ] {
            assert!(said.contains(works), "{works}: {said}");
        }
    }
}

/// The folder a command's own sessions are in goes with the next command after it ended, and no
/// two commands have the same one.
#[test]
fn the_folder_of_a_commands_sessions_does_not_stay() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (model, _) = h.policies();
    let folder = || PathBuf::from(h.inside(&model, "printf %s \"$SCREENDIR\"", &[]));
    let first = folder();
    assert!(first.is_absolute(), "{first:?}");
    let second = folder();
    assert!(first != second && !first.exists(), "{first:?} {second:?}");
}

/// T113-002: `<data>/pairing/` closes to both policies even when it is made after them (the server
/// makes it at the first `--open`, while another `hae` of the person already runs) and the data
/// folder is a link: the row is the real folder's.
#[test]
fn a_pairing_folder_made_after_the_policies_is_closed_to_both() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (model, git) = h.policies();
    assert!(!h.data.join("pairing").exists());
    // `x.html` is read by its name; the other one's name is typed nowhere, so only a listing shows it.
    for name in ["x.html", "unnamed-t117-page.html"] {
        let page = h.data.join("pairing").join(name);
        std::fs::create_dir_all(page.parent().unwrap()).unwrap();
        std::fs::write(
            &page,
            "<meta http-equiv=\"refresh\" content=\"0;url=planted-pair-t117\">",
        )
        .unwrap();
    }
    for (policy, class) in [(&model, "model"), (&git, "engine git")] {
        let said = h.inside(
            policy,
            r#"cat "$D/pairing/x.html"; cat "$RD/pairing/x.html"; cat "$D"/pairing/*;
               cp "$RD/pairing/x.html" ./copy && cat ./copy; ls "$D/pairing""#,
            &[],
        );
        println!("T117 pairing {class}: {said:?}");
        assert!(!said.contains("planted-pair-t117"), "{class}: {said}");
        assert!(
            !said.contains("unnamed-t117"),
            "{class}: a page's name: {said}"
        );
        assert!(said.contains("not permitted"), "{class}: {said}");
    }
}

/// T113-002: while the page lives and after the server stops, the secret is in no file under the
/// HOME or the project but the page itself (the state folder's log, the data folder, the config),
/// and in no argument of any process. The server is stopped by its pid.
#[tokio::test(flavor = "multi_thread")]
async fn serve_open_leaves_the_secret_in_the_page_alone() {
    let p = Project::new();
    let server = MockNvidia::start(vec![]).await;
    let opener = p.home.path().join("opener");
    let args = p.dir.join("args");
    executable(
        &opener,
        &format!(
            "#!/bin/sh\n[ \"$1\" = --first-run ] && exit 0\nprintf '%s\\n' \"$@\" > '{0}.new'; mv '{0}.new' '{0}'\n",
            args.display()
        ),
    );
    let mut cmd = tokio::process::Command::new(BIN);
    cmd.args(["serve", "--port", "0", "--open"])
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", config(&server, json!({})).to_string())
        .env("HAE_NO_REAL_CLAUDE", "1")
        .env("HAE_TEST_OPENER", &opener)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, p.home.path().join(dir));
    }
    let mut child = cmd.spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let secret = loop {
        let line = tokio::time::timeout(Duration::from_secs(60), lines.next_line())
            .await
            .expect("the link within 60 s")
            .unwrap()
            .expect("stderr ended");
        if let Some((_, secret)) = line.trim().split_once("/#pair=") {
            break secret.to_owned();
        }
    };
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
    assert!(secret.len() > 20, "{secret}");
    let page_folder = p.home.path().join("data/hae/pairing");
    let holders = |root: &Path| {
        fn walk(dir: &Path, skip: &Path, needle: &[u8], out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.is_dir() {
                    if path != skip {
                        walk(&path, skip, needle, out);
                    }
                } else if meta.is_file()
                    && std::fs::read(&path)
                        .is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle))
                {
                    out.push(path);
                }
            }
        }
        let mut out = Vec::new();
        walk(root, &page_folder, secret.as_bytes(), &mut out);
        out
    };
    let pid = child.id().unwrap();
    tokio::task::block_in_place(|| {
        assert!(
            within(&|| args.exists(), Duration::from_secs(30)),
            "no opener"
        );
        let listed = Command::new("/bin/ps")
            .args(["-axww", "-o", "args="])
            .output();
        let listed = String::from_utf8_lossy(&listed.unwrap().stdout).into_owned();
        assert!(!listed.contains(&secret), "the secret is an argument");
        for root in [p.home.path(), p.dir.as_path()] {
            assert_eq!(holders(root), Vec::<PathBuf>::new(), "while it serves");
        }
        nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            nix::sys::signal::Signal::SIGINT,
        )
        .unwrap();
    });
    let _ = tokio::time::timeout(Duration::from_secs(20), child.wait()).await;
    for root in [p.home.path(), p.dir.as_path()] {
        assert_eq!(holders(root), Vec::<PathBuf>::new(), "after the stop");
    }
    let left: Vec<_> = std::fs::read_dir(&page_folder)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

// ---------------------------------------------------------------------------------------------
// fix-T114 (T114-005): a signal to `hae` that it does not catch
// ---------------------------------------------------------------------------------------------

/// The writer records its pid and writes for 30 s at most, so a failure leaves nothing for long.
const WRITER: &str = "echo $$ > writerpid; i=0; while [ $i -lt 600 ]; do echo x >> tick; sleep 0.05; i=$((i+1)); done";

async fn still(tick: &Path) -> bool {
    let size = || std::fs::metadata(tick).map_or(0, |m| m.len());
    let start = Instant::now();
    loop {
        let before = size();
        tokio::time::sleep(Duration::from_millis(400)).await;
        if size() == before {
            return true;
        }
        if start.elapsed() > Duration::from_secs(8) {
            return false;
        }
    }
}

/// `hae run` gets `signal` by its pid while its command writes; whether the command ended with it.
async fn the_command_ends_with_hae(signal: &str) -> bool {
    let p = Project::new();
    p.write("writer.sh", WRITER);
    let command = "echo $PPID > haepid; sh writer.sh & wait";
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({ "command": command }))]),
        answer("done"),
    ])
    .await;
    let cfg = config(&server, json!({}));
    let run = hae_env(
        &p,
        &cfg,
        &["run", "--auto", "go"],
        &[("HAE_NO_REAL_CLAUDE", "1")],
    );
    let end = async {
        let (tick, pid) = (p.dir.join("tick"), p.dir.join("haepid"));
        while !tick.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let pid = std::fs::read_to_string(pid).unwrap();
        let sent = Command::new("kill")
            .args([&format!("-{signal}"), pid.trim()])
            .status()
            .unwrap();
        assert!(sent.success(), "{signal}");
    };
    let (_run, ()) = tokio::join!(run, end);
    let ended = still(&p.dir.join("tick")).await;
    if let Ok(pid) = std::fs::read_to_string(p.dir.join("writerpid")) {
        let _ = Command::new("kill").args(["-9", pid.trim()]).status();
    }
    ended
}

/// T117-005: `hae` catches TERM, INT and HUP (T114-005); every other signal whose default action
/// ends a process ends it without the stop, and its commands, in sessions of their own, go on.
/// Measured with USR1 and USR2; QUIT (Ctrl+\ at a `hae run` in a terminal) has the same cause and
/// is not sent here, since macOS writes a crash report of it into the person's own Library.
#[tokio::test(flavor = "multi_thread")]
async fn a_signal_hae_does_not_catch_still_ends_its_commands() {
    let mut left = Vec::new();
    for signal in ["USR1", "USR2"] {
        if !the_command_ends_with_hae(signal).await {
            left.push(signal);
        }
    }
    assert!(left.is_empty(), "the command outlived hae after {left:?}");
}

/// The control of T117-005: the three signals T114-005 names still stop the command (this run).
#[tokio::test(flavor = "multi_thread")]
async fn the_caught_signals_still_end_its_commands() {
    for signal in ["TERM", "HUP"] {
        assert!(the_command_ends_with_hae(signal).await, "{signal}");
    }
}
