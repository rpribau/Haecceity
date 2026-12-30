//! UPDATE.md §3, §5, §8 (UP1) through the real binary. The guard is first: no `hae` of a test ever reaches the
//! repository. Every other request goes to the fake GitHub on loopback, and an update only ever replaces a copy of
//! `hae` in a temporary folder.
#![cfg(all(unix, debug_assertions))]

mod common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;

const SIZE: (u16, u16) = (40, 200);

/// A home with a config that has a provider nobody answers for, so that every front end starts.
struct Home {
    p: Project,
    env: Vec<(String, String)>,
}

impl Home {
    fn new() -> Self {
        let p = Project::new();
        let at = |dir: &str| p.home.path().join(dir).display().to_string();
        let env = [
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("HOME", p.home.path().display().to_string()),
            ("SHELL", "/bin/sh".to_owned()),
            ("TERM", "xterm-256color".to_owned()),
            ("XDG_CONFIG_HOME", at("config")),
            ("XDG_DATA_HOME", at("data")),
            ("XDG_STATE_HOME", at("state")),
            ("HAE_NO_REAL_CLAUDE", "1".to_owned()),
        ];
        user_config(
            &p,
            &serde_json::json!({"provider": {"base_url": "http://127.0.0.1:9", "api_key": "test-key", "max_retries": 0}}),
        );
        let env = env.map(|(k, v)| (k.to_owned(), v)).to_vec();
        Self { p, env }
    }

    fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.env.push((name.to_owned(), value.into()));
        self
    }

    fn state(&self) -> PathBuf {
        self.p.home.path().join("state/hae")
    }

    fn stamp(&self, value: &serde_json::Value) {
        std::fs::create_dir_all(self.state()).unwrap();
        std::fs::write(self.state().join("update.json"), value.to_string()).unwrap();
    }

    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(program);
        cmd.args(args).current_dir(&self.p.dir).env_clear();
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd
    }

    /// Runs `hae` to its end: its exit code, standard output and standard error.
    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        self.run_as(Path::new(BIN), args)
    }

    fn run_as(&self, program: &Path, args: &[&str]) -> (Option<i32>, String, String) {
        let out = output_of(&mut self.command(program, args)).unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    }

    /// Starts `hae serve <args>` and reads what it says until `until`, then stops it.
    fn serve(&self, args: &[&str], until: &str) -> String {
        let mut cmd = self.command(Path::new(BIN), &[&["serve"], args].concat());
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = spawned(|| cmd.spawn()).unwrap();
        let said = Arc::new(Mutex::new(Vec::new()));
        read_into(child.stderr.take().unwrap(), &said);
        let text = || String::from_utf8_lossy(&said.lock().unwrap()).into_owned();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !text().contains(until) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        // What it says after that line, and what it would ask.
        std::thread::sleep(Duration::from_millis(800));
        child.kill().unwrap();
        child.wait().unwrap();
        let said = text();
        assert!(said.contains(until), "{said}");
        said
    }

    /// Starts the terminal UI, waits for its first frame and `until`, and leaves it: the last screen.
    fn tui(&self, until: impl Fn(&str) -> bool) -> String {
        use portable_pty::{CommandBuilder, PtySize, native_pty_system};
        let size = PtySize {
            rows: SIZE.0,
            cols: SIZE.1,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system().openpty(size).unwrap();
        let mut cmd = CommandBuilder::new(BIN);
        cmd.cwd(&self.p.dir);
        cmd.env_clear();
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        let mut child = spawned(|| pair.slave.spawn_command(cmd)).unwrap();
        drop(pair.slave);
        let raw = Arc::new(Mutex::new(Vec::new()));
        read_into(pair.master.try_clone_reader().unwrap(), &raw);
        let mut writer = pair.master.take_writer().unwrap();
        tui_ready(&mut writer, &raw, SIZE);
        let deadline = Instant::now() + Duration::from_secs(20);
        let screen = || screen_text(&raw.lock().unwrap(), SIZE);
        while !until(&screen()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let last = screen();
        assert!(until(&last), "never on screen:\n{last}");
        let _ = writer.write_all(b"\x04");
        std::thread::sleep(Duration::from_millis(300));
        let _ = child.kill();
        let _ = child.wait();
        last
    }
}

fn read_into(mut from: impl Read + Send + 'static, to: &Arc<Mutex<Vec<u8>>>) {
    let to = to.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            to.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A stamp of two days ago of a person who was told, and what it knows.
fn two_days_old(latest: Option<&str>) -> serde_json::Value {
    let then = now() - 2 * 86_400;
    serde_json::json!({"v": 1, "checked_at": then, "tried_at": then, "answered_at": then, "latest": latest, "told": true})
}

/// `[U23]`, S8: every way to start `hae`, with a stamp that is due, an environment that a test cleared and a proxy that is
/// the test's own: nothing connects to it.
#[test]
fn a_test_cannot_reach_the_repository() {
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let at = format!("http://{}", proxy.local_addr().unwrap());
    for base in [
        None,
        Some("https://github.com"),
        Some("http://127.0.0.1:80@github.com"),
    ] {
        let mut home = Home::new();
        for name in ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"] {
            home = home.with(name, at.clone());
        }
        // The engine's own provider is on loopback, which no proxy sees.
        home = home.with("NO_PROXY", "127.0.0.1");
        // A build of the release workflow has it at build time; at run time it says nothing.
        home = home.with("HAE_RELEASE", "1");
        if let Some(base) = base {
            home = home.with("HAE_UPDATE_TEST_BASE", base);
        }
        let stamp = two_days_old(Some("999.0.0"));
        home.stamp(&stamp);
        let mut said = vec![home.tui(|s| s.contains("/ commands"))];
        said.push(home.serve(&["--port", "0"], "Ctrl+C stops the server"));
        for args in [
            &["update"][..],
            &["update", "--check"],
            &["--version"],
            &["-V"],
            &["doctor"],
            &["run", "hi"],
            &["acp"],
            &["serve", "--stdio"],
        ] {
            let (_, out, err) = home.run(args);
            said.push(format!("{args:?}\n{out}{err}"));
        }
        for text in &said {
            assert!(!text.contains("999.0.0"), "{text}");
        }
        let asked = proxy.accept();
        assert!(asked.is_err(), "a hae of a test asked: {asked:?}");
        assert_eq!(
            std::fs::read_to_string(home.state().join("update.json")).unwrap(),
            stamp.to_string(),
            "a build that is no release leaves the stamp alone"
        );
    }
}

/// U9: a program that is no release says how it is updated.
#[test]
fn a_build_from_source_is_not_replaced() {
    let home = Home::new();
    for args in [&["update"][..], &["update", "--check"]] {
        let (code, out, err) = home.run(args);
        assert_eq!((code, out.as_str()), (Some(1), ""), "{err}");
        assert_eq!(
            err,
            "This hae was built from source, so it does not update itself. Build the new version the way you built \
             this one.\n"
        );
    }
    assert!(!home.state().join("update.json").exists());
}

/// S1; the table test of `t54b.rs` has the row too.
#[test]
fn hae_update_refuses_under_a_session() {
    let home = Home::new().with("HAE_UNDER_SESSION", "1");
    for args in [
        &["update"][..],
        &["update", "--check"],
        &["--model", "x", "update"],
    ] {
        let (code, out, err) = home.run(args);
        assert_eq!((code, out.as_str()), (Some(1), ""), "{err}");
        assert!(
            err.contains("a Haecceity session started this command"),
            "{err}"
        );
    }
}

const RUNNING: &str = env!("CARGO_PKG_VERSION");

/// The three numbers of the running version with `by` more at the last one.
fn version(by: u64) -> String {
    let numbers = RUNNING.split(['-', '+']).next().unwrap();
    let (first, patch) = numbers.rsplit_once('.').unwrap();
    format!("{first}.{}", patch.parse::<u64>().unwrap() + by)
}

/// The fake GitHub on a runtime of its own.
struct GitHub {
    forge: hae_fixture_forge::FakeForge,
    _runtime: tokio::runtime::Runtime,
}

impl GitHub {
    fn with(version: &str, installer: &str) -> Self {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let forge = runtime.block_on(hae_fixture_forge::FakeForge::start());
        let to = format!("https://github.com/rpribau/Haecceity/releases/tag/v{version}");
        forge.with(|s| {
            s.latest = (302, to);
            s.installer = Some(installer.to_owned());
        });
        Self {
            forge,
            _runtime: runtime,
        }
    }

    fn asked(&self) -> Vec<String> {
        let seen = self.forge.seen().into_iter();
        seen.map(|s| format!("{} {}", s.method, s.uri)).collect()
    }

    /// A home that asks here, and nowhere else even by mistake: whatever else goes out meets a closed port.
    fn home(&self) -> Home {
        Home::new()
            .with("HAE_UPDATE_TEST_BASE", self.forge.url())
            .with("https_proxy", "http://127.0.0.1:9")
            .with("all_proxy", "http://127.0.0.1:9")
    }
}

impl Home {
    /// A copy of `hae` in a folder of its own, which an update may replace.
    fn installed(&self) -> PathBuf {
        let folder = (self.p.home.path().canonicalize().unwrap()).join("bin with space");
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("hae");
        // Not while another test forks: Linux starts no file that a child still holds open for writing.
        spawned(|| hae_testkit::copy_program(BIN, &program)).unwrap();
        // The system's check of a new program, before a test's clock runs.
        assert!(
            output_of(&mut self.command(&program, &["-V"]))
                .unwrap()
                .status
                .success()
        );
        program
    }
}

/// What an installer does, in one line of shell: a program that answers `version` in the folder it is given.
fn puts(version: &str) -> String {
    format!(
        "printf '#!/bin/sh\\necho \"hae {version}\"\\n' >\"$HAE_INSTALL_DIR/new\" && chmod 755 \"$HAE_INSTALL_DIR/new\" && \
         mv -f \"$HAE_INSTALL_DIR/new\" \"$HAE_INSTALL_DIR/hae\"\n"
    )
}

/// U4: said once, by the first front end, and a day before the first question.
#[test]
fn the_first_start_says_the_sentence_and_does_not_ask() {
    let github = GitHub::with(&version(1), "");
    let home = github.home();
    let first = "Once a day Haecceity asks GitHub whether a new version is out.";
    let screen = home.tui(|s| s.contains("/ commands") && s.contains(first));
    assert!(screen.contains("HAE_NO_UPDATE_CHECK=1"), "{screen}");
    let said = home.serve(&["--port", "0"], "Ctrl+C stops the server");
    assert!(!said.contains("Once a day"), "{said}");
    assert_eq!(github.asked(), Vec::<String>::new());

    let other = github.home();
    let said = other.serve(&["--port", "0"], "HAE_NO_UPDATE_CHECK=1");
    assert!(said.contains(first), "{said}");
    assert_eq!(github.asked(), Vec::<String>::new());
}

/// U5, §8: the question runs behind the first frame, and the next start says what it found.
#[test]
fn a_newer_version_is_said_at_the_next_start() {
    let github = GitHub::with(&version(1), "");
    let home = github.home();
    home.stamp(&two_days_old(None));
    let line = format!(
        "Haecceity {} is out (you have {RUNNING}). To update: hae update",
        version(1)
    );
    let screen = home.tui(|s| s.contains("/ commands") && !github.asked().is_empty());
    assert!(!screen.contains("is out"), "{screen}");
    home.tui(|s| s.contains(&line));
    let said = home.serve(&["--port", "0"], &line);
    assert!(said.contains("Ctrl+C stops the server"), "{said}");
    let (_, out, _) = home.run(&["doctor"]);
    let row = format!("ok    update      {} is out: run hae update\n", version(1));
    assert!(out.contains(&row), "{out}");
    assert_eq!(github.asked(), ["HEAD /rpribau/Haecceity/releases/latest"]);
}

/// U13, through the program (the rule itself is in `hae-host`'s `update.rs`).
#[test]
fn the_check_is_off_by_setting_by_variable_and_in_ci() {
    let github = GitHub::with(&version(1), "");
    for (name, value, row) in [
        ("HAE_NO_UPDATE_CHECK", "1", "off (HAE_NO_UPDATE_CHECK)"),
        ("CI", "true", "off (CI)"),
        (
            "HAE_CONFIG_CONTENT",
            r#"{"update": {"check": false}}"#,
            "off (update.check)",
        ),
    ] {
        let home = github.home().with(name, value);
        home.stamp(&two_days_old(Some(&version(1))));
        let screen = home.tui(|s| s.contains("/ commands"));
        let said = home.serve(&["--port", "0"], "Ctrl+C stops the server");
        let (_, version_says, _) = home.run(&["--version"]);
        for text in [&screen, &said, &version_says] {
            assert!(
                !text.contains("is out") && !text.contains("Once a day"),
                "{name}: {text}"
            );
        }
        let (_, out, _) = home.run(&["doctor"]);
        assert!(out.contains(&format!("ok    update      {row}\n")), "{out}");
    }
    assert_eq!(github.asked(), Vec::<String>::new());
}

/// U2: they are not a person's front end, and a program may read what they say.
#[test]
fn hae_run_acp_and_stdio_never_ask_or_print() {
    let github = GitHub::with(&version(1), "");
    let known = github.home();
    let stamp = two_days_old(Some(&version(1)));
    known.stamp(&stamp);
    let new = github.home();
    for home in [&known, &new] {
        for args in [&["run", "hi"][..], &["acp"], &["serve", "--stdio"]] {
            let (_, out, err) = home.run(args);
            let said = format!("{out}{err}");
            assert!(
                !said.contains("is out") && !said.contains("Once a day"),
                "{args:?}: {said}"
            );
        }
    }
    assert_eq!(github.asked(), Vec::<String>::new());
    let left = std::fs::read_to_string(known.state().join("update.json")).unwrap();
    assert_eq!(left, stamp.to_string());
    assert!(!new.state().join("update.json").exists());
}

/// U3: this program was built without the mark, so without a test's address it is no release: it asks nothing, says
/// nothing and writes nothing, however due the question is.
#[test]
fn a_build_without_the_mark_never_asks() {
    let github = GitHub::with(&version(1), "");
    let home = Home::new().with("HAE_RELEASE", "1");
    let stamp = two_days_old(Some(&version(1)));
    home.stamp(&stamp);
    let screen = home.tui(|s| s.contains("/ commands"));
    assert!(!screen.contains("is out"), "{screen}");
    let (_, out, _) = home.run(&["doctor"]);
    let row = "ok    update      this build does not check (built from source)\n";
    assert!(out.contains(row), "{out}");
    assert_eq!(github.asked(), Vec::<String>::new());
    let left = std::fs::read_to_string(home.state().join("update.json")).unwrap();
    assert_eq!(left, stamp.to_string());
}

/// §8: `release.yml` and `install.sh` read the first line.
#[test]
fn the_first_line_of_version_never_changes() {
    let github = GitHub::with(&version(1), "");
    let home = github.home();
    let first = format!("hae {RUNNING}\n");
    let (_, plain, _) = home.run(&["--version"]);
    assert!(
        plain.starts_with(&first) && !plain.contains("update: "),
        "{plain}"
    );
    home.stamp(&two_days_old(Some(&version(1))));
    let (code, out, _) = home.run(&["--version"]);
    let last = format!("\nupdate: {} is out. Run `hae update`.\n", version(1));
    assert_eq!(
        (code, out),
        (Some(0), format!("{}{last}", plain.trim_end()))
    );
    assert_eq!(home.run(&["-V"]).1, first);
    // Behind a session's mark a person's news is nobody's.
    let nested = github.home().with("HAE_UNDER_SESSION", "1");
    nested.stamp(&two_days_old(Some(&version(1))));
    assert_eq!(nested.run(&["--version"]).1, plain);
    assert_eq!(github.asked(), Vec::<String>::new());
}

#[test]
fn a_downgrade_is_refused() {
    let github = GitHub::with("0.0.1", "touch \"$HOME/ran\"\n");
    let home = github.home();
    let program = home.installed();
    for args in [&["update"][..], &["update", "--check"]] {
        let said = home.run_as(&program, args);
        let newest = format!("hae {RUNNING} is the newest version.\n");
        assert_eq!(said, (Some(0), newest, String::new()));
    }
    assert_eq!(
        github.asked(),
        ["HEAD /rpribau/Haecceity/releases/latest"; 2]
    );
    assert!(!home.p.home.path().join("ran").exists());
    // U10: no version of the person's either.
    assert_eq!(home.run_as(&program, &["update", "0.0.1"]).0, Some(2));
}

/// S4 `[U22]`, `[U25]`: what the installer gets, where it runs, and that it is a file nowhere. The fixed `PATH` of a release
/// is in `hae-host`'s own test of the same name; here it is the test's.
#[test]
fn the_installer_gets_only_the_listed_environment() {
    let next = version(1);
    let script = format!(
        "# a-mark-of-this-script\nenv | sort >\"$HOME/env.txt\"\necho \"$0 in $(pwd)\"\n{}",
        puts(&next)
    );
    let github = GitHub::with(&next, &script);
    let mut home = github.home();
    for name in [
        "HAE_DOWNLOAD_BASE",
        "HAE_VERSION",
        "HAE_INSTALL_DIR",
        "HAE_NO_APP",
        "CURL_CA_BUNDLE",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "CURL_HOME",
        "ENV",
        "BASH_ENV",
        "NVIDIA_API_KEY",
        "http_proxy",
    ] {
        home = home.with(name, "/planted");
    }
    let program = home.installed();
    std::fs::write(program.with_file_name("hae-app"), "").unwrap();
    let (code, out, err) = home.run_as(&program, &["update"]);
    assert_eq!(code, Some(0), "{out}{err}");
    let done = format!(
        "Updating hae {RUNNING} to {next}.\n/bin/sh in /\nUpdated to {next}. Quit hae in your other terminals, and hae \
         serve, and start them again. If the desktop app is open, quit it and open it again.\n"
    );
    assert_eq!((out, err), (done, String::new()));
    let env = std::fs::read_to_string(home.p.home.path().join("env.txt")).unwrap();
    // The shell's own.
    let own = |l: &&str| {
        !["PWD=", "OLDPWD=", "SHLVL=", "_="]
            .iter()
            .any(|n| l.starts_with(n))
    };
    let env: Vec<_> = env.lines().filter(own).collect();
    let folder = program.parent().unwrap().display();
    let at = home.p.home.path().display();
    let mut want = vec![
        format!("HAE_INSTALL_DIR={folder}"),
        format!("HAE_VERSION={next}"),
        format!("HOME={at}"),
        "LC_ALL=C".to_owned(),
        "PATH=/usr/bin:/bin".to_owned(),
        format!("XDG_DATA_HOME={at}/data"),
        "all_proxy=http://127.0.0.1:9".to_owned(),
        "https_proxy=http://127.0.0.1:9".to_owned(),
    ];
    want.sort();
    let mut env: Vec<_> = env.into_iter().map(str::to_owned).collect();
    env.sort();
    assert_eq!(env, want);
    assert_eq!(
        github.asked(),
        [
            "HEAD /rpribau/Haecceity/releases/latest".to_owned(),
            format!("GET /rpribau/Haecceity/refs/tags/v{next}/install.sh")
        ]
    );
}

#[test]
fn the_installer_is_not_saved_to_a_file() {
    let next = version(1);
    // Looks for itself while it runs, below everything it was given.
    let script = format!(
        "echo a-mark-of-\"\"this-script\ngrep -rlF 'a-mark-of-\"\"this-script' \"$HOME\" 2>/dev/null\n{}",
        puts(&next)
    );
    let github = GitHub::with(&next, &script);
    let home = github.home();
    let program = home.installed();
    let (code, out, err) = home.run_as(&program, &["update"]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(out.contains("a-mark-of-this-script\nUpdated to "), "{out}");
}

/// `[U27]`: the file at the program's own path is another one by the time it looks.
#[test]
fn a_program_replaced_under_it_says_start_again() {
    let next = version(1);
    let github = GitHub::with(&next, "touch \"$HOME/ran\"\n");
    let home = github.home();
    let program = home.installed();
    let new = program.with_file_name("new");
    hae_testkit::write_program(&new, format!("#!/bin/sh\necho 'hae {next}'\n")).unwrap();
    let mut cmd = home.command(&program, &["update"]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = spawned(|| cmd.spawn()).unwrap();
    // It is started; it needs milliseconds before it looks at its own path.
    std::fs::rename(&new, &program).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        err,
        "hae was already updated. Quit this one and start it again.\n"
    );
    assert_eq!(github.asked(), Vec::<String>::new());
    assert!(!home.p.home.path().join("ran").exists());
}

#[test]
fn an_installer_that_fails_changes_nothing_and_says_so() {
    let next = version(1);
    // Its own error, after more words than are shown, one of them hostile; and one that says all is well.
    let noisy = "i=0\nwhile [ $i -lt 30 ]; do i=$((i + 1)); echo \"line $i\"; done\n\
                 printf 'the \\033[2J end %0300d\\n' 1 >&2\nexit 1\n";
    let github = GitHub::with(&next, noisy);
    let home = github.home();
    let program = home.installed();
    let before = std::fs::read(&program).unwrap();
    // The rewrites below copy this back: a program is written by a child process, never in this one.
    let original = home.p.home.path().join("hae.before");
    hae_testkit::copy_program(&program, &original).unwrap();
    let (code, out, err) = home.run_as(&program, &["update"]);
    assert_eq!(code, Some(1), "{out}{err}");
    let shown: Vec<_> = out.lines().collect();
    assert_eq!(
        (shown.len(), shown[1], shown[20]),
        (21, "line 1", "line 20")
    );
    let told: Vec<_> = err.lines().collect();
    assert_eq!(told[0], format!("Not updated: hae is still {RUNNING}."));
    assert_eq!((told.len(), told[1]), (21, "line 12"));
    assert!(
        told[20].starts_with("the \\u{1b}[2J end 0") && told[20].len() == 200,
        "{err}"
    );
    for script in ["exit 0\n", "", &puts(&version(2))] {
        spawned(|| hae_testkit::copy_program(&original, &program)).unwrap();
        github.forge.with(|s| s.installer = Some(script.to_owned()));
        let (code, out, err) = home.run_as(&program, &["update"]);
        assert_eq!(code, Some(1), "{script:?}: {out}{err}");
        assert!(err.starts_with("Not updated: hae is still "), "{err}");
    }
    spawned(|| hae_testkit::copy_program(&original, &program)).unwrap();
    // No installer, and one that is too long.
    for script in [None, Some("#".repeat(256 * 1024 + 1))] {
        github.forge.with(|s| s.installer = script);
        let (code, _, err) = home.run_as(&program, &["update"]);
        assert_eq!(code, Some(1));
        assert_eq!(
            err,
            format!(
                "Not updated: hae is still {RUNNING}. The installer of {next} could not be fetched; try again later.\n"
            )
        );
    }
    assert!(std::fs::read(&program).unwrap() == before);
    assert!(!home.state().join("update.lock").exists());
}

/// The installer of this tree, through the pipe, with a stand-in `curl` that reads files: no app beside `hae` stays no
/// app, the real file of the person's link is renewed and the link stays.
#[test]
fn no_app_beside_hae_stays_no_app() {
    let next = version(1);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let installer = std::fs::read_to_string(root.join("install.sh")).unwrap();
    // T140-001: the installer takes tools from its own list of folders alone, so the stand-in `curl` goes first in it.
    let stand_in = tempfile::tempdir().unwrap();
    let fake = stand_in.path().canonicalize().unwrap();
    assert!(
        installer.contains("\nSYSTEM_PATH="),
        "the real curl would ask github.com"
    );
    let installer = installer.replacen(
        "\nSYSTEM_PATH=",
        &format!("\nSYSTEM_PATH={}:", fake.display()),
        1,
    );
    let github = GitHub::with(&next, &installer);
    let home = github.home();
    let at = home.p.home.path().canonicalize().unwrap();
    let shell = |script: &str, args: &[&Path]| {
        let mut cmd = home.command(Path::new("/bin/sh"), &["-euc", script, "sh"]);
        let out = output_of(cmd.args(args)).unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    // Every address the installer may ask for is a file here; any other fails.
    shell(
        r#"cd "$1"
        for t in aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
            n="hae-$2-$t"
            mkdir "$n"
            printf '#!/bin/sh\necho "hae %s"\n' "$2" >"$n/hae"
            printf '#!/bin/sh\necho "hae-app %s"\n' "$2" >"$n/hae-app"
            chmod 755 "$n/hae" "$n/hae-app"
            echo licence >"$n/LICENSE"
            tar -czf "$n.tar.gz" "$n"
        done
        (sha256sum hae-*.tar.gz 2>/dev/null || shasum -a 256 hae-*.tar.gz) >SHA256SUMS
        cat >curl <<'END'
#!/bin/sh
while [ $# -gt 1 ]; do
    if [ "$1" = -o ]; then out=$2; fi
    shift
done
case "$1" in
    https://github.com/rpribau/Haecceity/releases/download/*) cp "${0%/*}/${1##*/}" "$out" ;;
    *) echo "asked for $1" >&2; exit 22 ;;
esac
END
        chmod 755 curl"#,
        &[&fake, Path::new(&next)],
    );
    let program = home.installed();
    let bin = at.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let link = bin.join("hae");
    std::os::unix::fs::symlink(&program, &link).unwrap();
    let (code, out, err) = home.run_as(&link, &["update"]);
    assert_eq!(code, Some(0), "{out}{err}");
    let folder = program.parent().unwrap();
    assert!(out.contains("checksum ok\n"), "{out}");
    let installed = format!("hae-install: installed {}\n", program.display());
    assert!(out.contains(&installed), "{out}");
    assert!(out.contains(&format!("Updated to {next}. ")), "{out}");
    assert!(link.is_symlink() && !program.is_symlink());
    assert_eq!(
        home.run_as(&program, &["--version"]).1,
        format!("hae {next}\n")
    );
    assert!(!folder.join("hae-app").exists() && !at.join("Applications").exists());
    assert!(!at.join("data/applications").exists());
    // Its private folders went with it.
    let names = |dir: &Path| {
        let mut names: Vec<_> = (std::fs::read_dir(dir).unwrap())
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(folder), ["hae"]);
    assert!(
        !names(&at.join("data/hae"))
            .iter()
            .any(|n| n.starts_with(".install"))
    );
}

/// Ctrl+C while the installer runs: it is stopped with `hae`, its trap cleans up, and the lock goes.
#[test]
fn an_update_that_is_stopped_leaves_no_installer_behind() {
    let github = GitHub::with(
        &version(1),
        "trap 'rm -f \"$HOME/working\"; exit 130' INT TERM\ntouch \"$HOME/working\"\necho working\nsleep 600\n\
         touch \"$HOME/went-on\"\n",
    );
    let home = github.home();
    let program = home.installed();
    let mut cmd = home.command(&program, &["update"]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = spawned(|| cmd.spawn()).unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    read_into(child.stdout.take().unwrap(), &said);
    let deadline = Instant::now() + Duration::from_secs(60);
    // Its words come as it says them.
    while !String::from_utf8_lossy(&said.lock().unwrap()).contains("working") {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(home.state().join("update.lock").exists());
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(child.id() as i32),
        nix::sys::signal::Signal::SIGINT,
    )
    .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(130));
    let at = home.p.home.path();
    assert!(!at.join("working").exists() && !at.join("went-on").exists());
    assert!(!home.state().join("update.lock").exists());
}

// ── UP2: the wire (UPDATE.md §7.1) ──

/// A connection to an engine of `hae serve`: lines out, lines in.
struct Wire {
    child: std::process::Child,
    to: Box<dyn Write>,
    from: std::sync::mpsc::Receiver<serde_json::Value>,
}

impl Drop for Wire {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const PERSON: &str = r#"{"interactive": true, "trust_screen": true}"#;

impl Wire {
    fn new(
        child: std::process::Child,
        to: Box<dyn Write>,
        from: impl Read + Send + 'static,
    ) -> Self {
        let (say, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(from).lines().map_while(Result::ok) {
                let _ = say.send(serde_json::from_str(&line).unwrap());
            }
        });
        Self {
            child,
            to,
            from: lines,
        }
    }

    /// The desktop app's engine, as its window starts it.
    fn app(home: &Home, program: &Path) -> Self {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut cmd = home.command(program, &["serve", "--app"]);
        cmd.stdin(std::os::fd::OwnedFd::from(theirs.try_clone().unwrap()))
            .stdout(std::os::fd::OwnedFd::from(theirs))
            .stderr(Stdio::null());
        let child = spawned(|| cmd.spawn()).unwrap();
        Self::new(child, Box::new(ours.try_clone().unwrap()), ours)
    }

    fn stdio(home: &Home) -> Self {
        let mut cmd = home.command(Path::new(BIN), &["serve", "--stdio"]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = spawned(|| cmd.spawn()).unwrap();
        let (to, from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        Self::new(child, Box::new(to), from)
    }

    fn next(&self) -> serde_json::Value {
        self.from.recv_timeout(Duration::from_secs(60)).unwrap()
    }

    fn call(&mut self, method: &str, params: &str) -> serde_json::Value {
        let line =
            format!(r#"{{"jsonrpc":"2.0","id":"{method}","method":"{method}","params":{params}}}"#);
        self.to.write_all(format!("{line}\n").as_bytes()).unwrap();
        loop {
            let answer = self.next();
            if answer["id"] == method {
                return answer;
            }
        }
    }

    /// `InitializeResult`.
    fn initialize(&mut self, capabilities: &str) -> serde_json::Value {
        let params = format!(
            r#"{{"wire":1,"client":{{"name":"t","version":"1"}},"capabilities":{capabilities}}}"#
        );
        self.call("initialize", &params)["result"].take()
    }
}

/// A browser paired with `hae serve`: what `initialize` said, and the answer to `update/start`.
fn in_a_browser(home: &Home) -> (serde_json::Value, serde_json::Value) {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let mut cmd = home.command(Path::new(BIN), &["serve", "--port", "0"]);
    cmd.stdin(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawned(|| cmd.spawn()).unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    read_into(child.stderr.take().unwrap(), &said);
    let deadline = Instant::now() + Duration::from_secs(60);
    let (host, secret) = loop {
        let text = String::from_utf8_lossy(&said.lock().unwrap()).into_owned();
        let link = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("http://")?.split_once("/#pair="));
        if let Some((host, secret)) = link.filter(|_| text.contains("Ctrl+C stops")) {
            break (host.to_owned(), secret.to_owned());
        }
        assert!(Instant::now() < deadline, "{text}");
        std::thread::sleep(Duration::from_millis(50));
    };
    let body = serde_json::json!({ "secret": secret }).to_string();
    let mut http = std::net::TcpStream::connect(&host).unwrap();
    write!(
        http,
        "POST /pair HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\nSec-Fetch-Site: same-origin\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reply = String::new();
    http.read_to_string(&mut reply).unwrap();
    let paired: serde_json::Value =
        serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap().trim()).unwrap();
    let mut request = format!("ws://{host}/ws").into_client_request().unwrap();
    (request.headers_mut()).insert("origin", format!("http://{host}").parse().unwrap());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let answers = runtime.block_on(async {
        let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let capabilities: serde_json::Value = serde_json::from_str(PERSON).unwrap();
        let calls = [
            ("initialize", serde_json::json!({"wire": 1, "token": paired["token"], "client": {"name": "t", "version": "1"}, "capabilities": capabilities})),
            ("update/start", serde_json::json!({})),
        ];
        let mut answers = Vec::new();
        for (method, params) in calls {
            let line = serde_json::json!({"jsonrpc": "2.0", "id": method, "method": method, "params": params});
            ws.send(Message::text(line.to_string())).await.unwrap();
            answers.push(loop {
                let next = tokio::time::timeout(Duration::from_secs(60), ws.next()).await;
                let text = next.unwrap().unwrap().unwrap().into_text().unwrap();
                let v: serde_json::Value = serde_json::from_str(&text).unwrap();
                if v["id"] == method {
                    break v;
                }
            });
        }
        answers
    });
    child.kill().unwrap();
    child.wait().unwrap();
    let [mut init, start] = <[_; 2]>::try_from(answers).unwrap();
    (init["result"].take(), start)
}

/// The refusal of `update/start`: always -32009 with its reason.
fn reason(answer: &serde_json::Value) -> &str {
    assert_eq!(answer["error"]["code"], -32009, "{answer}");
    answer["error"]["data"]["reason"].as_str().unwrap()
}

/// S3 `[U21]`: whatever its pairing, a browser starts nothing; neither does a program on stdio, nor a
/// window's connection that nobody reads.
#[test]
fn update_start_is_for_the_desktop_app_and_never_a_browser_stdio_or_auto() {
    let github = GitHub::with(&version(1), "touch \"$HOME/ran\"\n");
    let home = github.home();
    home.stamp(&serde_json::json!({"v": 1, "checked_at": now(), "answered_at": now(), "latest": version(1), "told": true}));

    let (init, start) = in_a_browser(&home);
    assert_eq!(init["paired"], true);
    assert_eq!(
        init["update"],
        serde_json::json!({"latest": version(1), "install": false, "tell": false})
    );
    assert_eq!(reason(&start), "not_a_person");

    for capabilities in [PERSON, r#"{"interactive": true, "auto_respond": true}"#] {
        let mut stdio = Wire::stdio(&home);
        assert_eq!(stdio.initialize(capabilities)["transport"], "stdio");
        assert_eq!(reason(&stdio.call("update/start", "{}")), "not_a_person");
    }
    for capabilities in [
        "{}",
        r#"{"interactive": true}"#,
        r#"{"trust_screen": true}"#,
    ] {
        let mut app = Wire::app(&home, Path::new(BIN));
        let init = app.initialize(capabilities);
        assert!(init.get("update").is_none(), "{init}");
        assert_eq!(reason(&app.call("update/start", "{}")), "not_a_person");
    }
    assert!(!home.p.home.path().join("ran").exists());
    assert_eq!(github.asked(), Vec::<String>::new());

    // The window's own connection, on a program that is no release: the next gate.
    let source = Home::new();
    let mut app = Wire::app(&source, Path::new(BIN));
    assert!(app.initialize(PERSON).get("update").is_none());
    assert_eq!(reason(&app.call("update/start", "{}")), "not_a_release");
}

/// U10: the engine decides the version.
#[test]
fn update_start_takes_no_parameters() {
    let github = GitHub::with(&version(1), "touch \"$HOME/ran\"\n");
    let home = github.home();
    let mut app = Wire::app(&home, Path::new(BIN));
    app.initialize(PERSON);
    for params in [
        r#"{"version": "0.0.1"}"#,
        r#"{"base": "http://127.0.0.1:1"}"#,
        r#"["0.0.1"]"#,
    ] {
        let answer = app.call("update/start", params);
        assert_eq!(answer["error"]["code"], -32602, "{answer}");
    }
    assert_eq!(github.asked(), Vec::<String>::new());
    assert!(!home.p.home.path().join("ran").exists());
}

/// U2, U4, U5: the first person is told how it works, the check runs behind a person's `initialize`, and
/// what it finds is said at the next one.
#[test]
fn initialize_names_a_newer_version_only_to_a_person() {
    let github = GitHub::with(&version(1), "");
    let home = github.home();
    let update = |home: &Home| Wire::app(home, Path::new(BIN)).initialize(PERSON)["update"].take();
    let info = |latest: Option<String>, tell: bool| serde_json::json!({"latest": latest, "install": true, "tell": tell});
    assert_eq!(update(&home), info(None, true));
    assert_eq!(update(&home), info(None, false), "said once");
    assert_eq!(github.asked(), Vec::<String>::new());

    home.stamp(&two_days_old(None));
    // Not a person: no word, and the day's question is not asked.
    let mut stdio = Wire::stdio(&home);
    assert!(stdio.initialize(PERSON).get("update").is_none());
    drop(stdio);
    assert_eq!(github.asked(), Vec::<String>::new());

    let mut app = Wire::app(&home, Path::new(BIN));
    assert_eq!(app.initialize(PERSON)["update"], info(None, false));
    let deadline = Instant::now() + Duration::from_secs(20);
    let known = || {
        std::fs::read_to_string(home.state().join("update.json"))
            .unwrap()
            .contains(&version(1))
    };
    while !known() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(app);
    assert_eq!(update(&home), info(Some(version(1)), false));
    assert_eq!(
        github.asked(),
        ["HEAD /rpribau/Haecceity/releases/latest"],
        "once a day"
    );

    // Switched off, by the setting or by the variable.
    let off = github.home().with("HAE_NO_UPDATE_CHECK", "1");
    off.stamp(&two_days_old(Some(&version(1))));
    assert_eq!(update(&off), serde_json::Value::Null);
}

/// §5.4 through the app's engine: it answers when the installer runs, says how it ended, and an engine that was
/// replaced under itself installs nothing more.
#[test]
fn the_app_updates_and_is_told_how_it_ended() {
    let next = version(1);
    let github = GitHub::with(
        &next,
        &format!("printf 'one\\033[2J\\ntwo\\n'\n{}", puts(&next)),
    );
    let home = github.home();
    let program = home.installed();
    let mut app = Wire::app(&home, &program);
    app.initialize(PERSON);
    let answer = app.call("update/start", "{}");
    assert_eq!(
        answer["result"],
        serde_json::json!({"version": next}),
        "{answer}"
    );
    let ended = loop {
        let said = app.next();
        if said["method"] == "update/ended" {
            break said["params"].clone();
        }
    };
    assert_eq!(ended["ok"], true, "{ended}");
    assert_eq!(ended["version"], next);
    assert_eq!(ended["lines"], serde_json::json!(["one\\u{1b}[2J", "two"]));
    assert_eq!(
        home.run_as(&program, &["--version"]).1,
        format!("hae {next}\n")
    );
    assert_eq!(reason(&app.call("update/start", "{}")), "restart");

    // An installer that fails.
    let github = GitHub::with(&next, "echo no; exit 1\n");
    let home = github.home();
    let program = home.installed();
    let mut app = Wire::app(&home, &program);
    app.initialize(PERSON);
    app.call("update/start", "null");
    let ended = loop {
        let said = app.next();
        if said["method"] == "update/ended" {
            break said["params"].clone();
        }
    };
    assert_eq!(
        ended,
        serde_json::json!({"ok": false, "version": next, "lines": ["no"]})
    );

    // Nothing newer, then no answer.
    let github = GitHub::with("0.0.1", "");
    let home = github.home();
    let program = home.installed();
    let mut app = Wire::app(&home, &program);
    app.initialize(PERSON);
    assert_eq!(reason(&app.call("update/start", "{}")), "up_to_date");
    github.forge.with(|s| s.latest = (500, String::new()));
    assert_eq!(reason(&app.call("update/start", "{}")), "could_not_check");
}
