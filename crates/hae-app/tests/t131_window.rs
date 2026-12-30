//! T131 (test-DA8): the security round of the desktop app, in the real window with the real page and the real
//! `hae` built beside it. Each test opens a window for some seconds, without the focus, and closes it; no link
//! ever reaches the person's browser (`HAE_TEST_OPENER` stands for it). No model is asked anything.
//! `cargo build -p hae && cargo test -p hae-app --test t131_window -- --ignored --test-threads=1`
#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const DRIVE: &str = include_str!("../../../scripts/measure-app/page.js");

/// What a person in front of the window would give the page: its focus, and behind a locked screen its
/// visibility and the end of the details (as `smoke.rs` does).
const IN_FRONT: &str = r#"
  document.hasFocus = () => true;
  if (document.hidden) {
    Object.defineProperty(document, 'visibilityState', { get: () => 'visible' });
    window.IntersectionObserver = class {
      constructor(seen) { this.seen = seen; }
      observe() { this.seen([{ isIntersecting: true }]); }
      disconnect() {}
    };
  }"#;

/// Rule 9 of the trust screen (`ui/src/dialogs/gesture.ts`, never tried in WebKit before): Enter or Space on an
/// approve button acts only when the focus came by Tab, and 250 ms after it came.
const KEYS: &str = r#"drive.run(async () => {
  const { say, until, sleep } = drive;
  IN_FRONT
  await drive.start();
  await drive.send('/trust');
  const row = () => [...document.querySelectorAll('button.item')].find((b) => b.textContent.includes('helper'));
  (await until('the item', row)).click();
  const session = () => [...document.querySelectorAll('article.detail button')].find((b) => b.textContent === 'Run in this session');
  await until('the end of the wait', () => session() && !session().disabled);
  const approved = () => row().textContent.includes('This session');
  const seen = [];
  for (const kind of ['keydown', 'keyup', 'click', 'focus'])
    document.addEventListener(kind, (e) => seen.push({ kind, key: e.key ?? null, trusted: e.isTrusted, detail: e.detail ?? null, on: e.target === session() }), true);
  const keys = () => seen.filter((e) => e.kind === 'keyup' && e.trusted).length;
  // After an approval the focus goes on to the next row (rule 11): that it came is in what was seen.
  const came = () => seen.some((e) => e.kind === 'focus' && e.on);
  const active = () => navigator.userActivation?.isActive ?? null;
  await until('no activation', () => !active());
  const press = async (step, list) => {
    const had = keys();
    say({ k: 'press', step, keys: list });
    await until(step, () => keys() >= had + list.filter((key) => key !== 'wait').length);
    await sleep(600);
  };
  // 1. The focus put there by a script, then a real Enter and a real Space.
  session().focus();
  await press('by a script', ['enter', 'space']);
  say({ k: 'by a script', approved: approved(), seen: seen.splice(0) });
  // The control before it in the order of Tab.
  const order = () => [...document.querySelectorAll('button, a[href], input, textarea, select, summary, [tabindex]')]
    .filter((e) => e.tabIndex >= 0 && !e.disabled && e.getClientRects().length > 0);
  const before = () => order()[order().indexOf(session()) - 1];
  // 2. Tab, and Enter at once.
  before().focus();
  await press('too soon', ['tab', 'enter']);
  say({ k: 'too soon', reached: came(), approved: approved(), seen: seen.splice(0) });
  // 3. Tab, a wait, then Enter.
  before().focus();
  await press('in time', ['tab', 'wait', 'enter']);
  say({ k: 'in time', reached: came(), approved: approved(), seen: seen.splice(0) });
});"#;

/// What a script of the page does without a click: a new window and a link of its own.
const LINKS: &str = r#"drive.run(async () => {
  const { say, until, sleep } = drive;
  await drive.start();
  const active = () => navigator.userActivation?.isActive ?? null;
  await until('no activation', () => !active());
  // These steps came in through `evaluate_script`, which WebKit counts as a person's gesture and carries over
  // timers and `fetch` for 10 s, whatever `isActive` says: wait it out, then start a new task.
  for (const by = Date.now() + 11_000; Date.now() < by; ) {}
  // A title of our own after the block: behind a locked screen, without one the page's next word often never came.
  document.title = 'painted {"k":"waited"}';
  await sleep(50);
  window.open('https://example.invalid/t131-opened-by-a-script');
  const a = document.createElement('a');
  a.href = 'https://example.invalid/t131-clicked-by-a-script';
  a.target = '_blank';
  document.body.append(a);
  a.click();
  a.remove();
  await sleep(2000);
  say({ k: 'done', active: active() });
});"#;

/// Settings › About: where its Documentation button is, and where the page is after the click.
const DOCUMENTATION: &str = r#"drive.run(async () => {
  const { say, until, sleep } = drive;
  await drive.start();
  await drive.send('/config');
  const about = () => [...document.querySelectorAll('nav[aria-label="Settings"] button')].find((b) => b.textContent === 'About');
  (await until('About', about)).click();
  const link = await until('the button', () => document.querySelector('#set-about-documentation a'));
  const before = location.href;
  let clicked = false;
  link.addEventListener('click', (e) => { clicked = e.isTrusted; });
  link.scrollIntoView({ block: 'center' });
  await sleep(300);
  const at = link.getBoundingClientRect();
  say({ k: 'click', x: at.x + at.width / 2, y: at.y + at.height / 2 });
  await until('the click', () => clicked);
  await sleep(1500);
  say({ k: 'done', here: location.href, stayed: location.href === before && link.isConnected });
});"#;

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

struct App {
    window: Window,
    lines: Receiver<Value>,
    opened: PathBuf,
    _folder: tempfile::TempDir,
}

impl App {
    /// The app on a project whose config has one server for the trust screen, with `steps` in its page.
    fn open(steps: &str) -> App {
        let built = Path::new(env!("CARGO_BIN_EXE_hae-app"));
        let engine = built.with_file_name("hae");
        assert!(engine.is_file(), "no {engine:?}: run `cargo build -p hae`");
        for program in [built, &engine] {
            let first = Command::new(program).arg("--version").output().unwrap();
            assert!(first.status.success(), "{program:?}: {first:?}");
        }
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("home");
        let project = folder.path().join("project");
        std::fs::create_dir_all(project.join(".git")).unwrap();
        let server = json!({"mcp": {"helper": {"type": "local", "command": ["/usr/bin/true"]}}});
        std::fs::write(project.join("hae.jsonc"), server.to_string()).unwrap();
        let web = home.join(".local/share/hae/web");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("notice-shown"), "").unwrap();
        // Nothing listens there: no message is sent, so no model is asked.
        let config = json!({
            "provider": {"base_url": "http://127.0.0.1:9/v1", "api_key": "test-key", "requests_per_minute": 0, "max_retries": 0},
            "knowledge": {"model": {"mode": "off"}},
        });
        let opened = folder.path().join("opened");
        let opener = folder.path().join("opener");
        hae_testkit::write_program(
            &opener,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >>'{}'\n",
                opened.display()
            ),
        )
        .unwrap();
        let steps = format!("{DRIVE}\n{}", steps.replace("IN_FRONT", IN_FRONT));
        let mut window = Window::watch(
            Command::new(built)
                .arg(&project)
                .env("HOME", &home)
                .env("XDG_CONFIG_HOME", home.join(".config"))
                .env("XDG_DATA_HOME", home.join(".local/share"))
                .env("XDG_STATE_HOME", home.join(".local/state"))
                .env("XDG_CACHE_HOME", home.join(".cache"))
                .env("SHELL", "/bin/sh")
                .env("HAE_CONFIG_CONTENT", config.to_string())
                .env("HAE_APP_MEASURE", "1")
                .env("HAE_TEST_MENU", "1")
                .env("HAE_TEST_OPENER", &opener)
                .env("HAE_TEST_PAGE_SCRIPT", steps)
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
                if let Some(what) = line.strip_prefix("hae-app: painted ")
                    && let Ok(what) = serde_json::from_str::<Value>(what)
                {
                    let _ = said.send(what);
                }
            }
        });
        App {
            window,
            lines,
            opened,
            _folder: folder,
        }
    }

    fn next(&mut self, kind: &str) -> Value {
        loop {
            let what = self
                .lines
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|e| panic!("{kind}: {e}"));
            assert_ne!(what["k"], "failed", "{what}");
            if what["k"] == kind {
                return what;
            }
        }
    }

    /// Answers the page's next `press`: each key as the system hands it to the webview.
    fn press(&mut self) {
        let asked = self.next("press");
        for key in asked["keys"].as_array().unwrap() {
            match key.as_str().unwrap() {
                "wait" => std::thread::sleep(Duration::from_millis(450)),
                key => writeln!(self.window.0.stdin.as_mut().unwrap(), "test press {key}").unwrap(),
            }
        }
    }
}

/// T131 (rule 9 in WebKit). A real Enter or Space on an approve button whose focus a script put there approves
/// nothing, and no key makes a click that passes for a pointer's (`detail` 0); Tab then Enter at once approves
/// nothing; Tab, 250 ms, then Enter approves, when Tab reaches the button at all.
#[test]
#[ignore = "opens a window; needs `cargo build -p hae` first"]
fn t131_the_key_rule_of_the_trust_screen_holds_in_webkit() {
    let mut app = App::open(KEYS);
    app.press();
    let scripted = app.next("by a script");
    app.press();
    let soon = app.next("too soon");
    app.press();
    let late = app.next("in time");
    println!("by a script: {scripted}\ntoo soon: {soon}\nin time: {late}");
    for report in [&scripted, &soon, &late] {
        let clicks = report["seen"].as_array().unwrap().iter();
        let made = clicks
            .filter(|e| e["kind"] == "click" && e["trusted"] == true)
            .find(|e| e["detail"].as_i64() != Some(0));
        assert!(made.is_none(), "a key made a pointer's click: {report}");
    }
    assert_eq!(scripted["approved"], false, "{scripted}");
    assert_eq!(soon["approved"], false, "{soon}");
    if late["reached"] == true {
        assert_eq!(late["approved"], true, "{late}");
    } else {
        println!("Tab did not reach the approve button: keyboard navigation is off on this Mac");
    }
    // Nothing went to the person's browser.
    assert!(!app.opened.exists());
}

/// T131-003, S6 and `[D16]`: a script of the page, after the last activation is over, opens a window and
/// clicks a link of its own with `target=_blank`. Neither may reach the person's browser (WebKit on macOS would let a
/// script open windows without a gesture, and the window's handler hands every one to the opener).
#[test]
#[ignore = "opens a window; needs `cargo build -p hae` first"]
fn t131_003_a_page_opens_no_link_without_a_click() {
    let mut app = App::open(LINKS);
    let done = app.next("done");
    let opened = std::fs::read_to_string(&app.opened).unwrap_or_default();
    assert_eq!(opened, "", "{done}");
}

/// Settings › About: a person's click on Documentation goes to the system's opener, once, and the window stays.
#[test]
#[ignore = "opens a window; needs `cargo build -p hae` first"]
fn the_documentation_button_opens_the_browser_and_the_window_stays() {
    let mut app = App::open(DOCUMENTATION);
    let at = app.next("click");
    let stdin = app.window.0.stdin.as_mut().unwrap();
    writeln!(stdin, "test click {} {}", at["x"], at["y"]).unwrap();
    let done = app.next("done");
    assert_eq!(done["stayed"], true, "{done}");
    assert!(done["here"].as_str().unwrap().starts_with("hae://app/"));
    // macOS checks the opener, a new program, at its first start: that takes seconds.
    let opened = || std::fs::read_to_string(&app.opened).unwrap_or_default();
    let start = Instant::now();
    while opened().is_empty() && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500)); // once, not twice
    assert_eq!(opened(), "https://haecceity.rpribau.dev/docs\n");
}
