//! UP2 with a real window: it opens on the screen for some seconds, without the focus. The new version is two scripts.
//! `cargo test -p hae-app --test again -- --ignored`
#![cfg(any(target_os = "macos", all(target_os = "linux", feature = "window")))]

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Stands for the engines: says its folder, answers `initialize`.
const ENGINE: &str = r#"#!/bin/sh
[ "$1" = --version ] && echo "hae VERSION" && exit
case "$*" in *--no-project*) me=home ;; *) me=${PWD##*/} ;; esac
echo "start $me" >>"$LOG"
while IFS= read -r whole; do
  n=${whole%%	*} line=${whole#*	}
  case $line in
  *initialize*) printf '%s\t{"id":1,"result":{}}\n' "$n" ;;
  *told*) echo "told $me" >>"$LOG" ;;
  esac
done
echo "end $me" >>"$LOG"
"#;

/// A page on a project with a turn running, which the person was told stops: it says so all the time. Another window has
/// a turn with no folder.
const PAGE: &str = r#"(async () => {
  const fetch = window.fetch;
  window.fetch = () => new Promise(() => {});
  const ipc = window.webkit.messageHandlers.ipc;
  const say = ipc.postMessage.bind(ipc);
  ipc.postMessage = () => {};
  const hello = (place) => say(`w${place}\t{"id":1,"method":"initialize"}`);
  hello('-');
  let mine = null;
  for (let text = ''; !mine && !text.includes('result'); ) {
    text = await (await fetch('/rx')).text();
    mine = /"go":"([0-9a-f]{8})"/.exec(text)?.[1];
  }
  say('s' + JSON.stringify({ turns: 1, terminals: 0, waiting: false, places: [mine ?? '-'] }));
  if (!mine) return say('w-\t{"told":0}');
  hello(mine);
  // As the page keeps it for a chat of a project.
  history.replaceState(null, '', '?session=x&place=' + mine);
  for (;;) {
    say('utold');
    say(`w${mine}\t{"told":1}`);
    await new Promise((r) => setTimeout(r, 300));
  }
})()"#;

/// Never leaves a window on the person's screen: it goes with the test, and after 60 seconds in any case.
struct Window(Child, Child);
impl Window {
    fn watch(window: Child) -> Self {
        let watchdog = Command::new("/bin/sh")
            .args(["-c", "sleep 60; kill -9 \"$1\"", "sh"])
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

#[test]
#[ignore = "opens windows"]
fn after_an_update_the_new_version_opens_on_the_project_in_front() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    // In place by a rename, as the installer does it.
    let put = |name: &str, text: &str| {
        hae_testkit::write_program(&at("new"), text).unwrap();
        std::fs::rename(at("new"), at(name)).unwrap();
    };
    hae_testkit::copy_program(env!("CARGO_BIN_EXE_hae-app"), at("hae-app")).unwrap();
    put("hae", &ENGINE.replace("VERSION", hae_app::VERSION));
    let real = |name: &str| at(name).canonicalize().unwrap();
    for name in ["tamarind", "h"] {
        std::fs::create_dir(at(name)).unwrap();
    }
    let command = |folder: &str| {
        let mut command = Command::new(at("hae-app"));
        command
            .arg(real(folder))
            .env("HOME", at("h"))
            .env("LOG", at("log"))
            .env("HAE_TEST_PAGE_SCRIPT", PAGE)
            .env("HAE_TEST_MENU", "1")
            .env("HAE_APP_MEASURE", "1");
        command
    };
    // The first start of a new program, for which macOS takes seconds.
    let first = command("h").arg("x").output().unwrap();
    assert!(!first.status.success());
    let log = || std::fs::read_to_string(at("log")).unwrap_or_default();
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "{what}: {}",
                log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    let mut window = Window::watch(
        command("tamarind")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut menu = window.0.stdin.take().unwrap();
    let (said, asks) = std::sync::mpsc::channel();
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
    until("the project", &|| {
        log().matches("told tamarind").count() > 5
    });
    writeln!(menu, "new").unwrap();
    until("the second window", &|| log().contains("told home"));
    // S9: nothing was installed, so nothing happens, whatever the page says.
    assert!(asks.try_recv().is_err());
    assert!(!log().contains("end"), "{}", log());

    put("hae", "#!/bin/sh\necho 'hae 9.9.9'\n");
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        asks.try_recv().is_err(),
        "the window alone is still the old one"
    );
    put(
        "hae-app",
        "#!/bin/sh\n[ \"$1\" = --version ] && echo 'hae-app 9.9.9' || echo \"again ${1##*/}\" >>\"$LOG\"\n",
    );
    // The turn of tamarind was in the page's question; the one in the other window was not.
    assert_eq!(
        asks.recv_timeout(Duration::from_secs(20)).unwrap(),
        "A turn is running in a chat with no folder. Closing stops it."
    );
    std::thread::sleep(Duration::from_millis(800));
    writeln!(menu, "test stop").unwrap();
    until("it opens again", &|| log().contains("again"));
    let status = window.0.wait().unwrap();
    assert!(status.success(), "{status}");
    // Both engines had saved their chats before the new version started.
    let log = log();
    let order: Vec<&str> = (log.lines())
        .filter(|l| l.starts_with("end") || l.starts_with("again"))
        .map(|l| l.split(' ').next().unwrap())
        .collect();
    assert_eq!(order, ["end", "end", "again"], "{log}");
    // The window in front when it ended: one opens, on its project or on a chat with no folder.
    assert!(
        log.contains("again tamarind") || log.contains("again h\n"),
        "{log}"
    );
    assert!(!Path::new(&at("h/.local/state/hae/app/open")).exists());
}
