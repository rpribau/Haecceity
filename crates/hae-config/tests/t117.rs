//! T117 (test-RT117): the independent retest of fix-T112 (the test runner) and of T116-001 (chat
//! sharing from a variable or the CLI). Temp folders only: the runner is started on stand-ins of
//! a test program with a planted "real" HOME, and the config is loaded from a map, never from the
//! person's environment.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use hae_config::{LoadOptions, LoadedConfig, load};

// ---------------------------------------------------------------------------------------------
// fix-T112: `scripts/test-home.sh`, run as cargo runs it, on a program at each place cargo puts one
// ---------------------------------------------------------------------------------------------

fn runner() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/test-home.sh")
}

/// A stand-in program at `rel` under `dir` that prints its environment.
fn program(dir: &Path, rel: &str) -> PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "#!/bin/sh\nexec /usr/bin/env\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// What `program` sees when cargo starts it through the runner from a shell of the person whose
/// HOME is `real`, with `extra` set there too.
fn through_the_runner(
    tmp: &Path,
    program: &Path,
    real: &Path,
    extra: &[(&str, &str)],
) -> BTreeMap<String, String> {
    let out = Command::new("/bin/sh")
        .arg(runner())
        .arg(program)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", tmp)
        .env("HOME", real)
        .env("XDG_CONFIG_HOME", real.join(".config"))
        .env("XDG_DATA_HOME", real.join(".local/share"))
        .env("XDG_STATE_HOME", real.join(".local/state"))
        .env("GIT_CONFIG_GLOBAL", real.join(".gitconfig"))
        .env("CLAUDE_CONFIG_DIR", real.join(".claude"))
        .env("SSH_AUTH_SOCK", real.join("agent.sock"))
        .envs(extra.iter().copied())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// The fix's promise for one program: a HOME of its own, the guard's mark, none of the person's
/// folders or sockets, and the real-CLI guard.
fn assert_has_its_own_home(env: &BTreeMap<String, String>, real: &Path, what: &str) {
    let home = env.get("HOME").map(PathBuf::from);
    assert_ne!(home.as_deref(), Some(real), "{what}: HOME is the person's");
    assert_eq!(
        env.get("HAE_TEST_REAL_HOME").map(PathBuf::from).as_deref(),
        Some(real),
        "{what}: the guard of hae_config::paths is off"
    );
    assert_eq!(
        env.get("HAE_NO_REAL_CLAUDE").map(String::as_str),
        Some("1"),
        "{what}"
    );
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "GIT_CONFIG_GLOBAL",
        "CLAUDE_CONFIG_DIR",
        "SSH_AUTH_SOCK",
    ] {
        assert!(!env.contains_key(name), "{what}: {name} is passed on");
    }
}

/// A unit or integration test program (`deps/`) and a doc test (`rustdoctest…/rust_out`, measured
/// with cargo 1.99: rustdoc starts it through the runner) get a HOME of their own; `cargo run`
/// is left as it is.
#[test]
fn the_runner_gives_test_programs_and_doc_tests_a_home_of_their_own() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("person");
    std::fs::create_dir_all(&real).unwrap();
    for rel in [
        "target/debug/deps/hae_core-0123456789abcdef",
        "target/x86_64-unknown-linux-gnu/debug/deps/t117-0123456789abcdef",
        "T/rustdoctestAbC123/rust_out",
    ] {
        let env = through_the_runner(tmp.path(), &program(tmp.path(), rel), &real, &[]);
        assert_has_its_own_home(&env, &real, rel);
    }
    // `cargo run`: the person's program, as it is.
    let env = through_the_runner(
        tmp.path(),
        &program(tmp.path(), "target/debug/hae"),
        &real,
        &[],
    );
    assert_eq!(env.get("HOME").map(PathBuf::from), Some(real.clone()));
    // Each test program's HOME is removed after it (only the person's folder is left).
    let left: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("hae-test-home."))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// T117-001: `cargo test --examples` (and `--all-targets`) builds an example with its tests in
/// `target/debug/examples/`, which the runner starts as `cargo run` would: the person's HOME, no
/// guard, no `HAE_NO_REAL_CLAUDE` (measured on a stand-in crate under this workspace's
/// `.cargo/config.toml`, cargo 1.99.1).
#[test]
fn the_runner_gives_an_example_built_as_a_test_a_home_of_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("person");
    std::fs::create_dir_all(&real).unwrap();
    let rel = "target/debug/examples/skills_check-0123456789abcdef";
    let env = through_the_runner(tmp.path(), &program(tmp.path(), rel), &real, &[]);
    assert_has_its_own_home(&env, &real, rel);
}

/// T117-002: the variables that name a config file or carry a config reach the test program from
/// the person's shell: every in-process test that loads the config from the process
/// (`LoadOptions::from_process`, `hae_host::load_config`) reads the person's file or text. The
/// `SENTINEL_*` names are read as the `HAE_*` ones (`hae_config::legacy::process_env`).
#[test]
fn the_runner_passes_no_config_of_the_person_on() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("person");
    std::fs::create_dir_all(&real).unwrap();
    let file = real.join("work/hae.jsonc").display().to_string();
    let planted = r#"{"provider": {"nvidia": {"api_key": "planted-not-a-key"}}}"#;
    let vars = [
        ("HAE_CONFIG", file.as_str()),
        ("HAE_CONFIG_CONTENT", planted),
        ("SENTINEL_CONFIG", file.as_str()),
        ("SENTINEL_CONFIG_CONTENT", planted),
    ];
    let rel = "target/debug/deps/hae_core-0123456789abcdef";
    let env = through_the_runner(tmp.path(), &program(tmp.path(), rel), &real, &vars);
    let passed: Vec<&str> = vars
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| env.contains_key(*name))
        .collect();
    assert!(passed.is_empty(), "passed on to a test program: {passed:?}");
}

// ---------------------------------------------------------------------------------------------
// T116-001: `team.chats.share` from `HAE_CONFIG`, `HAE_CONFIG_CONTENT`, the CLI, under a session
// ---------------------------------------------------------------------------------------------

/// Each spelling, as JSONC text, that the person's own file reads as `excerpts` (the control).
const SPELLINGS: &[(&str, &str)] = &[
    ("object", r#"{"team": {"chats": {"share": "excerpts"}}}"#),
    ("list", r#"{"team": {"chats": ["excerpts"]}}"#),
    (
        "escaped keys",
        r#"{"te\u0061m": {"ch\u0061ts": {"sh\u0061re": "excerpts"}}}"#,
    ),
    (
        "escaped team, list",
        r#"{"te\u0061m": {"chats": ["excerpts"]}}"#,
    ),
    (
        "a second team key after an object",
        r#"{"team": {"chats": {"share": "off"}}, "team": {"chats": ["excerpts"]}}"#,
    ),
    (
        "a second team key after a list",
        r#"{"team": {"chats": []}, "team": {"chats": {"share": "excerpts"}}}"#,
    ),
    (
        "comments and trailing commas",
        "{/* a */ \"team\": // b\n {\"chats\": {\"share\": \"excerpts\",},},}",
    ),
    (
        "team as a list of its fields",
        r#"{"team": [null, "ask", "work", [], [], 15, 30, 600, false, 3, 90, 200, 50, false,
                     ["excerpts"]]}"#,
    ),
    (
        "the chats list beside other keys",
        r#"{"team": {"stalled_days": 9, "chats": ["excerpts"], "detail_days": 9}}"#,
    ),
];

struct Fx {
    tmp: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("repo/.git")).unwrap();
        std::fs::create_dir_all(tmp.path().join("global")).unwrap();
        Self { tmp }
    }

    fn options(&self) -> LoadOptions {
        LoadOptions {
            cwd: self.tmp.path().join("repo"),
            global_dir: Some(self.tmp.path().join("global")),
            env: BTreeMap::new(),
            cli_overrides: None,
        }
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.tmp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

fn level(loaded: &LoadedConfig) -> &str {
    loaded.config.team.chats.level()
}

fn warned(loaded: &LoadedConfig) -> bool {
    loaded
        .warnings
        .iter()
        .any(|w| w.contains("team.chats.share"))
}

/// Every spelling from every source that may not share: `off`, with the warning. The control (the
/// person's own file, no session) shows each spelling is one the loader reads as `excerpts`.
#[test]
fn no_spelling_from_a_variable_the_cli_or_a_session_turns_sharing_on() {
    for (name, text) in SPELLINGS {
        let fx = Fx::new();
        fx.write("global/hae.jsonc", text);
        let control = load(&fx.options()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(level(&control), "excerpts", "{name}: the control");

        let mut tried = Vec::new();
        // HAE_CONFIG: a `.jsonc`, and a `.json` named as the person's own file is.
        for file in ["elsewhere/x.jsonc", "elsewhere/hae.json"] {
            let fx = Fx::new();
            let path = fx.write(file, text);
            let mut options = fx.options();
            options
                .env
                .insert("HAE_CONFIG".into(), path.display().to_string());
            tried.push((format!("HAE_CONFIG {file}"), load(&options)));
        }
        // HAE_CONFIG_CONTENT.
        let fx = Fx::new();
        let mut options = fx.options();
        options
            .env
            .insert("HAE_CONFIG_CONTENT".into(), (*text).to_owned());
        tried.push(("HAE_CONFIG_CONTENT".into(), load(&options)));
        // The CLI's overrides, where the text is plain JSON.
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
            let fx = Fx::new();
            let mut options = fx.options();
            options.cli_overrides = Some(value);
            tried.push(("CLI".into(), load(&options)));
        }
        // The person's own file under a session, the mark set to anything, even nothing.
        for mark in ["1", "0", ""] {
            let fx = Fx::new();
            fx.write("global/hae.jsonc", text);
            let mut options = fx.options();
            options
                .env
                .insert(hae_config::UNDER_SESSION.into(), mark.into());
            tried.push((
                format!("own file under a session ({mark:?})"),
                load(&options),
            ));
        }
        for (source, loaded) in tried {
            let loaded = loaded.unwrap_or_else(|e| panic!("{name} from {source}: {e}"));
            assert_eq!(level(&loaded), "off", "{name} from {source}");
            assert!(
                warned(&loaded),
                "{name} from {source}: {:?}",
                loaded.warnings
            );
        }
    }
}

/// The old names (`SENTINEL_CONFIG`, `SENTINEL_CONFIG_CONTENT`), read as the `HAE_*` ones from the
/// process: this program runs itself again with them set, and the child loads as `hae` does.
#[test]
fn the_old_variable_names_cannot_share_either() {
    const CHILD: &str = "HAE_T117_SHARE_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = PathBuf::from(dir);
        let mut options = LoadOptions::from_process(dir.join("repo"));
        options.global_dir = Some(dir.join("global"));
        let loaded = load(&options).unwrap();
        assert_eq!(level(&loaded), "off");
        assert!(warned(&loaded), "{:?}", loaded.warnings);
        return;
    }
    for (name, text) in SPELLINGS {
        let fx = Fx::new();
        let file = fx.write("elsewhere/x.jsonc", text);
        for (var, value) in [
            ("SENTINEL_CONFIG", file.display().to_string()),
            ("SENTINEL_CONFIG_CONTENT", (*text).to_owned()),
        ] {
            let out = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "the_old_variable_names_cannot_share_either",
                    "--test-threads=1",
                ])
                .env(CHILD, fx.tmp.path())
                .env_remove("HAE_CONFIG")
                .env_remove("HAE_CONFIG_CONTENT")
                .env_remove(hae_config::UNDER_SESSION)
                .env(var, value)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && said.contains("1 passed"),
                "{name} from {var}: {said}{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}
