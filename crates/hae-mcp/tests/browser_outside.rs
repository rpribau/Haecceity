//! T60-009 item 3 (docs/bugs/T60-verify.md): the `$BROWSER` opener of `hae mcp login` follows the
//! rule of every outside program (T60-002): one the person's commands could write starts inside
//! the isolation (the `Model` policy), a system file nobody can write starts outside. Each case
//! runs in a child process of this test binary: the launcher and the isolation are set once per
//! process, and `$BROWSER` cannot be set in-process (`unsafe_code` is forbidden). The launcher is
//! a script that records its arguments; nothing is opened.
#![cfg(unix)]

use hae_config::child::{self, Iso, Mode, Place, Policy};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

const CASE: &str = "HAE_BROWSER_TEST_CASE";
const URL: &str = "http://127.0.0.1:9/authorize";

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// In the child: the launcher's arguments for one `open_browser` under a `Full` isolation whose
/// `Model` policy is `model`, one per line.
fn opened(model: &Policy) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let record = tmp.path().join("launched");
    let launcher = tmp.path().join("launcher");
    executable(
        &launcher,
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > '{0}.tmp'\necho END >> '{0}.tmp'\nmv '{0}.tmp' '{0}'\n",
            record.display()
        ),
    );
    child::set_launcher(launcher);
    child::set_isolation(Mode::Full, model.clone(), Policy::default());
    assert!(hae_mcp::auth::open_browser(URL));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(text) = std::fs::read_to_string(&record)
            && text.ends_with("END\n")
        {
            return text.lines().map(str::to_owned).collect();
        }
        assert!(Instant::now() < deadline, "the launcher never ran");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn in_child(case: &str, browser: &str) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_browser_opener_starts_outside_only_when_nothing_can_replace_it",
            "--nocapture",
        ])
        .env(CASE, case)
        .env("BROWSER", browser)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{case}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_browser_opener_starts_outside_only_when_nothing_can_replace_it() {
    let Ok(case) = std::env::var(CASE) else {
        let tmp = tempfile::tempdir().unwrap();
        let writable = tmp.path().join("firefox");
        executable(&writable, "#!/bin/sh\n");
        // A browser in a folder the person's commands can write: inside, under the Model policy.
        in_child("writable", writable.to_str().unwrap());
        // A bare name is never looked up on the engine's `PATH` for outside: inside as well.
        in_child("bare", "firefox-not-a-system-program");
        // A system program nobody can write: outside, by its resolved path.
        in_child("system", "true");
        return;
    };
    let model = Policy {
        no_read: vec![Place::Folder("/the-model-policy".into())],
        ..Policy::default()
    };
    let args = opened(&model);
    let browser = std::env::var("BROWSER").unwrap();
    assert_eq!(args[0], child::LAUNCH_ARG, "{args:?}");
    let iso = child::decode(args[1].as_ref()).expect("an --iso= argument");
    match case.as_str() {
        "writable" | "bare" => {
            assert_eq!(iso, Iso::Policy(model), "{case}: {args:?}");
            assert!(args[2].ends_with(&browser), "{case}: {args:?}");
        }
        _ => {
            assert_eq!(iso, Iso::Off, "{case}: {args:?}");
            let system = std::fs::canonicalize("/usr/bin/true").unwrap();
            assert_eq!(Path::new(&args[2]), system, "{case}: {args:?}");
        }
    }
    assert_eq!(args[3], URL, "{case}: {args:?}");
}
