//! `hae doctor` and the first-run message with no key, through the real binary in an isolated
//! HOME/XDG tempdir. The only server is the local mock; no real API is called.

mod common;

use common::{MockNvidia, Project, hae, hae_env};
use serde_json::json;

const PLANTED: &str = "nvapi-PLANTED-doctor-cli-0042";

#[tokio::test]
async fn first_run_with_no_key_says_what_to_do_next() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["run", "hi"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(
        run.stderr,
        "hae: no API key found: set NVIDIA_API_KEY (tried: NVIDIA_API_KEY)\n\
         Next: export NVIDIA_API_KEY=<your key>, then run hae again.\n\
         Or save it once: hae key set <provider> (it asks for the key), or run hae setup.\n\
         Another provider: --model openrouter/<id> (OPENROUTER_API_KEY), openai/<id> (OPENAI_API_KEY),\n\
         anthropic/<id> (ANTHROPIC_API_KEY), or a local server that needs no key (ollama/<id>, lmstudio/<id>).\n\
         Details: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md\n\
         Check the setup without a key: hae doctor\n",
        "{run:?}"
    );
}

#[tokio::test]
async fn doctor_with_no_key_fails_on_the_key_only() {
    let p = Project::new();
    let run = hae(&p, &json!({}), &["doctor"]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    let out = &run.stdout;
    for line in [
        "ok    config      no settings file yet, the built-in values apply\n",
        "fail  api key     nvidia: absent (tried NVIDIA_API_KEY)\n",
        "                  fix: save a key: web page, Settings › Providers and keys, or hae key set nvidia; other ways and other providers: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md\n",
        "warn  models      not checked: no key\n",
        "ok    web bundle  web UI ",
        "ok    update      this build does not check (built from source)\n",
        // SB1, T104: on macOS and Linux the isolation row is on, an `ok` row.
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            "7 ok, 1 warn, 1 fail\n"
        } else {
            "6 ok, 2 warn, 1 fail\n"
        },
    ] {
        assert!(out.contains(line), "missing {line:?}\n{run:?}");
    }
    assert!(out.contains("ok    data dir    ") && out.contains("ok    state dir   "));
    assert!(out.contains("ok    git         git version"), "{run:?}");
}

#[tokio::test]
async fn doctor_says_what_to_do_about_a_shadowed_skill() {
    let p = Project::new();
    let skill = "---\nname: db\ndescription: d\n---\nbody\n";
    p.write(".agents/skills/db/SKILL.md", skill);
    p.write(".claude/skills/db/SKILL.md", skill);
    let run = hae(&p, &json!({}), &["doctor"]).await;
    let row = run.stdout.split_once("skill 'db' is shadowed by ");
    let fix = row.and_then(|(_, rest)| rest.lines().nth(1));
    assert_eq!(
        fix,
        Some("                  fix: remove or rename one of the two"),
        "{run:?}"
    );
}

#[tokio::test]
async fn doctor_with_a_key_lists_the_models_and_never_prints_the_key() {
    let mock = MockNvidia::start(vec![]).await;
    let p = Project::new();
    let config = json!({ "provider": { "base_url": mock.url() } });
    let run = hae_env(&p, &config, &["doctor"], &[("NVIDIA_API_KEY", PLANTED)]).await;
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(
        run.stdout
            .contains("ok    api key     nvidia: present (reads NVIDIA_API_KEY)\n"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .contains("ok    models      nvidia: reachable, 1 models\n"),
        "{run:?}"
    );
    assert!(!run.stdout.contains(PLANTED) && !run.stderr.contains(PLANTED));
}

#[tokio::test]
async fn doctor_reports_an_unreachable_model_list() {
    // A port nothing listens on any more.
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let p = Project::new();
    let config = json!({ "provider": { "base_url": format!("http://{addr}") } });
    let run = hae_env(&p, &config, &["doctor"], &[("NVIDIA_API_KEY", PLANTED)]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains("fail  models      nvidia: "), "{run:?}");
    assert!(!run.stdout.contains(PLANTED));
}

#[tokio::test]
async fn doctor_reports_an_invalid_config_and_an_unwritable_data_dir() {
    let p = Project::new();
    std::fs::write(p.path("hae.jsonc"), "{ \"model\": ").unwrap();
    // XDG_DATA_HOME names a file: the data directory cannot be created.
    let file = p.home.path().join("not-a-dir");
    std::fs::write(&file, "").unwrap();
    let file = file.display().to_string();
    let run = hae_env(&p, &json!({}), &["doctor"], &[("XDG_DATA_HOME", &file)]).await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stdout.contains("fail  config      invalid: "),
        "{run:?}"
    );
    assert!(run.stdout.contains("hae.jsonc"), "{run:?}");
    assert!(run.stdout.contains("fail  data dir    "), "{run:?}");
    assert!(run.stdout.contains("ok    state dir   "), "{run:?}");
}
