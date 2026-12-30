//! DA2a and DA2b (DESKTOP-APP.md §3, §4.1): what the window lets through, without a window. The engine here is
//! a script on the same socket pair the real one gets.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use hae_app::channel::{Answer, Channel, End, FRAME};
use hae_app::engine::{self, Engine, News};
use hae_app::page::{Running, Said};
use hae_app::settings::{Theme, keep_theme, theme};
use hae_app::{again, links, one, page, settings, shell, words};

const LIMIT: Duration = Duration::from_secs(60);

fn script(folder: &Path, body: &str) -> PathBuf {
    let path = folder.join("hae");
    hae_testkit::write_program(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    path
}

fn initialized(version: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"server":{{"name":"hae","version":"{version}"}},"project":{{"root":"/p","name":"tamarind"}}}}}}"#
    )
}

struct Started {
    engine: Engine,
    page: Sender<String>,
    channel: Arc<Channel>,
    answers: Receiver<Answer>,
    news: Receiver<News>,
    _folder: tempfile::TempDir,
}

fn start(body: &str) -> Started {
    start_in(None, body)
}

fn start_in(mode: Option<&str>, body: &str) -> Started {
    let folder = tempfile::tempdir().unwrap();
    let program = script(folder.path(), body);
    let env = vec![("FROM_THE_SHELL".into(), "yes".into())];
    let (page, input) = channel();
    let (said, news) = channel();
    let (answer, answers) = channel();
    let lines = Arc::new(Channel::default());
    let served = lines.clone();
    std::thread::spawn(move || served.serve(|a| drop(answer.send(a))));
    let engine = Engine::start(
        &program,
        folder.path(),
        mode,
        &env,
        input,
        lines.clone(),
        move |n| {
            drop(said.send(n));
        },
    )
    .unwrap();
    Started {
        engine,
        page,
        channel: lines,
        answers,
        news,
        _folder: folder,
    }
}

impl Started {
    fn ask(&self) -> Answer {
        self.channel.ask();
        self.answers.recv_timeout(LIMIT).unwrap()
    }
}

/// T134-007: the mode `hae app` was given reaches the engine.
#[test]
fn the_engine_is_started_in_the_mode_the_window_was_given() {
    let started = start_in(Some("plan"), "echo \"$*\" > args");
    started.engine.wait(LIMIT);
    let args = std::fs::read_to_string(started._folder.path().join("args")).unwrap();
    assert_eq!(args, "serve --app --permission-mode plan\n");
}

#[test]
fn an_address_outside_the_app_is_refused() {
    for ours in [
        "hae://app/",
        "hae://app/?session=1",
        "hae://app/#x",
        "hae://app/?a#b",
    ] {
        assert!(page::is_page(ours), "{ours}");
    }
    for other in [
        "https://example.com/",
        "https://example.com/hae://app/",
        "hae://app.example.com/",
        "hae://app@example.com/",
        "hae://app",
        "hae://other/",
        "hae://app/assets/x.js",
        "hae://app/licenses.txt",
        "hae://app/start",
        "about:blank",
        "file:///etc/hosts",
        "javascript:alert(1)",
        "data:text/html,x",
        "http://127.0.0.1:4000/",
        "",
    ] {
        assert!(!page::is_page(other), "{other}");
    }
}

#[test]
fn only_the_pages_files_are_served_with_the_servers_headers() {
    let (kind, html) = page::file("/").unwrap();
    assert_eq!(kind, "text/html; charset=utf-8");
    assert!(String::from_utf8_lossy(html).contains("<div id=\"root\">"));
    assert!(page::file("/licenses.txt").is_some());
    for none in [
        "/BUILD.json",
        "/index.html/..",
        "/assets/../BUILD.json",
        "/assets/",
        "/rx",
        "//",
        "",
    ] {
        assert!(page::file(none).is_none(), "{none}");
    }
    let headers: Vec<_> = page::headers("/").collect();
    let (_, policy) = &headers[0];
    assert!(policy.contains("default-src 'none'"), "{policy}");
    assert!(!policy.contains("ws:"), "{policy}");
    assert_eq!(headers.len(), 1 + hae_protocol::page::HEADERS.len());
}

/// TERMINAL-PANE.md D10: the terminal's document has its own policy, and only the page frames it.
#[test]
fn the_terminals_document_is_served_and_opened_and_cannot_speak_to_the_window() {
    let (kind, html) = page::file("/terminal-frame").unwrap();
    assert_eq!(kind, "text/html; charset=utf-8");
    assert!(String::from_utf8_lossy(html).contains("<main id=\"t\">"));
    let headers: Vec<_> = page::headers("/terminal-frame").collect();
    assert_eq!(headers.len(), 1 + hae_protocol::page::HEADERS.len());
    let of = |name: &str| &headers.iter().find(|(n, _)| *n == name).unwrap().1;
    assert_eq!(
        of("content-security-policy"),
        hae_protocol::page::FRAME_POLICY
    );
    assert_eq!(of("x-frame-options"), "SAMEORIGIN");
    let frame = "hae://app/terminal-frame";
    assert!(page::may_open(frame) && page::may_open("hae://app/?session=1"));
    // What a frame says to the window is dropped by its address.
    assert!(!page::is_page(frame));
    for other in [
        "hae://app/terminal-frame/",
        "hae://app/terminal-frame?x",
        "hae://app/licenses.txt",
        "https://example.com/terminal-frame",
        "about:blank",
    ] {
        assert!(!page::may_open(other), "{other}");
    }
}

#[test]
fn an_engine_is_only_taken_from_beside_the_window_or_the_bundle() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let window = root.join("bin/hae-app");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    // `hae` is on this process's PATH or not: it is never looked for there.
    assert!(engine::find_for(&window).is_err());
    let beside = script(&root.join("bin"), "");
    assert_eq!(engine::find_for(&window).unwrap(), beside);

    let contents = root.join("Haecceity.app/Contents");
    let (macos, resources) = (contents.join("MacOS"), contents.join("Resources"));
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::create_dir_all(&resources).unwrap();
    let window = macos.join("hae-app");
    // In a bundle only the written path counts, not a program put beside the window.
    script(&macos, "");
    assert!(engine::find_for(&window).is_err());
    let written = resources.join("engine-path");
    std::fs::write(&written, format!("{}\n", beside.display())).unwrap();
    assert_eq!(engine::find_for(&window).unwrap(), beside);
    for bad in ["hae", "../../bin/hae", "", "/nonexistent/hae"] {
        std::fs::write(&written, bad).unwrap();
        assert!(engine::find_for(&window).is_err(), "{bad}");
    }
    // Not through a link.
    std::fs::remove_file(&written).unwrap();
    std::fs::write(root.join("elsewhere"), beside.display().to_string()).unwrap();
    std::os::unix::fs::symlink(root.join("elsewhere"), &written).unwrap();
    assert!(engine::find_for(&window).is_err());
}

#[test]
fn another_version_is_refused_by_name() {
    let other = start(&format!(
        "read line; echo '{}'; echo '{{\"late\":1}}'; cat >/dev/null",
        initialized("0.0.1")
    ));
    other
        .page
        .send(r#"{"id":1,"method":"initialize"}"#.into())
        .unwrap();
    let Answer::End(end) = other.ask() else {
        panic!("a line of another version reached the page");
    };
    assert_eq!(
        end,
        End::Version {
            engine: Some("0.0.1".into())
        }
    );
    let told: serde_json::Value = serde_json::from_str(&end.json()).unwrap();
    assert_eq!(told["end"], "version");
    assert_eq!(told["engine"], "0.0.1");
    assert_eq!(told["app"], hae_app::VERSION);
    // It is ended, and the reason stays the version.
    assert!(matches!(other.news.recv_timeout(LIMIT), Ok(News::Gone)));
    assert_eq!(other.ask(), Answer::End(end));

    // A `hae` from before the app does not know `--app`.
    let old = start("echo \"error: unexpected argument '--app' found\" >&2; exit 2");
    assert_eq!(old.ask(), Answer::End(End::Version { engine: None }));

    let same = start(&format!(
        "read line; echo '{}'; cat >/dev/null",
        initialized(hae_app::VERSION)
    ));
    same.page.send("{}".into()).unwrap();
    assert_eq!(
        same.ask(),
        Answer::Lines(initialized(hae_app::VERSION) + "\n")
    );
    match same.news.recv_timeout(LIMIT) {
        Ok(News::Ready(project)) => assert_eq!(project, "tamarind"),
        _ => panic!("the engine's answer was not told"),
    }
}

#[test]
fn a_stopped_engine_says_its_last_words_and_a_closed_channel_ends_it() {
    let failed = start("echo 'config.json: line 3' >&2; exit 1");
    let detail = "config.json: line 3".to_owned();
    assert_eq!(failed.ask(), Answer::End(End::Stopped { detail }));

    // `cat` sends every line back until the channel closes: no copy of either end is left open.
    let echo = start("exec cat");
    for line in ["one", "two"] {
        echo.page.send(line.into()).unwrap();
    }
    let mut got = String::new();
    while got.len() < 8 {
        match echo.ask() {
            Answer::Lines(lines) => got += &lines,
            end => panic!("{end:?}"),
        }
    }
    assert_eq!(got, "one\ntwo\n");
    let start = Instant::now();
    echo.engine.close();
    echo.engine.wait(LIMIT);
    assert!(start.elapsed() < LIMIT);
    assert!(matches!(echo.news.recv_timeout(LIMIT), Ok(News::Gone)));
}

#[test]
fn lines_of_one_frame_travel_together() {
    let lines = Arc::new(Channel::default());
    let (answer, answers) = channel();
    let served = lines.clone();
    std::thread::spawn(move || served.serve(|a| drop(answer.send((Instant::now(), a)))));
    const COUNT: usize = 300;
    let pushed = lines.clone();
    let writer = std::thread::spawn(move || {
        for i in 0..COUNT {
            pushed.push(&i.to_string());
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let (mut got, mut times) = (Vec::new(), Vec::new());
    while got.len() < COUNT {
        lines.ask();
        let (at, answer) = answers.recv_timeout(LIMIT).unwrap();
        times.push(at);
        match answer {
            Answer::Lines(text) => got.extend(text.lines().map(str::to_owned)),
            end => panic!("{end:?}"),
        }
    }
    writer.join().unwrap();
    // Every line once and in order, never two answers in one frame: 20 a second at most.
    assert_eq!(FRAME, Duration::from_millis(50));
    assert!(got.iter().enumerate().all(|(i, l)| *l == i.to_string()));
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= FRAME, "{:?}", pair[1] - pair[0]);
    }

    // What came before the end is delivered before the end.
    lines.push("last");
    lines.end(End::Stopped {
        detail: String::new(),
    });
    lines.ask();
    let (_, last) = answers.recv_timeout(LIMIT).unwrap();
    assert_eq!(last, Answer::Lines("last\n".into()));
    lines.ask();
    let (_, end) = answers.recv_timeout(LIMIT).unwrap();
    assert!(matches!(end, Answer::End(End::Stopped { .. })));
    // A page that is gone holds nobody up.
    lines.close();
    lines.push(&"x".repeat(1 << 20));
    assert!(answers.recv_timeout(LIMIT).is_err());
}

/// Settings › About: its Documentation button is a link of a new window. The webview may not go to that
/// address, so the window stays, and the opener takes it as any link of an answer. In a real window:
/// `t131_window.rs`.
#[test]
fn the_documentation_button_does_not_navigate_the_window() {
    let docs = "https://haecceity.rpribau.dev/docs";
    let page = include_str!("../../../ui/src/pages/settings/About.tsx");
    assert!(page.contains(&format!("export const DOCS = \"{docs}\";")));
    assert!(!page::may_open(docs) && !page::is_page(docs));
    assert_eq!(links::may_open(docs).as_deref(), Some(docs));
}

#[test]
fn a_link_of_another_scheme_is_not_opened() {
    for link in [
        "https://example.com/a?b#c",
        "http://127.0.0.1:3000/",
        "mailto:someone@example.com",
        "HTTPS://example.com/",
    ] {
        assert!(links::may_open(link).is_some(), "{link}");
    }
    for link in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,x",
        "hae://app/",
        "x-apple.systempreferences:com.apple.preference.security",
        "ssh://host/",
        "ftp://host/",
        "vscode://file/x",
        "/Applications/Calculator.app",
        "-a Calculator",
        "example.com",
        "",
    ] {
        assert!(links::may_open(link).is_none(), "{link}");
        assert!(!links::open(link), "{link}");
    }
    // The opener gets one argument, and never something it could read as an option.
    let link = links::may_open(" https://example.com/a b\n-a").unwrap();
    assert!(
        link.starts_with("https://") && !link.contains([' ', '\n']),
        "{link}"
    );
}

#[test]
fn the_page_says_four_things_and_nothing_else() {
    let line = r#"{"id":1}"#;
    assert_eq!(
        Said::read(&format!("w{line}")),
        Some(Said::Line(line.into()))
    );
    assert_eq!(
        Said::read(r#"s{"turns":2,"terminals":1,"waiting":true}"#),
        Some(Said::Running(Running {
            turns: 2,
            terminals: 1,
            waiting: true
        }))
    );
    assert_eq!(Said::read("tdark"), Some(Said::Theme(Theme::Dark)));
    for (said, told) in [("u", false), ("utold", true)] {
        assert_eq!(Said::read(said), Some(Said::Installed { told }));
    }
    for bad in [
        "",
        "w{}\n{}",
        "tblue",
        "t",
        "s{}",
        "sx",
        r#"s{"turns":-1,"terminals":0,"waiting":false}"#,
        "rrun",
        "u0.3.3",
        "é",
    ] {
        assert_eq!(Said::read(bad), None, "{bad}");
    }
}

#[test]
fn the_closing_question_says_what_stops() {
    let runs = |turns, terminals| Running {
        turns,
        terminals,
        waiting: false,
    };
    let ask = |running| {
        words::question("tamarind", "Closing", running).map(|(head, line)| format!("{head} {line}"))
    };
    assert_eq!(ask(Some(runs(0, 0))), None);
    for (running, text) in [
        (
            Some(runs(1, 0)),
            "A turn is running in tamarind. Closing stops it.",
        ),
        (
            Some(runs(2, 0)),
            "2 turns are running in tamarind. Closing stops them.",
        ),
        (
            Some(runs(0, 1)),
            "A terminal is open in tamarind. Closing stops it.",
        ),
        (
            Some(runs(1, 1)),
            "A turn is running and a terminal is open in tamarind. Closing stops both.",
        ),
        (
            Some(runs(1, 2)),
            "A turn is running and 2 terminals are open in tamarind. Closing stops them.",
        ),
        (None, "A turn may be running in tamarind. Closing stops it."),
    ] {
        assert_eq!(ask(running).as_deref(), Some(text));
    }
    // A folder's name is the disk's, not ours: one that could read as a sentence is quoted.
    assert_eq!(
        words::question("x. Nothing” runs here", "Closing", Some(runs(1, 0)))
            .unwrap()
            .0,
        "A turn is running in “x. Nothing' runs here”."
    );
    assert_eq!(words::name("tama\u{202e}rind\nx"), "tama\\u{202e}rind\\nx");
    assert_eq!(words::name(&"é".repeat(61)).chars().count(), 60);
    assert_eq!(words::name(&"é".repeat(60)), "é".repeat(60));
}

#[test]
fn the_theme_is_kept_and_nothing_else_is_lost() {
    let folder = tempfile::tempdir().unwrap();
    let state = folder.path().join("state/hae");
    assert_eq!(theme(&state), Theme::System);
    keep_theme(&state, Theme::Dark).unwrap();
    assert_eq!(theme(&state), Theme::Dark);
    let file = state.join("app.json");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    std::fs::write(&file, r#"{"places":[1],"theme":"dark"}"#).unwrap();
    keep_theme(&state, Theme::Light).unwrap();
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(kept, serde_json::json!({"places": [1], "theme": "light"}));
    std::fs::write(&file, "not json").unwrap();
    assert_eq!(theme(&state), Theme::System);
}

#[test]
fn the_program_refuses_under_a_session_and_a_folder_that_is_not_there() {
    let run = |args: &[&str], session: bool| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_hae-app"));
        cmd.args(args).env_remove(hae_config::UNDER_SESSION);
        if session {
            cmd.env(hae_config::UNDER_SESSION, "1");
        }
        let out = cmd.output().unwrap();
        let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
        (out.status.code(), said)
    };
    let (code, said) = run(&["--version"], false);
    assert_eq!(code, Some(0));
    assert_eq!(said.trim(), format!("hae-app {}", hae_app::VERSION));
    let (code, said) = run(&["/"], true);
    assert_eq!(code, Some(2));
    assert!(said.contains("session"), "{said}");
    // Without a folder it opens the last project, or asks for one: a person's too.
    assert_eq!(run(&[], true).0, Some(2));
    assert_eq!(run(&["/", "/"], false).0, Some(2));
    assert_eq!(run(&["/nonexistent"], false).0, Some(2));
}

#[test]
fn the_shell_environment_gives_up_after_its_limit() {
    let folder = tempfile::tempdir().unwrap();
    let program = Path::new(env!("CARGO_BIN_EXE_hae-app"));
    // Stands for a login shell; like one, it runs its last argument.
    let run = r#"/bin/sh -c "$4""#;

    let slow = script(
        folder.path(),
        "sleep 300 & echo $! >\"$0.child\"; sleep 300",
    );
    let start = Instant::now();
    assert_eq!(shell::ask(&slow, program, Duration::from_secs(2)), None);
    assert!(start.elapsed() < LIMIT, "{:?}", start.elapsed());
    // Nothing of it goes on.
    if let Ok(child) = std::fs::read_to_string(folder.path().join("hae.child")) {
        let alive = || {
            let ps = std::process::Command::new("/bin/ps")
                .args(["-o", "stat=", "-p", child.trim()])
                .output()
                .unwrap();
            let stat = String::from_utf8_lossy(&ps.stdout).trim().to_owned();
            !stat.is_empty() && !stat.starts_with('Z')
        };
        while alive() {
            assert!(start.elapsed() < LIMIT, "the shell's child goes on");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    // What its files print is not the environment, and a program they leave behind holds nobody up.
    let good = script(
        folder.path(),
        &format!(
            "echo hello; echo KEY=no; sleep 100 & export KEY='a=b\nc' EMPTY= SHLVL=7; {run}; echo bye"
        ),
    );
    // `None` after the limit, were the pipe read to its end.
    let env = shell::ask(&good, program, LIMIT).expect("an environment");
    let get = |name: &str| {
        let mut found = env.iter().filter(|(n, _)| n == name);
        let value = found.next().map(|(_, v)| v.to_str().unwrap());
        assert!(found.next().is_none(), "{name} twice");
        value
    };
    assert_eq!(get("KEY"), Some("a=b\nc"));
    assert_eq!(get("EMPTY"), Some(""));
    assert!(get("PATH").is_some());
    for not in ["SHLVL", "PWD", "_", "HAE_APP_PROGRAM"] {
        assert_eq!(get(not), None, "{not}");
    }

    for bad in ["exit 1", "echo hello", "head -c 3000000 /dev/zero"] {
        let bad = script(folder.path(), bad);
        assert_eq!(shell::ask(&bad, program, LIMIT), None);
    }
    assert_eq!(shell::ask(Path::new("/nonexistent"), program, LIMIT), None);

    // The real shells of this machine read the line the same way.
    for real in ["/bin/sh", "/bin/bash", "/bin/zsh"] {
        if Path::new(real).is_file() {
            let env = shell::ask(Path::new(real), program, LIMIT);
            assert!(
                env.is_some_and(|e| e.iter().any(|(n, _)| n == "PATH")),
                "{real}"
            );
        }
    }
}

#[test]
fn the_engine_gets_what_the_shell_said() {
    let started = start("echo \"$FROM_THE_SHELL\"; cat >/dev/null");
    assert_eq!(started.ask(), Answer::Lines("yes\n".into()));
}

#[test]
fn the_socket_only_opens_a_folder_that_exists() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    // Short: a socket's path has 103 characters at most.
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("s");
    let project = home.path().join("tamarind").canonicalize();
    assert!(project.is_err());
    std::fs::create_dir(home.path().join("tamarind")).unwrap();
    let project = home.path().join("tamarind").canonicalize().unwrap();
    std::fs::write(home.path().join("file"), "").unwrap();
    std::os::unix::fs::symlink(&project, home.path().join("link")).unwrap();
    assert!(!one::give(&state, &project), "nobody listens");

    let (given, opened) = channel();
    let socket = one::listen(&state, move |g: one::Given| {
        given.send(g.folder.clone()).unwrap();
        g.opened();
    })
    .unwrap();
    let mode = std::fs::metadata(state.join("app"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);

    let say = |message: &[u8]| {
        let mut stream = UnixStream::connect(state.join("app/open")).unwrap();
        // The other side may have gone in the middle of a long one.
        let _ = stream.write_all(message);
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    };
    let at = |name: &str| home.path().join(name).display().to_string();
    let hello = format!("{}\n", hae_app::VERSION);
    for bad in [
        String::new(),
        "tamarind".into(),
        ".".into(),
        at("file"),
        at("nothing"),
        format!("{}\n", at("tamarind")),
        format!("{0}\n{0}", at("tamarind")),
        format!("{}\0", at("tamarind")),
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#.into(),
        "quit".into(),
        "/".repeat(5000),
    ] {
        let answer = say(bad.as_bytes());
        assert!(!answer.contains("\n1"), "{bad:?}: {answer:?}");
        assert!(opened.try_recv().is_err(), "{bad:?}");
    }
    assert_eq!(say(at("tamarind").as_bytes()), format!("{hello}1"));
    assert_eq!(opened.try_recv().unwrap(), project);
    // As the real folder, so the same project is the same window.
    assert_eq!(say(at("link").as_bytes()), format!("{hello}1"));
    assert_eq!(opened.try_recv().unwrap(), project);
    assert!(one::give(&state, &project));
    assert_eq!(opened.try_recv().unwrap(), project);

    // A copy that took its place keeps its socket when the first ends.
    let second = one::listen(&state, drop).unwrap();
    drop(socket);
    assert!(state.join("app/open").exists());
    // It does not say the folder is open: this start opens it itself.
    assert!(!one::give(&state, &project));
    drop(second);
    assert!(!state.join("app/open").exists());

    // Another version is not given the folder.
    let old = std::os::unix::net::UnixListener::bind(state.join("app/open")).unwrap();
    let heard = std::thread::spawn(move || {
        let (mut stream, _) = old.accept().unwrap();
        stream.write_all(b"0.0.1-of-another-day\n").unwrap();
        let mut said = Vec::new();
        let _ = stream.read_to_end(&mut said);
        said
    });
    assert!(!one::give(&state, &project));
    assert_eq!(heard.join().unwrap(), b"");

    // Not through a link in the folder's place.
    std::fs::remove_dir_all(state.join("app")).unwrap();
    std::os::unix::fs::symlink(&project, state.join("app")).unwrap();
    assert!(one::listen(&state, drop).is_err());
}

#[test]
fn the_last_folders_are_kept_ten_at_most_and_each_once() {
    let folder = tempfile::tempdir().unwrap();
    let state = folder.path().join("hae");
    assert!(settings::folders(&state).is_empty());
    assert_eq!(settings::size(&state), None);
    std::fs::create_dir(&state).unwrap();
    let file = state.join("app.json");
    // A later version's place, and what is no place.
    let gateway = r#"{"kind":"gateway","path":"/x","url":"u"}"#;
    std::fs::write(
        &file,
        format!(
            r#"{{"places":[{gateway},{{"kind":"folder","path":"relative"}},3],"theme":"dark"}}"#
        ),
    )
    .unwrap();
    for i in 0..12 {
        settings::keep_folder(&state, Path::new(&format!("/p/{i}"))).unwrap();
    }
    settings::keep_folder(&state, Path::new("/p/5")).unwrap();
    let kept: Vec<_> = settings::folders(&state);
    let names = ["5", "11", "10", "9", "8", "7", "6", "4", "3", "2"];
    let want: Vec<_> = names.map(|n| PathBuf::from(format!("/p/{n}"))).into();
    assert_eq!(kept, want);
    assert!(std::fs::read_to_string(&file).unwrap().contains("gateway"));
    assert_eq!(theme(&state), Theme::Dark);

    settings::keep_size(&state, (900.4, 700.0)).unwrap();
    assert_eq!(settings::size(&state), Some((900.0, 700.0)));
    for bad in ["[0,5]", "[1e9,700]", "[900]", "\"big\"", "[\"900\",700]"] {
        std::fs::write(&file, format!(r#"{{"size":{bad}}}"#)).unwrap();
        assert_eq!(settings::size(&state), None, "{bad}");
    }
}

#[test]
fn quitting_asks_one_question_that_names_every_project() {
    let runs = |turns, terminals| {
        Some(Running {
            turns,
            terminals,
            waiting: false,
        })
    };
    let ask = |projects: &[(&str, Option<Running>)]| {
        let projects: Vec<_> = projects
            .iter()
            .map(|(n, r)| ((*n).to_owned(), *r))
            .collect();
        words::quitting(&projects).map(|(head, lines)| format!("{head}\n{lines}"))
    };
    assert_eq!(
        ask(&[("tamarind", runs(0, 0)), ("walnut", runs(0, 0))]),
        None
    );
    // One that works is asked about as when its window closes.
    assert_eq!(
        ask(&[("tamarind", runs(0, 0)), ("walnut", runs(1, 0))]).unwrap(),
        "A turn is running in walnut.\nClosing stops it."
    );
    assert_eq!(
        ask(&[
            ("tamarind", runs(1, 0)),
            ("walnut", runs(2, 1)),
            ("birch", None),
            ("oak", runs(0, 0))
        ])
        .unwrap(),
        "Something is running in 3 projects.\n\
         A turn is running in tamarind.\n\
         2 turns are running and a terminal is open in walnut.\n\
         A turn may be running in birch.\n\
         Closing stops all of it."
    );
    // Two windows on one project.
    assert_eq!(words::both(runs(1, 0), runs(1, 1)), runs(2, 1));
    assert_eq!(words::both(runs(1, 0), None), runs(1, 0));
    assert_eq!(words::both(runs(0, 0), None), None);
    assert_eq!(words::folder(Path::new("/a/tamarind")), "tamarind");
    assert_eq!(words::folder(Path::new("/")), "/");
}

/// Two stand-in programs that say these first lines at `--version`.
fn programs(folder: &Path, engine: &str, app: &str) -> (PathBuf, PathBuf) {
    let make = |name: &str, says: &str| {
        let own = folder.join(name);
        std::fs::create_dir_all(&own).unwrap();
        script(&own, &format!("[ \"$*\" = --version ] && echo '{says}'"))
    };
    (make("engine", engine), make("app", app))
}

#[test]
fn the_window_opens_again_only_when_the_engine_changed() {
    let folder = tempfile::tempdir().unwrap();
    let changed = |engine: &str, app: &str| {
        let (engine, app) = programs(folder.path(), engine, app);
        again::changed(&engine, &app)
    };
    let own = hae_app::VERSION;
    assert!(changed("hae 9.9.9\nbuild x", "hae-app 9.9.9"));
    // S9: the page may say `u` as often as it likes; nothing was installed.
    assert!(!changed(&format!("hae {own}"), &format!("hae-app {own}")));
    // macOS kept the bundle: this window would only open again as it is.
    assert!(!changed("hae 9.9.9", &format!("hae-app {own}")));
    assert!(!changed("hae 9.9.9", "hae-app 9.9.8"));
    assert!(!changed(&format!("hae {own}"), "hae-app 9.9.9"));
    // No version at all is no evidence.
    assert!(!changed("", ""));
    assert!(!changed("something else", "something else"));
    let none = folder.path().join("none");
    assert!(!again::changed(&none, &none));
}

#[test]
fn opening_again_asks_when_a_turn_runs() {
    let runs = |turns, terminals| Running {
        turns,
        terminals,
        waiting: false,
    };
    let asks = |projects: &[(&str, Option<Running>)]| {
        let projects: Vec<_> = (projects.iter())
            .map(|(name, now)| ((*name).to_owned(), *now))
            .collect();
        words::quitting(&projects).map(|(head, line)| format!("{head} {line}"))
    };
    // A turn that began after the page's question, or in another window.
    assert_eq!(
        asks(&[("tamarind", Some(runs(1, 0)))]).unwrap(),
        "A turn is running in tamarind. Closing stops it."
    );
    // The turns the page's own question named are not asked about twice; the rest is.
    assert_eq!(asks(&[("tamarind", Some(words::untold(runs(2, 0))))]), None);
    assert_eq!(
        asks(&[
            ("tamarind", Some(words::untold(runs(1, 1)))),
            ("walnut", Some(runs(1, 0)))
        ])
        .unwrap(),
        "Something is running in 2 projects. A terminal is open in tamarind.\n\
         A turn is running in walnut.\nClosing stops all of it."
    );
    // A page that does not answer may have a turn.
    assert!(asks(&[("tamarind", None)]).is_some());
}

#[test]
fn the_same_folders_open_again() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let [a, b, c] = ["a", "b", "c c"].map(at);
    // Two windows on one project are one folder, and the one in front is started last.
    let open = again::folders(
        [b.clone(), a.clone(), c.clone(), a.clone(), b.clone()],
        Some(b.clone()),
    );
    assert_eq!(open, [a.clone(), c.clone(), b.clone()]);
    assert!(again::folders([], None).is_empty());

    let program = script(folder.path(), "echo \"$KEY|$*\" >>\"$LOG\"");
    let env = [("KEY", "hazel".into()), ("LOG", at("log").into_os_string())]
        .map(|(name, value)| (name.into(), value));
    // The first of them listens (`one.rs`), so the others need not wait.
    let _socket = one::listen(folder.path(), |_| {}).unwrap();
    let started = |mode: Option<&str>| {
        let _ = std::fs::remove_file(at("log"));
        again::open(&program, &open, mode, &env, Some(folder.path()));
        let start = Instant::now();
        loop {
            let log = std::fs::read_to_string(at("log")).unwrap_or_default();
            if log.lines().count() == 3 {
                let mut lines: Vec<_> = log.lines().map(str::to_owned).collect();
                lines.sort();
                return lines;
            }
            assert!(start.elapsed() < LIMIT, "{log}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let lines = |more: &str| [&a, &b, &c].map(|f| format!("hazel|{}{more}", f.display()));
    assert_eq!(started(None), lines(""));
    assert_eq!(started(Some("plan")), lines(" --permission-mode plan"));
}
