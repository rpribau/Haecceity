//! UP2 with a real window: it opens on the screen for some seconds, without the focus. The new version is two scripts.
//! `cargo test -p hae-app --test again -- --ignored`
#![cfg(any(target_os = "macos", all(target_os = "linux", feature = "window")))]

use std::io::{BufRead, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Stands for the engine: says its folder, answers `initialize`.
const ENGINE: &str = r#"#!/bin/sh
[ "$1" = --version ] && echo "hae VERSION" && exit
echo "start ${PWD##*/}" >>"$LOG"
while IFS= read -r line; do
  case $line in
  *initialize*) echo '{"id":1,"result":{"server":{"version":"VERSION"},"project":{"name":"'"${PWD##*/}"'"}}}' ;;
  *told*) echo "told ${PWD##*/}" >>"$LOG" ;;
  esac
done
echo "end ${PWD##*/}" >>"$LOG"
"#;

/// A page with a turn running. In tamarind the person was told that it stops, and its page says so all the time.
const PAGE: &str = r#"(async () => {
  const fetch = window.fetch;
  window.fetch = () => new Promise(() => {});
  const ipc = window.webkit.messageHandlers.ipc;
  const say = ipc.postMessage.bind(ipc);
  ipc.postMessage = () => {};
  say('w{"id":1,"method":"initialize"}');
  const mine = (await (await fetch('/rx')).text()).includes('tamarind');
  say('s{"turns":1,"terminals":0,"waiting":false}');
  if (mine) for (;;) {
    say('utold');
    say('w{"told":1}');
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
fn after_an_update_every_folder_opens_as_the_new_version() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    // In place by a rename, as the installer does it.
    let put = |name: &str, text: &str| {
        std::fs::write(at("new"), text).unwrap();
        std::fs::set_permissions(at("new"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(at("new"), at(name)).unwrap();
    };
    std::fs::copy(env!("CARGO_BIN_EXE_hae-app"), at("hae-app")).unwrap();
    put("hae", &ENGINE.replace("VERSION", hae_app::VERSION));
    let real = |name: &str| at(name).canonicalize().unwrap();
    for name in ["tamarind", "walnut", "h"] {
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
    until("the first window", &|| log().contains("start tamarind"));
    let given = Window::watch(command("walnut").stdin(Stdio::null()).spawn().unwrap());
    until("the second window", &|| log().contains("start walnut"));
    until("the page's word", &|| log().matches("told").count() > 5);
    drop(given);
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
    // The turn of tamarind was in the page's question; the one of walnut was not.
    assert_eq!(
        asks.recv_timeout(Duration::from_secs(20)).unwrap(),
        "A turn is running in walnut. Closing stops it."
    );
    std::thread::sleep(Duration::from_millis(800));
    writeln!(menu, "test stop").unwrap();
    until("both again", &|| log().matches("again").count() == 2);
    until("its end", &|| log().matches("end ").count() == 2);
    let status = window.0.wait().unwrap();
    assert!(status.success(), "{status}");
    // Both engines had saved their chats before the new version started.
    let log = log();
    let order: Vec<&str> = (log.lines())
        .filter(|l| l.starts_with("end") || l.starts_with("again"))
        .map(|l| l.split(' ').next().unwrap())
        .collect();
    assert_eq!(order, ["end", "end", "again", "again"], "{log}");
    for name in ["tamarind", "walnut"] {
        assert!(log.contains(&format!("again {name}")), "{log}");
    }
    assert!(!Path::new(&at("h/.local/state/hae/app/open")).exists());
}
