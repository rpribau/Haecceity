//! DA2a with a real window, for a person or DA7's job to run: it opens on the screen for some
//! seconds, without the focus, and closes itself.
//! `cargo test -p hae-app --test window -- --ignored`
#![cfg(any(target_os = "macos", all(target_os = "linux", feature = "window")))]

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Stands for the engine: logs every line, answers `initialize`, ends on `bye` or with its channel.
const ENGINE: &str = r#"#!/bin/sh
echo start $(date +%s) >>"$LOG"
while IFS= read -r whole; do
  n=${whole%%	*} line=${whole#*	}
  printf '%s\n' "$line" >>"$LOG"
  case $line in
  *initialize*) printf '%s\t{"id":1,"result":{"project":{"name":"tamarind"}}}\n' "$n" ;;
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
  const say = (o) => window.ipc.postMessage('w-\t' + JSON.stringify(o));
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const tried = async (f) => { try { await f(); return 'open'; } catch { return 'refused'; } };
  const begin = async () => {
    say({ id: 1, method: 'initialize' });
    const answer = await fetch('/rx');
    const text = await answer.text();
    return answer.status + (text.startsWith('-\t') && text.includes('tamarind') ? ' hello' : ' ?');
  };
  if (!sessionStorage.again) for (const to of ['OTHER/opened', 'file:///etc/passwd', 'hae://app/?second']) window.open(to);
  if (sessionStorage.again) return say({ last: await begin() });
  const out = { hello: await begin(), secure: isSecureContext, clipboard: !!navigator.clipboard };
  out.light = localStorage['hae.theme'] === 'light' && matchMedia('(prefers-color-scheme: light)').matches;
  out.fetch = await tried(() => fetch('OTHER/fetch'));
  out.eval = await tried(() => eval('1'));
  out.places = window.haePlaces;
  out.running = (await fetch('/start?p=-', { method: 'POST' })).status;
  out.folder = (await fetch('/start?p=/tmp', { method: 'POST' })).status;
  out.file = (await fetch('/BUILD.json')).status;
  location.href = 'OTHER/navigate';
  await sleep(500);
  out.here = location.href;
  say({ bye: 1 });
  do out.end = await (await fetch('/rx')).text(); while (!out.end.startsWith('!'));
  out.started = (await fetch('/start?p=-', { method: 'POST' })).status;
  out.again = await begin();
  say(out);
  sessionStorage.again = 1;
  location.reload();
})()"#;

/// Kills this window after 60 seconds, whatever becomes of the test.
fn watchdog(window: &std::process::Child) -> std::process::Child {
    Command::new("/bin/sh")
        .args(["-c", "sleep 60; kill -9 \"$1\"", "sh"])
        .arg(window.id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
#[ignore = "opens a window"]
fn the_page_talks_to_its_engine_and_never_leaves_the_app() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let run = |path: &Path, text: &str| {
        hae_testkit::write_program(path, text).unwrap();
    };
    // The window takes the `hae` beside it.
    hae_testkit::copy_program(env!("CARGO_BIN_EXE_hae-app"), at("hae-app")).unwrap();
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
        .arg(at("home"))
        .env("HOME", at("home"))
        .env("LOG", at("log"))
        .env("HAE_TEST_OPENER", at("opener"))
        .env("HAE_TEST_PAGE_SCRIPT", PAGE.replace("OTHER", &address))
        .env("HAE_APP_MEASURE", "1")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let mut watchdog = watchdog(&window);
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
    let _ = watchdog.kill();
    let _ = watchdog.wait();
    until(&|| log().matches("\nend").count() >= 2);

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
        (
            "end",
            "!\t{\"place\":\"-\",\"end\":\"stopped\",\"detail\":\"last words\"}\n",
        ),
        ("again", "200 hello"),
    ] {
        assert_eq!(out[key], value, "{key}: {out}");
    }
    for key in ["secure", "clipboard", "light", "places"] {
        assert_eq!(out[key], true, "{key}: {out}");
    }
    assert_eq!(out["running"], 409, "{out}");
    assert_eq!(out["folder"], 400, "{out}");
    assert_eq!(out["file"], 404, "{out}");
    assert_eq!(out["started"], 204, "{out}");
    // Loaded again, the page found the engine as it was: what runs goes on.
    assert!(log.contains(r#"{"last":"200 hello"}"#), "{log}");
    assert_eq!(log.matches("start 1").count(), 2, "{log}");
    assert_eq!(log.matches("\nend").count(), 2, "{log}");
    assert!(
        other.accept().is_err(),
        "something reached the other server"
    );
    let opened = std::fs::read_to_string(at("log.opened")).unwrap();
    assert_eq!(opened, format!("{address}/opened\n"));
}

/// Stands for the engines of the test below: says how it starts, the shell's word and what a page calls a turn.
/// It tells the script's hello from the real page's, which may be sent before the script takes over.
const NAMED: &str = r#"#!/bin/sh
[ "$1" = --version ] && exit
case "$*" in *--no-project*) me=home ;; *) me=${PWD##*/} ;; esac
echo "start $me $FROM_THE_SHELL" >>"$LOG"
printf '!\tbusy\n'
while IFS= read -r whole; do
  n=${whole%%	*} line=${whole#*	}
  case $line in
  *'"id":"script"'*) printf '%s\t{"id":"script","result":{}}\n' "$n" ;;
  *initialize*) printf '%s\t{"id":1,"result":{}}\n' "$n" ;;
  *shell*) echo "header $me $line" >>"$LOG" ;;
  '') echo "left $me" >>"$LOG" ;;
  esac
done
echo "end $me" >>"$LOG"
"#;

/// A page that does what it is told: it goes where the window says, has a turn there, and writes down every word.
const BUSY: &str = r#"(async () => {
  // The page speaks for itself too (DA3): from here on it hears nothing, so only this script does.
  const fetch = window.fetch;
  window.fetch = () => new Promise(() => {});
  // Its last answer may still be in work (a slow machine), and it then says that nothing runs: only this script is
  // heard. `window.ipc` is frozen; what it calls is not.
  const ipc = window.webkit.messageHandlers.ipc;
  const say = ipc.postMessage.bind(ipc);
  ipc.postMessage = () => {};
  const at = [];
  const go = (place) => {
    if (at.includes(place)) return;
    at.push(place);
    say(`w${place}\t{"id":"script","method":"initialize"}`);
    say('s' + JSON.stringify({ turns: 1, terminals: 0, waiting: false, places: at }));
    say('ochat-' + place);
  };
  go('-');
  for (;;) {
    const answer = await fetch('/rx');
    const shell = answer.headers.get('x-hae-shell');
    for (const line of (await answer.text()).split('\n').filter(Boolean)) {
      const [from, text] = line.split('\t');
      // The reply to the page's own hello is not counted: it comes or not by how fast the page starts.
      if (from !== '!') {
        if (text.includes('"script"')) say(`w${from}\t` + JSON.stringify({ shell }));
      } else {
        const word = JSON.parse(text);
        say('w-\t' + JSON.stringify({ shell: 'word', word }));
        if (word.go) go(word.go);
      }
    }
  }
})()"#;

/// Choosing in the folder picker is a person's test: here it is only asked for and cancelled.
#[test]
#[ignore = "opens windows"]
fn the_icon_opens_a_chat_with_no_folder_and_the_windows_share_their_engines() {
    use std::io::{BufRead, Write};
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let run = |path: &Path, text: &str| {
        hae_testkit::write_program(path, text).unwrap();
    };
    hae_testkit::copy_program(env!("CARGO_BIN_EXE_hae-app"), at("hae-app")).unwrap();
    run(&at("hae"), NAMED);
    run(
        &at("shell"),
        "#!/bin/sh\nexport FROM_THE_SHELL=hazel\n[ -z \"$MUTE\" ] || exit 1\nexec /bin/sh -c \"$4\"\n",
    );
    for name in ["tamarind", "walnut", "h"] {
        std::fs::create_dir(at(name)).unwrap();
    }
    let real = |name: &str| at(name).canonicalize().unwrap();
    let state = at("h/.local/state/hae");
    // Who updates had the app open on a project: it is on the list, and nothing opens it.
    hae_app::settings::keep_folder(&state, &real("walnut")).unwrap();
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
        for name in [
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
        ] {
            command.env_remove(name);
        }
        command
    };
    let log = || std::fs::read_to_string(at("log")).unwrap_or_default();
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{what}: {}",
                log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    /// Never leaves a window on the screen.
    struct Window(std::process::Child, std::process::Child);
    impl Drop for Window {
        fn drop(&mut self) {
            for child in [&mut self.0, &mut self.1] {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    let watched = |child: std::process::Child| {
        let dog = watchdog(&child);
        Window(child, dog)
    };
    let open = |mute: &str| {
        let mut window = watched(command(mute).stdin(Stdio::piped()).spawn().unwrap());
        let (said, lines) = std::sync::mpsc::channel();
        let stderr = window.0.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                println!("{line}");
                if let Some(line) = line.strip_prefix("hae-app: ")
                    && (line.starts_with("asks ") || line.starts_with("picks "))
                {
                    let _ = said.send(line.to_owned());
                }
            }
        });
        let menu = window.0.stdin.take().unwrap();
        (window, menu, lines)
    };

    // From the icon: no picker and no last folder, a chat with no folder, with what the shell says.
    let (mut window, mut menu, asks) = open("");
    let mut choose = |id: &str| writeln!(menu, "{id}").unwrap();
    let asked = || asks.recv_timeout(Duration::from_secs(20)).expect("a word");
    until("the chat with no folder", &|| log().contains("header home"));
    assert!(log().contains("start home hazel"), "{}", log());
    assert!(log().contains(r#"header home {"shell":null}"#), "{}", log());
    assert_eq!(log().matches("start").count(), 1, "{}", log());
    assert!(asks.try_recv().is_err(), "a picker, or a question");

    // Another start gives its folder and ends: a project of the list, in the window that is open.
    let start_in = |name: &str| {
        let mut other = command("");
        other.arg(real(name)).stdin(Stdio::null());
        let mut other = watched(other.spawn().unwrap());
        until("its end", &|| log().contains("start"));
        let start = Instant::now();
        let ended = loop {
            match other.0.try_wait().unwrap() {
                None if start.elapsed() < Duration::from_secs(20) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                ended => break ended.and_then(|status| status.code()),
            }
        };
        assert_eq!(ended, Some(0), "it opened a window of its own");
    };
    start_in("tamarind");
    until("the project", &|| log().contains("header tamarind"));
    let list = hae_config::projects::list(&state).unwrap();
    let paths: Vec<_> = list.iter().map(|p| p.path.clone()).collect();
    assert_eq!(paths, [real("tamarind"), real("walnut")]);
    // The home is a chat with no folder.
    start_in("h");
    until("the home", &|| log().contains(r#""word":{"go":"-"}"#));
    let recent = hae_app::settings::folders(&state);
    assert_eq!(recent, [real("tamarind"), real("walnut")]);

    // New Window: a second view of the same engines, and each is told the chat of the other.
    choose("new");
    until("a second window", &|| {
        log().matches(r#"header home {"shell":null}"#).count() == 2
    });
    until("the chat of the other", &|| {
        log().contains(r#""word":{"elsewhere":["chat--"]}"#)
    });
    choose(&format!("recent:{}", real("tamarind").display()));
    until("the project there too", &|| {
        log().matches(r#"header tamarind {"shell":null}"#).count() == 2
    });
    assert_eq!(log().matches("start").count(), 2, "{}", log());

    // Loaded again, a page leaves its engines as they were.
    choose("reload");
    until("the page again", &|| log().contains("left home"));
    until("its hello", &|| {
        log().matches(r#"header home {"shell":null}"#).count() == 3
    });
    assert!(!log().contains("end "), "{}", log());

    // The system's picker, asked for by the menu, on the window in front.
    choose("open");
    assert_eq!(asked(), "picks a folder");
    if cfg!(target_os = "macos") {
        std::thread::sleep(Duration::from_millis(800));
        choose("test cancel");
        std::thread::sleep(Duration::from_millis(800));
    } else {
        choose("test stop");
    }

    // Every window counts the same turns: they are joined, and Esc and Enter keep the windows.
    let all = "asks Something is running in tamarind and in a chat with no folder. Closing stops all of it.";
    for key in ["test esc", "test enter"] {
        choose("quit");
        assert_eq!(asked(), all);
        // The sheet comes with an animation.
        std::thread::sleep(Duration::from_millis(800));
        choose(key);
        std::thread::sleep(Duration::from_millis(800));
    }
    assert!(window.0.try_wait().unwrap().is_none());
    // One that is not the last closes without a question and stops nothing.
    let left = log().matches("left home").count();
    choose("test close");
    until("one window less", &|| {
        log().matches("left home").count() > left
    });
    assert!(!log().contains("end "), "{}", log());
    // The last one asks, and the app waits for its engines.
    choose("test close");
    assert_eq!(asked(), all);
    std::thread::sleep(Duration::from_millis(800));
    choose("test stop");
    let start = Instant::now();
    let status = loop {
        if let Some(status) = window.0.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "it goes on");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
    assert_eq!(log().matches("end ").count(), 2, "{}", log());
    assert!(!state.join("app/open").exists());
    assert!(hae_app::settings::size(&state).is_some());

    // A shell that does not answer: the chat opens, and the page is told.
    std::fs::remove_file(at("log")).unwrap();
    let (window, _menu, _asks) = open("1");
    until("the chat again", &|| log().contains("header home"));
    assert!(
        log().contains(r#"header home {"shell":"unread"}"#),
        "{}",
        log()
    );
    assert!(log().contains("start home \n"), "{}", log());
    drop(window);
}
