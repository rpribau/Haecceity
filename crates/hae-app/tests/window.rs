//! DA2a with a real window, for a person or DA7's job to run: it opens on the screen for some
//! seconds, without the focus, and closes itself.
//! `cargo test -p hae-app --test window -- --ignored`
#![cfg(any(target_os = "macos", all(target_os = "linux", feature = "window")))]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Stands for the engine: logs every line, answers `initialize`, ends on `bye` or with its channel.
const ENGINE: &str = r#"#!/bin/sh
echo start $(date +%s) >>"$LOG"
while IFS= read -r line; do
  printf '%s\n' "$line" >>"$LOG"
  case $line in
  *initialize*) echo '{"id":1,"result":{"server":{"version":"VERSION"},"project":{"name":"tamarind"}}}' ;;
  *bye*) echo 'last words' >&2; break ;;
  esac
done
echo end $(date +%s) >>"$LOG"
"#;

/// Runs in the page, under its policy, as the page's own script would.
const PAGE: &str = r#"(async () => {
  // The page speaks for itself too (DA3): from here on it hears nothing, so only this script does.
  const fetch = window.fetch;
  window.fetch = () => new Promise(() => {});
  const say = (o) => window.ipc.postMessage('w' + JSON.stringify(o));
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const tried = async (f) => { try { await f(); return 'open'; } catch { return 'refused'; } };
  const begin = async () => {
    say({ id: 1, method: 'initialize' });
    const answer = await fetch('/rx');
    return answer.status + ((await answer.text()).includes('tamarind') ? ' hello' : ' ?');
  };
  if (!sessionStorage.again) for (const to of ['OTHER/opened', 'file:///etc/passwd', 'hae://app/?second']) window.open(to);
  if (sessionStorage.again) return say({ last: await begin() });
  const out = { hello: await begin(), secure: isSecureContext, clipboard: !!navigator.clipboard };
  out.light = localStorage['hae.theme'] === 'light' && matchMedia('(prefers-color-scheme: light)').matches;
  out.fetch = await tried(() => fetch('OTHER/fetch'));
  out.eval = await tried(() => eval('1'));
  out.running = (await fetch('/start', { method: 'POST' })).status;
  out.file = (await fetch('/BUILD.json')).status;
  location.href = 'OTHER/navigate';
  await sleep(500);
  out.here = location.href;
  say({ bye: 1 });
  let end;
  do end = await fetch('/rx'); while (end.status === 200);
  out.end = end.status + ' ' + (await end.text());
  out.started = (await fetch('/start', { method: 'POST' })).status;
  out.again = await begin();
  say(out);
  sessionStorage.again = 1;
  location.reload();
})()"#;

#[test]
#[ignore = "opens a window"]
fn the_page_talks_to_its_engine_and_never_leaves_the_app() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let run = |path: &Path, text: &str| {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // The window takes the `hae` beside it.
    std::fs::copy(env!("CARGO_BIN_EXE_hae-app"), at("hae-app")).unwrap();
    run(&at("hae"), &ENGINE.replace("VERSION", hae_app::VERSION));
    run(
        &at("opener"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >>\"$LOG.opened\"\n",
    );
    // macOS checks a new program at its first start, for seconds: not in the time that counts.
    let first = ["hae", "opener", "hae-app"].map(|name| {
        let mut command = Command::new(at(name));
        command.arg("--version").env("LOG", "/dev/null");
        std::thread::spawn(move || command.stdin(Stdio::null()).output().unwrap())
    });
    for started in first {
        started.join().unwrap();
    }
    hae_app::settings::keep_theme(
        &at("home/.local/state/hae"),
        hae_app::settings::Theme::Light,
    )
    .unwrap();
    // A server nobody may reach.
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let address = format!("http://{}", other.local_addr().unwrap());

    let mut window = Command::new(at("hae-app"))
        .arg(folder.path())
        .env("HOME", at("home"))
        .env("LOG", at("log"))
        .env("HAE_TEST_OPENER", at("opener"))
        .env("HAE_TEST_PAGE_SCRIPT", PAGE.replace("OTHER", &address))
        .env("HAE_APP_MEASURE", "1")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let log = || std::fs::read_to_string(at("log")).unwrap_or_default();
    let until = |done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() && start.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    until(&|| log().contains("\"last\""));
    // Its engine sees the window die and ends.
    window.kill().unwrap();
    window.wait().unwrap();
    until(&|| log().matches("\nend").count() >= 3);

    let log = log();
    println!("{log}");
    let out: Value = log
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .find(|v: &Value| v.get("again").is_some())
        .unwrap_or_else(|| panic!("no report: {log}"));
    for (key, value) in [
        ("hello", "200 hello"),
        ("fetch", "refused"),
        ("eval", "refused"),
        ("here", "hae://app/"),
        ("end", r#"410 {"end":"stopped","detail":"last words"}"#),
        ("again", "200 hello"),
    ] {
        assert_eq!(out[key], value, "{key}: {out}");
    }
    for key in ["secure", "clipboard", "light"] {
        assert_eq!(out[key], true, "{key}: {out}");
    }
    assert_eq!(out["running"], 409, "{out}");
    assert_eq!(out["file"], 404, "{out}");
    assert_eq!(out["started"], 204, "{out}");
    // Loaded again, the page got an engine of its own, and the one before it ended first.
    assert!(log.contains(r#"{"last":"200 hello"}"#), "{log}");
    assert_eq!(log.matches("start").count(), 3 + 1, "{log}");
    assert_eq!(log.matches("\nend").count(), 3, "{log}");
    assert!(
        other.accept().is_err(),
        "something reached the other server"
    );
    let opened = std::fs::read_to_string(at("log.opened")).unwrap();
    assert_eq!(opened, format!("{address}/opened\n"));
}

/// Stands for the engine of the test below: says its folder and the shell's word, answers `initialize`.
const NAMED: &str = r#"#!/bin/sh
echo "start ${PWD##*/} $FROM_THE_SHELL" >>"$LOG"
while IFS= read -r line; do
  case $line in
  *initialize*) echo '{"id":1,"result":{"server":{"version":"VERSION"},"project":{"name":"'"${PWD##*/}"'"}}}' ;;
  *shell*) echo "header ${PWD##*/} $line" >>"$LOG" ;;
  esac
done
echo "end ${PWD##*/}" >>"$LOG"
"#;

/// A page with a turn running.
const BUSY: &str = r#"(async () => {
  // The page speaks for itself too (DA3): from here on it hears nothing, so only this script does.
  const fetch = window.fetch;
  window.fetch = () => new Promise(() => {});
  // Its last answer may still be in work (a slow machine), and it then says that nothing runs: only this script is
  // heard. `window.ipc` is frozen; what it calls is not.
  const ipc = window.webkit.messageHandlers.ipc;
  const say = ipc.postMessage.bind(ipc);
  ipc.postMessage = () => {};
  say('w{"id":1,"method":"initialize"}');
  const answer = await fetch('/rx');
  say('w' + JSON.stringify({ shell: answer.headers.get('x-hae-shell') }));
  say('s{"turns":1,"terminals":0,"waiting":false}');
})()"#;

/// Choosing in the folder picker is a person's test: here it is only cancelled.
#[test]
#[ignore = "opens windows"]
fn the_icon_opens_the_last_project_and_one_question_names_them_all() {
    use std::io::{BufRead, Write};
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let run = |path: &Path, text: &str| {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    std::fs::copy(env!("CARGO_BIN_EXE_hae-app"), at("hae-app")).unwrap();
    run(&at("hae"), &NAMED.replace("VERSION", hae_app::VERSION));
    run(
        &at("shell"),
        "#!/bin/sh\nexport FROM_THE_SHELL=hazel\n[ -z \"$MUTE\" ] || exit 1\nexec /bin/sh -c \"$4\"\n",
    );
    for name in ["tamarind", "walnut", "h"] {
        std::fs::create_dir(at(name)).unwrap();
    }
    let real = |name: &str| at(name).canonicalize().unwrap();
    let state = at("h/.local/state/hae");
    hae_app::settings::keep_folder(&state, &real("walnut")).unwrap();
    hae_app::settings::keep_folder(&state, &real("tamarind")).unwrap();
    // The first start of a new program, for which macOS takes seconds.
    std::thread::scope(|all| {
        for name in ["hae-app", "hae", "shell"] {
            let mut command = Command::new(at(name));
            command
                .arg("--version")
                .env("LOG", "/dev/null")
                .stdin(Stdio::null());
            all.spawn(move || command.output().unwrap());
        }
    });
    let command = |mute: &str| {
        let mut command = Command::new(at("hae-app"));
        command
            .env("HOME", at("h"))
            .env("SHELL", at("shell"))
            .env("MUTE", mute)
            .env("LOG", at("log"))
            .env("HAE_TEST_PAGE_SCRIPT", BUSY)
            .env("HAE_TEST_MENU", "1")
            .env("HAE_APP_MEASURE", "1")
            .stderr(Stdio::piped());
        command
    };
    let log = || std::fs::read_to_string(at("log")).unwrap_or_default();
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(40),
                "{what}: {}",
                log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    /// Never leaves a window on the screen.
    struct Window(std::process::Child);
    impl Drop for Window {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let open = |mute: &str| {
        let mut window = Window(command(mute).stdin(Stdio::piped()).spawn().unwrap());
        let (said, lines) = std::sync::mpsc::channel();
        let stderr = window.0.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                println!("{line}");
                if let Some(asked) = line.strip_prefix("hae-app: asks ") {
                    let _ = said.send(asked.to_owned());
                }
            }
        });
        let menu = window.0.stdin.take().unwrap();
        (window, menu, lines)
    };

    // From the icon: the last project, with what the shell says.
    let (mut window, mut menu, asks) = open("");
    let mut choose = |id: &str| writeln!(menu, "{id}").unwrap();
    let asked = || {
        asks.recv_timeout(Duration::from_secs(20))
            .expect("a question")
    };
    until("the last project", &|| log().contains("header tamarind"));
    assert!(log().contains("start tamarind hazel"), "{}", log());
    assert!(
        log().contains(r#"header tamarind {"shell":null}"#),
        "{}",
        log()
    );

    // Another start gives its folder and ends; the same project gets no second window.
    for name in ["tamarind", "walnut", "walnut"] {
        let mut other = command("");
        other.arg(real(name)).stdin(Stdio::null());
        let mut other = Window(other.spawn().unwrap());
        let start = Instant::now();
        let ended = loop {
            match other.0.try_wait().unwrap() {
                None if start.elapsed() < Duration::from_secs(30) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                ended => break ended.and_then(|status| status.code()),
            }
        };
        assert_eq!(ended, Some(0), "it opened a window of its own");
        until(name, &|| log().contains(&format!("header {name}")));
    }
    assert_eq!(log().matches("start").count(), 2, "{}", log());
    // New Window: one more on the project in front, and Open Recent goes to the one there is.
    choose("new");
    until("a second window", &|| {
        log().matches("header walnut").count() == 2
    });
    choose(&format!("recent:{}", real("tamarind").display()));
    let recent = hae_app::settings::folders(&state);
    assert_eq!(recent, [real("walnut"), real("tamarind")]);

    // Enter and Esc keep every window; what runs is named once a project.
    let all = "Something is running in 2 projects. A turn is running in tamarind. \
               2 turns are running in walnut. Closing stops all of it.";
    for key in ["test esc", "test enter", "test esc"] {
        choose("quit");
        assert_eq!(asked(), all);
        // The sheet comes with an animation.
        std::thread::sleep(Duration::from_millis(800));
        choose(key);
        std::thread::sleep(Duration::from_millis(800));
    }
    choose("reload");
    assert_eq!(asked(), "A turn is running in walnut. Reloading stops it.");
    std::thread::sleep(Duration::from_millis(800));
    choose("test esc");
    std::thread::sleep(Duration::from_millis(800));
    assert!(window.0.try_wait().unwrap().is_none());
    assert!(!log().contains("end"), "{}", log());

    // Stop and close: this window's engine ends, the other one on the project goes on.
    choose("test close");
    assert_eq!(asked(), "A turn is running in walnut. Closing stops it.");
    std::thread::sleep(Duration::from_millis(800));
    choose("test stop");
    until("one end", &|| log().contains("end walnut"));
    choose("quit");
    assert_eq!(asked(), all.replace("2 turns are", "A turn is"));
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(log().matches("end ").count(), 1, "{}", log());
    choose("test stop");
    // The app waits for its engines.
    let start = Instant::now();
    let status = loop {
        if let Some(status) = window.0.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "it goes on");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
    assert_eq!(log().matches("end ").count(), 3, "{}", log());
    assert!(!state.join("app/open").exists());
    assert!(hae_app::settings::size(&state).is_some());

    // A shell that does not answer: the project opens, and the page is told.
    std::fs::remove_file(at("log")).unwrap();
    let (window, _menu, _asks) = open("1");
    until("the last project again", &|| {
        log().contains("header walnut")
    });
    assert!(
        log().contains(r#"header walnut {"shell":"unread"}"#),
        "{}",
        log()
    );
    assert!(log().contains("start walnut \n"), "{}", log());
    drop(window);

    // The first time there is no project: the folder picker, and without a folder the app ends.
    std::fs::remove_dir_all(&state).unwrap();
    let (mut window, mut menu, _asks) = open("");
    let start = Instant::now();
    while window.0.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(30), "it goes on");
        std::thread::sleep(Duration::from_millis(500));
        let _ = writeln!(menu, "test stop");
    }
    assert!(
        start.elapsed() > Duration::from_millis(500),
        "it ended by itself"
    );
    assert_eq!(log().matches("start").count(), 1, "{}", log());
}
