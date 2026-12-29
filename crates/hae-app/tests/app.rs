//! DA2a (DESKTOP-APP.md §3, §4.1): what the window lets through, without a window. The engine here is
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
use hae_app::{links, page, words};

const LIMIT: Duration = Duration::from_secs(60);

fn script(folder: &Path, body: &str) -> PathBuf {
    let path = folder.join("hae");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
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
    let folder = tempfile::tempdir().unwrap();
    let program = script(folder.path(), body);
    let (page, input) = channel();
    let (said, news) = channel();
    let (answer, answers) = channel();
    let lines = Arc::new(Channel::default());
    let served = lines.clone();
    std::thread::spawn(move || served.serve(|a| drop(answer.send(a))));
    let engine = Engine::start(&program, folder.path(), input, lines.clone(), move |n| {
        drop(said.send(n));
    })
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
    let headers: Vec<_> = page::headers().collect();
    let (_, policy) = &headers[0];
    assert!(policy.contains("default-src 'none'"), "{policy}");
    assert!(!policy.contains("ws:"), "{policy}");
    assert_eq!(headers.len(), 1 + hae_protocol::page::HEADERS.len());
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
    // Every line once and in order, never two answers in one frame.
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
fn the_page_says_three_things_and_nothing_else() {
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
    for bad in [
        "",
        "w{}\n{}",
        "tblue",
        "t",
        "s{}",
        "sx",
        r#"s{"turns":-1,"terminals":0,"waiting":false}"#,
        "rrun",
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
    // A folder's name is the disk's, not ours.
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
fn the_program_refuses_under_a_session_and_without_a_folder() {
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
    assert_eq!(run(&[], false).0, Some(2));
    assert_eq!(run(&["/nonexistent"], false).0, Some(2));
}
