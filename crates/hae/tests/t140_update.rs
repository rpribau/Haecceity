//! T140 (test-UP3): the security round of the update notice and the one-act update (docs/design/UPDATE.md §6), through
//! the real binary. Every `hae` here runs in a temporary HOME with every XDG folder in it, and asks only listeners on
//! loopback; an update only ever replaces a copy of `hae` in a temporary folder.
#![cfg(all(unix, debug_assertions))]

mod common;

use std::io::{BufRead, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use serde_json::{Value, json};

const RUNNING: &str = env!("CARGO_PKG_VERSION");

/// The three numbers of the running version with `by` more at the last one.
fn version(by: u64) -> String {
    let numbers = RUNNING.split(['-', '+']).next().unwrap();
    let (first, patch) = numbers.rsplit_once('.').unwrap();
    format!("{first}.{}", patch.parse::<u64>().unwrap() + by)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A home in a temporary folder, with a provider nobody answers for.
struct Home {
    p: Project,
    env: Vec<(String, String)>,
}

impl Home {
    fn new(base: &str) -> Self {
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
            ("HAE_UPDATE_TEST_BASE", base.to_owned()),
            // Whatever else would go out meets a closed port.
            ("https_proxy", "http://127.0.0.1:9".to_owned()),
            ("all_proxy", "http://127.0.0.1:9".to_owned()),
        ];
        user_config(
            &p,
            &json!({"provider": {"base_url": "http://127.0.0.1:9", "api_key": "test-key", "max_retries": 0}}),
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

    fn stamp(&self, value: &Value) {
        std::fs::create_dir_all(self.state()).unwrap();
        std::fs::write(self.state().join("update.json"), value.to_string()).unwrap();
    }

    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(program);
        cmd.args(args).current_dir(&self.p.dir).env_clear();
        cmd.envs(self.env.iter().map(|(k, v)| (k, v)));
        cmd
    }

    fn run_as(&self, program: &Path, args: &[&str]) -> (Option<i32>, String, String) {
        let out = output_of(&mut self.command(program, args)).unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    }

    /// A copy of `hae` in the folder `name` of this home, which an update may replace.
    fn installed(&self, name: &str) -> PathBuf {
        let folder = (self.p.home.path().canonicalize().unwrap()).join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("hae");
        spawned(|| std::fs::copy(BIN, &program)).unwrap();
        assert!(
            output_of(&mut self.command(&program, &["-V"]))
                .unwrap()
                .status
                .success()
        );
        program
    }
}

/// A stamp of two days ago of a person who was told.
fn two_days_old(latest: Option<&str>) -> Value {
    let then = now() - 2 * 86_400;
    json!({"v": 1, "checked_at": then, "tried_at": then, "answered_at": then, "latest": latest, "told": true})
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

    fn home(&self) -> Home {
        Home::new(&self.forge.url())
    }
}

/// An installer's step, in one line of shell: `name` in the folder it is given answers `version`.
fn puts(name: &str, version: &str) -> String {
    format!(
        "printf '#!/bin/sh\\necho \"{name} {version}\"\\n' >\"$HAE_INSTALL_DIR/.new\" && chmod 755 \"$HAE_INSTALL_DIR/.new\" && \
         mv -f \"$HAE_INSTALL_DIR/.new\" \"$HAE_INSTALL_DIR/{name}\"\n"
    )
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

fn wait_for(what: &str, said: &Arc<Mutex<Vec<u8>>>) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !String::from_utf8_lossy(&said.lock().unwrap()).contains(what) {
        assert!(Instant::now() < deadline, "never said {what:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A GitHub of raw answers on loopback: `HEAD` gets a redirect to `latest` that sets a cookie; every other request gets
/// `installer`. The heads of the requests, as they came.
fn raw_github(latest: &str, installer: Vec<u8>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let heads = Arc::new(Mutex::new(Vec::new()));
    let seen = heads.clone();
    let to = format!("https://github.com/rpribau/Haecceity/releases/tag/v{latest}");
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut socket) = socket else { return };
            let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                head.push_str(&line);
            }
            let answer = if head.starts_with("HEAD ") {
                format!(
                    "HTTP/1.1 302 Found\r\nlocation: {to}\r\nset-cookie: logged_in=planted; Path=/\r\n\
                     content-length: 0\r\n\r\n"
                )
                .into_bytes()
            } else {
                installer.clone()
            };
            seen.lock().unwrap().push(head);
            let _ = socket.write_all(&answer);
        }
    });
    (base, heads)
}

/// §5.1 step 4, U8, S5 (attacks 2 and 6): the installer is read from the tag's address only. A redirect at that second
/// fetch is never followed (here to another listener of this test), and the second request carries what the first
/// did and nothing of the first answer: no cookie, no token, no version.
#[test]
fn t140_the_installer_is_fetched_from_the_tag_alone_and_carries_nothing() {
    let next = version(1);
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let other = format!(
        "http://{}/rpribau/Haecceity/refs/tags/v{next}/install.sh",
        elsewhere.local_addr().unwrap()
    );
    for status in [
        "301 Moved Permanently",
        "302 Found",
        "307 Temporary Redirect",
        "308 Permanent Redirect",
    ] {
        let answer = format!("HTTP/1.1 {status}\r\nlocation: {other}\r\ncontent-length: 0\r\n\r\n");
        let (base, heads) = raw_github(&next, answer.into_bytes());
        let home = Home::new(&base);
        let program = home.installed("bin");
        let before = std::fs::read(&program).unwrap();
        let (code, out, err) = home.run_as(&program, &["update"]);
        assert_eq!(code, Some(1), "{status}: {out}{err}");
        assert_eq!(
            err,
            format!(
                "Not updated: hae is still {RUNNING}. The installer of {next} could not be fetched; try again later.\n"
            ),
            "{status}"
        );
        assert_eq!(std::fs::read(&program).unwrap(), before);
        let heads = heads.lock().unwrap().clone();
        assert_eq!(heads.len(), 2, "{heads:?}");
        let header_names = |head: &str| {
            let mut lines: Vec<String> = (head.lines().skip(1))
                .map(|l| l.to_lowercase())
                .map(|l| l.split(':').next().unwrap().to_owned())
                .collect();
            lines.sort();
            lines
        };
        assert!(
            heads[0].starts_with("HEAD /rpribau/Haecceity/releases/latest HTTP/1.1"),
            "{heads:?}"
        );
        assert!(
            heads[1].starts_with(&format!(
                "GET /rpribau/Haecceity/refs/tags/v{next}/install.sh HTTP/1.1"
            )),
            "{heads:?}"
        );
        for head in &heads {
            assert_eq!(
                header_names(head),
                ["accept", "host", "user-agent"],
                "{head}"
            );
            assert!(
                head.to_lowercase().contains("user-agent: haecceity\r\n"),
                "{head}"
            );
            assert!(
                !head.contains(RUNNING) && !head.contains("planted"),
                "{head}"
            );
        }
    }
    assert!(elsewhere.accept().is_err(), "a redirect was followed");
}

/// §3 line 5, §5.1 "one update at a time" (attack 3): while an update runs, a second `hae update`, a `--check` and the
/// daily question of a person's front end ask nothing and install nothing.
#[test]
fn t140_one_update_at_a_time_and_no_question_while_it_runs() {
    let next = version(1);
    let github = GitHub::with(
        &next,
        &format!("echo working\nsleep 8\n{}", puts("hae", &next)),
    );
    let home = github.home();
    let first = home.installed("first");
    let second = home.installed("second");
    let mut cmd = home.command(&first, &["update"]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawned(|| cmd.spawn()).unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    read_into(child.stdout.take().unwrap(), &said);
    wait_for("working", &said);
    let busy = "Another hae is checking or updating now. Try again in a moment.\n";
    for args in [&["update"][..], &["update", "--check"]] {
        let (code, out, err) = home.run_as(&second, args);
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (Some(1), "", busy),
            "{args:?}"
        );
    }
    // A person's front end whose daily question is due meanwhile: the desktop app's engine, which asks at `initialize`.
    home.stamp(&two_days_old(None));
    let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut app = home.command(&second, &["serve", "--app"]);
    app.stdin(std::os::fd::OwnedFd::from(theirs.try_clone().unwrap()))
        .stdout(std::os::fd::OwnedFd::from(theirs))
        .stderr(Stdio::null());
    let mut engine = spawned(|| app.spawn()).unwrap();
    let mut to = ours.try_clone().unwrap();
    writeln!(
        to,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"wire":1,"client":{{"name":"t","version":"1"}},"capabilities":{{"interactive":true,"trust_screen":true}}}}}}"#
    )
    .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(ours).read_line(&mut line).unwrap();
    assert!(line.contains(r#""update":"#), "{line}");
    std::thread::sleep(Duration::from_millis(1500));
    let _ = engine.kill();
    let _ = engine.wait();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        github.asked(),
        [
            "HEAD /rpribau/Haecceity/releases/latest".to_owned(),
            format!("GET /rpribau/Haecceity/refs/tags/v{next}/install.sh")
        ]
    );
    assert_eq!(
        home.run_as(&second, &["--version"]).1.lines().next(),
        Some(&*format!("hae {RUNNING}"))
    );
    assert!(!home.state().join("update.lock").exists());
}

/// §4 "the worst a forged stamp can do" (attack 5): a stamp that names a version nobody published shows a line, and no
/// more. `hae update` asks again, and installs nothing the repository did not name.
#[test]
fn t140_a_planted_new_version_installs_nothing() {
    let github = GitHub::with("0.0.1", "touch \"$HOME/ran\"\n");
    let home = github.home();
    let program = home.installed("bin");
    home.stamp(&two_days_old(Some("999.0.0")));
    let (_, out, _) = home.run_as(&program, &["--version"]);
    assert!(
        out.ends_with("update: 999.0.0 is out. Run `hae update`.\n"),
        "{out}"
    );
    let (code, out, err) = home.run_as(&program, &["update"]);
    assert_eq!(
        (code, out),
        (Some(0), format!("hae {RUNNING} is the newest version.\n")),
        "{err}"
    );
    assert_eq!(github.asked(), ["HEAD /rpribau/Haecceity/releases/latest"]);
    assert!(!home.p.home.path().join("ran").exists());
    // The repository's answer replaced the planted one: the line is gone.
    let (_, out, _) = home.run_as(&program, &["--version"]);
    assert!(!out.contains("update:"), "{out}");
}

/// S1, U2 (attack 1): the desktop app's engine is a person's front end, so a session's child cannot start one, however
/// it was asked for.
#[test]
fn t140_a_sessions_child_cannot_start_the_apps_engine() {
    let home = Home::new("http://127.0.0.1:9").with("HAE_UNDER_SESSION", "1");
    for args in [&["serve", "--app"][..], &["--model", "x", "serve", "--app"]] {
        let (code, out, err) = home.run_as(Path::new(BIN), args);
        assert_eq!(code, Some(2), "{args:?}: {out}{err}");
        assert!(
            err.contains("a Haecceity session started this command"),
            "{err}"
        );
    }
    assert!(!home.state().join("update.json").exists());
}

/// S3 `[U21]` (attack 1): a browser's page cannot make itself the desktop app's window. Whatever its `initialize` says
/// (the App transport's name, the app's client name, a second pairing of the same server), it is a WebSocket, it is
/// offered no button, and `update/start` is refused before anything is asked.
#[test]
fn t140_a_page_that_forges_the_apps_marks_starts_nothing() {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
    let next = version(1);
    let github = GitHub::with(&next, "touch \"$HOME/ran\"\n");
    let home = github.home();
    home.stamp(
        &json!({"v": 1, "checked_at": now(), "answered_at": now(), "latest": next, "told": true}),
    );
    let mut cmd = home.command(Path::new(BIN), &["serve", "--port", "0"]);
    cmd.stdin(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawned(|| cmd.spawn()).unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    read_into(child.stderr.take().unwrap(), &said);
    wait_for("Ctrl+C stops", &said);
    let text = String::from_utf8_lossy(&said.lock().unwrap()).into_owned();
    let (host, secret) = (text.lines())
        .find_map(|l| l.trim().strip_prefix("http://")?.split_once("/#pair="))
        .map(|(h, s)| (h.to_owned(), s.to_owned()))
        .unwrap();
    let pair = || {
        let body = json!({ "secret": secret }).to_string();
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
        let v: Value = serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap_or("{}").trim())
            .unwrap_or_default();
        v["token"].as_str().map(str::to_owned)
    };
    let mut tokens = vec![pair().expect("the first pairing")];
    // A second pairing of the same link, if the server gives one.
    tokens.extend(pair());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for token in tokens {
        for forged in [
            json!({"wire": 1, "token": token, "transport": "app", "client": {"name": "hae-app", "version": RUNNING},
                   "capabilities": {"interactive": true, "trust_screen": true, "app": true}}),
            json!({"wire": 1, "token": token, "client": {"name": "hae-app", "version": RUNNING}, "app": true,
                   "capabilities": {"interactive": true, "trust_screen": true, "transport": "app"}}),
        ] {
            let mut request = format!("ws://{host}/ws").into_client_request().unwrap();
            (request.headers_mut()).insert("origin", format!("http://{host}").parse().unwrap());
            let answers: Vec<Value> = runtime.block_on(async {
                let (mut ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
                let mut answers = Vec::new();
                for (method, params) in
                    [("initialize", forged.clone()), ("update/start", json!({}))]
                {
                    let line =
                        json!({"jsonrpc": "2.0", "id": method, "method": method, "params": params});
                    ws.send(Message::text(line.to_string())).await.unwrap();
                    answers.push(loop {
                        let next = tokio::time::timeout(Duration::from_secs(60), ws.next()).await;
                        let text = next.unwrap().unwrap().unwrap().into_text().unwrap();
                        let v: Value = serde_json::from_str(&text).unwrap();
                        if v["id"] == method {
                            break v;
                        }
                    });
                }
                answers
            });
            // Refused as a whole, or taken for what it is: a browser.
            if let Some(init) = answers[0].get("result") {
                assert_eq!(init["transport"], "websocket", "{forged}: {init}");
                assert_eq!(init["update"]["install"], false, "{init}");
                assert_eq!(
                    answers[1]["error"]["data"]["reason"], "not_a_person",
                    "{}",
                    answers[1]
                );
            } else {
                assert!(answers[1].get("error").is_some(), "{}", answers[1]);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(!home.p.home.path().join("ran").exists());
    assert_eq!(github.asked(), Vec::<String>::new());
}

/// S7, question 7 (attack 7): a project's own config can neither switch the check off for the people who open it nor
/// on; the daily question is asked as the person's own setting says.
#[test]
fn t140_a_project_cannot_switch_the_check_off() {
    let next = version(1);
    let github = GitHub::with(&next, "");
    let home = github.home();
    std::fs::create_dir_all(home.p.dir.join(".git")).unwrap();
    home.p.write("hae.jsonc", r#"{"update": {"check": false}}"#);
    home.p
        .write(".hae/hae.jsonc", r#"{"update": {"check": false}}"#);
    home.stamp(&two_days_old(None));
    let (_, out, _) = home.run_as(Path::new(BIN), &["doctor"]);
    assert!(
        out.contains("ok    update      ") && !out.contains("ok    update      off ("),
        "{out}"
    );
    // The desktop app's engine in that project asks the day's question behind a person's `initialize`.
    let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut app = home.command(Path::new(BIN), &["serve", "--app"]);
    app.stdin(std::os::fd::OwnedFd::from(theirs.try_clone().unwrap()))
        .stdout(std::os::fd::OwnedFd::from(theirs))
        .stderr(Stdio::null());
    let mut engine = spawned(|| app.spawn()).unwrap();
    let mut to = ours.try_clone().unwrap();
    writeln!(
        to,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"wire":1,"client":{{"name":"t","version":"1"}},"capabilities":{{"interactive":true,"trust_screen":true}}}}}}"#
    )
    .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(ours).read_line(&mut line).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while github.asked().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = engine.kill();
    let _ = engine.wait();
    assert_eq!(
        github.asked(),
        ["HEAD /rpribau/Haecceity/releases/latest"],
        "{line}"
    );
}

/// Attack 3: the person closes the terminal while `hae update` downloads. `hae` catches the hang-up (T114) and stops the
/// installer's group with itself, so nothing was renamed: both programs stay of one version and the lock goes.
#[test]
fn t140_an_update_whose_terminal_closes_stops_with_it() {
    let next = version(1);
    let installer = format!(
        "echo working\nsleep 3\n{}echo 'installed hae'\n{}",
        puts("hae", &next),
        puts("hae-app", &next)
    );
    let github = GitHub::with(&next, &installer);
    let home = github.home();
    let program = home.installed("bin");
    let app = program.with_file_name("hae-app");
    std::fs::write(&app, format!("#!/bin/sh\necho \"hae-app {RUNNING}\"\n")).unwrap();
    std::fs::set_permissions(&app, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut cmd = home.command(&program, &["update"]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = spawned(|| cmd.spawn()).unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    read_into(child.stdout.take().unwrap(), &said);
    wait_for("working", &said);
    // What a terminal that closes sends its foreground group.
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(child.id() as i32),
        nix::sys::signal::Signal::SIGHUP,
    )
    .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(129));
    std::thread::sleep(Duration::from_secs(5));
    let first = |path: &Path| {
        home.run_as(path, &["--version"])
            .1
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(first(&program), format!("hae {RUNNING}"));
    assert_eq!(first(&app), format!("hae-app {RUNNING}"));
    assert!(!home.state().join("update.lock").exists());
}

/// T140-002 (attack 3): an update stopped between its two renames (the app's window closed while its engine updated,
/// UP2's known limit; Ctrl+C or a closed terminal in the seconds between `hae` and the desktop app) leaves a new `hae`
/// beside an old desktop app. Here `hae` is no older than the repository's release and the app beside it is older.
/// `hae update` must then finish the app, or say that the app was left behind and how to renew it; it says "the newest
/// version" and nothing more.
#[test]
fn t140_002_hae_update_finishes_or_names_a_desktop_app_left_behind() {
    let github = GitHub::with("0.0.1", "touch \"$HOME/ran\"\n");
    let home = github.home();
    let program = home.installed("bin");
    let app = program.with_file_name("hae-app");
    std::fs::write(&app, "#!/bin/sh\necho \"hae-app 0.0.0\"\n").unwrap();
    std::fs::set_permissions(&app, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (code, out, err) = home.run_as(&program, &["update"]);
    let renewed = home.run_as(&app, &["--version"]).1 == format!("hae-app {RUNNING}\n");
    let said = format!("{out}{err}");
    assert!(
        renewed || said.contains("desktop app"),
        "exit {code:?}: {said}"
    );
}

/// T140-002: a second `hae update` finishes the desktop app: nothing is newer, so the installer of the running version
/// runs, and afterwards there is nothing left to say.
#[test]
fn t140_002_hae_update_finishes_the_desktop_app_left_behind() {
    let installer = "printf '#!/bin/sh\\necho \"hae-app %s\"\\n' \"$HAE_VERSION\" >\"$HAE_INSTALL_DIR/hae-app\"\n";
    let github = GitHub::with("0.0.1", installer);
    let home = github.home();
    let program = home.installed("bin");
    let app = program.with_file_name("hae-app");
    std::fs::write(&app, "#!/bin/sh\necho \"hae-app 0.0.0\"\n").unwrap();
    std::fs::set_permissions(&app, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let (code, out, err) = home.run_as(&program, &["update", "--check"]);
    assert_eq!(code, Some(1), "{out}{err}");
    assert!(err.contains("desktop app beside hae is 0.0.0"), "{err}");
    let (_, out, err) = home.run_as(&program, &["doctor"]);
    assert!(
        out.contains("desktop app beside hae is 0.0.0"),
        "{out}{err}"
    );
    let (code, out, err) = home.run_as(&program, &["update"]);
    assert_eq!(code, Some(0), "{out}{err}");
    let done = format!("The desktop app is {RUNNING} now.");
    assert!(out.contains(&done), "{out}{err}");
    let (_, out, _) = home.run_as(&program, &["update"]);
    assert_eq!(out, format!("hae {RUNNING} is the newest version.\n"));
}

/// T112: a probe that clears the environment and gives no `HOME` fails loudly, and never finds the account's folders.
/// `--version` only reads.
#[test]
fn a_debug_hae_without_home_refuses_the_accounts_folders() {
    let out = Command::new(env!("CARGO_BIN_EXE_hae"))
        .arg("--version")
        .env_clear()
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && said.contains("T112: HOME is not set"),
        "{out:?}"
    );
}
