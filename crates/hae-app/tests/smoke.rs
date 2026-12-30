//! DA7: the desktop app whole, for a person or the CI's job to run: the real window with the real page and the
//! real `hae` (built beside it) opens, paints, streams an answer, opens a chat and a terminal and closes; and
//! a click of the mouse approves a project's server, a script's does not (DA3). The model is
//! a script on this machine. Each opens a window for some seconds, without the focus, and closes it.
//! `cargo build -p hae && cargo test -p hae-app --test smoke -- --ignored`
#![cfg(any(target_os = "macos", all(target_os = "linux", feature = "window")))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const DRIVE: &str = include_str!("../../../scripts/measure-app/page.js");

const STEPS: &str = r#"drive.run(async () => {
  const { say, until, transcript, one } = drive;
  await drive.start();
  await drive.send('Tell me about the tamarind');
  const lengths = new Set();
  // Every change the page makes, not what a late timer happens to find.
  const watch = new MutationObserver(() => {
    if (transcript().includes('The walnut')) lengths.add(transcript().length);
  });
  watch.observe(document.body, { subtree: true, childList: true, characterData: true });
  await until('the whole answer', () => transcript().includes('the last hazel') && !drive.working());
  watch.disconnect();
  const code = one('main.transcript pre code')?.textContent.trim();
  say({ k: 'answer', pieces: lengths.size, code, cells: document.querySelectorAll('main.transcript td').length });
  one('button[aria-label="New chat in project"]').click();
  await until('an empty chat', () => !one('article.turn') && one('textarea[aria-label="Message"]'));
  await drive.open('tamarind');
  await until('the chat again', () => transcript().includes('the last hazel'));
  say({ k: 'opened' });
  // The terminal's document is a frame of the app's own address: it loads, hears the page and answers.
  const said = {}, origins = new Set();
  addEventListener('message', (e) => {
    if (e.source !== one('iframe.tm-frame')?.contentWindow || !e.data?.type) return;
    origins.add(e.origin);
    said[e.data.type] = (said[e.data.type] ?? 0) + (e.data.bytes ?? 1);
  });
  await drive.send('/terminal');
  (await until('the question', () => [...document.querySelectorAll('[role=dialog] button')].find((b) => b.textContent === 'Open terminal'))).click();
  await until('what the shell printed, drawn', () => said.ready && said.drawn);
  const frame = one('iframe.tm-frame').contentWindow;
  // What a frame says to the window is not the page's word.
  const ipc = frame.webkit?.messageHandlers?.ipc;
  ipc?.postMessage('tlight');
  await drive.sleep(300);
  say({ k: 'terminal', origins: [...origins], ipc: !!ipc, light: matchMedia('(prefers-color-scheme: light)').matches });
  one('.tm-tab .tm-x').click();
  await until('no terminal', () => !one('iframe.tm-frame'));
  // The page tells the window that nothing runs: closing asks nothing.
  await drive.sleep(300);
  say({ k: 'closed' });
});"#;

#[cfg(target_os = "macos")]
const NAME: &str = r#"drive.run(async () => {
  await drive.start();
  const name = await drive.until('the name', () => drive.one('.sb-title .sb-name > span'));
  drive.say({ k: 'name', name: name.textContent });
});"#;

const ANSWER: &str = "The walnut **falls** far from `the tree`.\n\n- one\n- two\n\n\
                      ```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nAnd so ends the last hazel";

/// The model: the same answer to every prompt, in pieces 150 ms apart: a page draws once a frame, and a loaded
/// runner that draws in software has frames far apart.
fn model() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // A connection that breaks is the client's to report.
            std::thread::spawn(move || drop(reply(stream)));
        }
    });
    address
}

fn reply(mut stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let (mut head, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        let line = line.to_lowercase();
        if let Some(n) = line.strip_prefix("content-length:") {
            length = n.trim().parse().unwrap_or(0);
        }
        head.push_str(&line);
    }
    reader.read_exact(&mut vec![0; length])?;
    if !head.starts_with("post /chat/completions") {
        return stream
            .write_all(b"HTTP/1.1 404 No\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
    }
    stream.write_all(
        b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
    )?;
    let mut send = |delta: Value, finish: Value| {
        let piece = json!({"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
        stream.write_all(format!("data: {piece}\n\n").as_bytes())
    };
    for piece in ANSWER.as_bytes().chunks(4) {
        send(
            json!({"content": String::from_utf8_lossy(piece)}),
            Value::Null,
        )?;
        std::thread::sleep(Duration::from_millis(150));
    }
    send(json!({}), json!("stop"))?;
    stream.write_all(b"data: [DONE]\n\n")
}

/// Never leaves a window on the screen: it goes with the test, and after 90 seconds in any case.
struct Window(Child, Child);

impl Window {
    fn watch(window: Child) -> Self {
        let watchdog = Command::new("/bin/sh")
            .args(["-c", "sleep 90; kill -9 \"$1\"", "sh"])
            .arg(window.id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self(window, watchdog)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        for child in [&mut self.0, &mut self.1] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        // The entry's own kind: a link is not followed.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            files(&entry.path(), found);
        } else {
            found.push(entry.path());
        }
    }
}

/// The app on a project, with `steps` in its page, and the HOME it has.
struct App {
    window: Window,
    lines: Receiver<Value>,
    painted: bool,
    /// The reports read so far, in order, for a failure to say.
    seen: Vec<String>,
    /// Keeps the page from being frozen behind a locked screen.
    wakes: bool,
    home: PathBuf,
    _folder: tempfile::TempDir,
}

impl App {
    fn open(steps: &str, project_config: &Value) -> App {
        Self::start(steps, project_config, false)
    }

    /// `icon`: started as from its icon, with the project on the list of whoever used the version before.
    fn start(steps: &str, project_config: &Value, icon: bool) -> App {
        let built = Path::new(env!("CARGO_BIN_EXE_hae-app"));
        let engine = built.with_file_name("hae");
        assert!(engine.is_file(), "no {engine:?}: run `cargo build -p hae`");
        // macOS checks a new program at its first start, for seconds.
        for program in [built, &engine] {
            let first = Command::new(program).arg("--version").output().unwrap();
            assert!(first.status.success(), "{program:?}: {first:?}");
        }
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("home");
        let project = folder.path().join("project");
        std::fs::create_dir_all(project.join(".git")).unwrap();
        std::fs::write(project.join("hae.jsonc"), project_config.to_string()).unwrap();
        // The web engine's first-use notice was seen.
        let web = home.join(".local/share/hae/web");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("notice-shown"), "").unwrap();
        let config = json!({
            "provider": {"base_url": model(), "api_key": "test-key", "requests_per_minute": 0, "max_retries": 0},
            "knowledge": {"model": {"mode": "off"}},
        });
        let mut command = Command::new(built);
        if icon {
            hae_app::settings::keep_folder(&home.join(".local/state/hae"), &project).unwrap();
        } else {
            command.arg(&project);
        }
        let mut window = Window::watch(
            command
                .env("HOME", &home)
                .env("XDG_CONFIG_HOME", home.join(".config"))
                .env("XDG_DATA_HOME", home.join(".local/share"))
                .env("XDG_STATE_HOME", home.join(".local/state"))
                .env("XDG_CACHE_HOME", home.join(".cache"))
                .env("SHELL", "/bin/sh")
                .env("HAE_CONFIG_CONTENT", config.to_string())
                .env("HAE_APP_MEASURE", "1")
                .env("HAE_TEST_MENU", "1")
                .env("HAE_TEST_PAGE_SCRIPT", format!("{DRIVE}\n{steps}"))
                .stdin(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let (said, lines) = channel();
        let stderr = window.0.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                println!("{line}");
                if let Some(what) = line
                    .strip_prefix("hae-app: painted ")
                    .or(line.strip_prefix("hae-app: bar "))
                {
                    let _ = said.send(serde_json::from_str::<Value>(what).unwrap());
                }
            }
        });
        App {
            window,
            lines,
            painted: false,
            seen: Vec::new(),
            wakes: icon,
            home,
            _folder: folder,
        }
    }

    /// The page's next report of this kind.
    fn next(&mut self, kind: &str) -> Value {
        loop {
            let start = Instant::now();
            let what = loop {
                match self.lines.recv_timeout(Duration::from_secs(1)) {
                    Ok(what) => break what,
                    Err(e) => assert!(
                        start.elapsed() < Duration::from_secs(60),
                        "{kind}: {e}; saw {:?}",
                        self.seen
                    ),
                }
                // Not in every test: WebKit takes it for a person's gesture.
                if self.wakes {
                    self.menu("test wake");
                }
            };
            assert_ne!(what["k"], "failed", "{what}");
            // The time of the first paint is a bare number.
            self.painted |= what.is_number();
            let mark = what["k"].as_str().unwrap_or("first paint");
            self.seen.push(mark.to_owned());
            if what["k"] == kind {
                return what;
            }
        }
    }

    /// Chooses in the menu, or does what `test_menu` of `window.rs` knows.
    fn menu(&mut self, item: &str) {
        writeln!(self.window.0.stdin.as_mut().unwrap(), "{item}").unwrap();
    }
}

#[test]
#[ignore = "opens a window; needs `cargo build -p hae` first"]
fn the_app_opens_paints_streams_opens_a_chat_and_closes() {
    let mut app = App::open(STEPS, &json!({}));
    app.next("ready");
    let answer = app.next("answer");
    assert_eq!(answer["code"], "fn main() {}", "{answer}");
    assert_eq!(answer["cells"], 2, "{answer}");
    assert!(
        answer["pieces"].as_u64() > Some(3),
        "not streamed: {answer}"
    );
    app.next("opened");
    let terminal = app.next("terminal");
    // Linux gives a page's frame the origin of its scheme too, spelled the same.
    assert_eq!(terminal["origins"], json!(["hae://app"]), "{terminal}");
    // On Linux the window cannot tell which of our documents speaks [D16].
    if cfg!(target_os = "macos") {
        let state = app.home.join(".local/state/hae");
        let theme = hae_app::settings::theme(&state);
        assert_eq!(theme, hae_app::settings::Theme::System, "{terminal}");
    }
    app.next("closed");
    assert!(app.painted, "no first paint; saw {:?}", app.seen);

    // Quit: nothing runs, so nothing asks, and the engine has saved the chat when the app is gone.
    app.menu("quit");
    let start = Instant::now();
    let status = loop {
        if let Some(status) = app.window.0.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "it goes on");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
    let home = app.home.clone();
    let mut kept = Vec::new();
    files(&home, &mut kept);
    let (ours, others): (Vec<PathBuf>, Vec<PathBuf>) = kept.into_iter().partition(|path| {
        [
            ".local/share/hae",
            ".local/state/hae",
            ".config/hae",
            ".cache/hae",
        ]
        .iter()
        .any(|own| path.starts_with(home.join(own)))
    });
    let has = |path: &Path, word: &str| {
        let bytes = std::fs::read(path).unwrap_or_default();
        bytes.windows(word.len()).any(|w| w == word.as_bytes())
    };
    assert!(
        ours.iter().any(
            |path| path.starts_with(home.join(".local/share/hae/sessions"))
                && has(path, "the last hazel")
        ),
        "the chat is not saved: {ours:?}"
    );
    // S7: the webview keeps nothing on disk. (GTK may leave caches of fonts and shaders.)
    println!("left in HOME by others: {others:?}");
    for path in others {
        let name = path
            .strip_prefix(&home)
            .unwrap()
            .to_string_lossy()
            .to_lowercase();
        for word in [
            "webkit",
            "storage",
            "cookie",
            "hsts",
            "hae-app",
            "haecceity",
        ] {
            assert!(!name.contains(word), "the webview left {name}");
        }
        for word in ["tamarind", "hazel", "hae.t"] {
            assert!(!has(&path, word), "{name} has words of the page");
        }
    }
}

const ICON: &str = r#"drive.run(async () => {
  const { say, until, transcript, one } = drive;
  await drive.start();
  const rows = () => [...document.querySelectorAll('.sb-title .sb-name > span:first-child')].map((s) => s.textContent);
  await until('the project of before', () => rows().includes('project'));
  const seen = document.body.innerText;
  await drive.send('Tell me about the tamarind');
  await until('the whole answer', () => transcript().includes('the last hazel') && !drive.working());
  await until('its row', () => rows().includes('No folder'));
  say({ k: 'home', rows: rows(), seen, at: location.search });
  one('button[aria-label="New chat in project"]').click();
  await until('a chat of the project', () => !one('article.turn') && location.search.includes('place='));
  await drive.start();
  await drive.send('And the tamarind here');
  await until('its answer', () => transcript().includes('the last hazel') && !drive.working());
  // A page names no folder: whatever it asks, no engine starts there and nothing is added.
  const post = (text) => window.webkit.messageHandlers.ipc.postMessage(text);
  const other = 'OTHER';
  const hello = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { wire: 1, client: { name: 'x', version: '0' }, capabilities: {} } });
  for (const text of [`p${other}`, `pm${other}`, `pf${other}`, `o${other}`, `f${other}`, `w${other}\t${hello}`, `w../other\t${hello}`,
    's' + JSON.stringify({ turns: 0, terminals: 0, waiting: false, places: [other] })]) post(text);
  const start = (await fetch('/start?p=' + encodeURIComponent(other), { method: 'POST' })).status;
  await drive.sleep(1000);
  say({ k: 'project', at: location.search, start, rows: rows() });
});"#;

/// From the icon the app opens on a chat with no folder that works in the home, with the project of whoever updates on
/// the list; its first line starts the project's engine. And a page cannot make the window open a folder it names (S6).
#[test]
#[ignore = "opens a window; needs `cargo build -p hae` first"]
fn from_the_icon_a_chat_with_no_folder_and_no_folder_the_page_names() {
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir(other.path().join(".git")).unwrap();
    let path = other.path().canonicalize().unwrap();
    let steps = ICON.replace("OTHER", path.to_str().unwrap());
    let mut app = App::start(&steps, &json!({}), true);
    let home = app.next("home");
    assert_eq!(home["rows"], json!(["project", "No folder"]), "{home}");
    let project = app.next("project");
    assert_eq!(project["start"], 400, "{project}");
    assert_eq!(project["rows"], home["rows"], "{project}");
    assert_ne!(project["at"], home["at"], "{project}");
    let list = hae_config::projects::list(&app.home.join(".local/state/hae")).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    // Each chat worked where its place says.
    let mut kept = Vec::new();
    files(&app.home.join(".local/share/hae/sessions"), &mut kept);
    let texts: Vec<String> = (kept.iter())
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .filter(|text| text.contains("the last hazel"))
        .collect();
    assert_eq!(texts.len(), 2, "{kept:?}");
    assert!(
        !texts
            .iter()
            .any(|text| text.contains(path.to_str().unwrap()))
    );
}

#[cfg(target_os = "macos")]
const APPROVES: &str = r#"drive.run(async () => {
  const { say, until, sleep, one } = drive;
  // The window has no focus here, and behind a locked screen nothing is visible: the page is told what a person in front
  // of it would give. The click and what WebKit says of it are real.
  document.hasFocus = () => true;
  const locked = document.hidden;
  if (locked) {
    Object.defineProperty(document, 'visibilityState', { get: () => 'visible' });
    window.IntersectionObserver = class {
      constructor(seen) { this.seen = seen; }
      observe() { this.seen([{ isIntersecting: true }]); }
      disconnect() {}
    };
  }
  await drive.start();
  await drive.send('/trust');
  const row = () => [...document.querySelectorAll('button.item')].find((b) => b.textContent.includes('helper'));
  (await until('the item', row)).click();
  const session = () => [...document.querySelectorAll('article.detail button')].find((b) => b.textContent === 'Run in this session');
  await until('the end of the wait', () => session() && !session().disabled);
  const clicks = [];
  const active = () => navigator.userActivation?.isActive ?? null;
  document.addEventListener('click', (e) => clicks.push({ trusted: e.isTrusted, detail: e.detail, active: active() }), true);
  // What the test's own script brought is over: only the click counts.
  await until('no activation', () => !active());
  session().click();
  await sleep(1000);
  const script = row().textContent;
  const at = session().getBoundingClientRect();
  say({ k: 'click', x: at.x + at.width / 2, y: at.y + at.height / 2 });
  await until('the approval', () => row().textContent.includes('This session'));
  say({ k: 'approved', script, clicks, locked });
});"#;

/// The trust screen's rules for a click (UI.md §4.2) in WebKit: `isTrusted`, `detail` and
/// `navigator.userActivation` are there, so a person's click approves and a script's does not.
#[test]
#[cfg(target_os = "macos")]
#[ignore = "opens a window; needs `cargo build -p hae` first"]
fn a_click_of_the_mouse_approves_and_a_scripts_does_not() {
    let server = json!({"mcp": {"helper": {"type": "local", "command": ["/usr/bin/true"]}}});
    let mut app = App::open(APPROVES, &server);
    let at = app.next("click");
    app.menu(&format!("test click {} {}", at["x"], at["y"]));
    let done = app.next("approved");
    assert!(
        !done["script"].as_str().unwrap().contains("This session"),
        "{done}"
    );
    assert_eq!(
        done["clicks"],
        json!([
            {"trusted": false, "detail": 0, "active": false},
            {"trusted": true, "detail": 1, "active": true},
        ]),
        "{done}"
    );
}

/// UX1: the bar draws no text, and the window still has the app's name for the Dock, Mission Control and
/// screen readers: it holds more than one project. In the page a project's name heads its chats.
#[test]
#[cfg(target_os = "macos")]
#[ignore = "opens a window; needs `cargo build -p hae` first"]
fn the_bar_draws_no_title_and_the_window_keeps_it() {
    let mut app = App::open(NAME, &json!({}));
    assert_eq!(app.next("name")["name"], "project");
    app.menu("test bar");
    let bar = app.next("bar");
    assert_eq!(bar["title"], "Haecceity", "{bar}");
    assert_eq!(bar["drawn"], false, "{bar}");
    assert_eq!(bar["buttons"], 3, "{bar}");
}
