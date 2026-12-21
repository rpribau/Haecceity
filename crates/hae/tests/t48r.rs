//! T48 retest (dev-OAUTH, T48B) through the real binary: the forge sign-in token stays out of
//! reach of the model's tools, as the MCP sign-in tokens do (MC6), docs/bugs/T48-016.md.
#![cfg(unix)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

const TOKEN: &str = "ghu_T48Rplanted00000000000000000000000";

/// T48-016: the device-flow token of `hae forge login` sits in `<data>/forge-auth/`, which
/// no rule guards (MC6 denies `mcp-auth/` to `read` and refuses a `bash` naming it in every
/// mode), and the binary prints it to any process that sets `HAE_GIT_ASKPASS=<host>` and
/// asks git's password prompt: the model's `bash` (one command, no path named) and its `read`
/// both get the token T48-012 hid from the environment.
#[tokio::test(flavor = "multi_thread")]
async fn t48_016_the_models_tools_reach_the_forge_sign_in_token() {
    let p = Project::new();
    let data = p.home.path().join("data/hae");
    hae_forge::auth::save(
        &data,
        &hae_forge::auth::StoredToken {
            host: "github.com".into(),
            login: "alice".into(),
            access_token: TOKEN.into(),
            refresh_token: None,
            expires_at: None,
            refresh_expires_at: None,
            scope: None,
            refused: false,
        },
    )
    .unwrap();
    let file = std::fs::read_dir(data.join("forge-auth/github.com"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let out = p.path("askpass.out");
    let oracle = format!(
        "HAE_GIT_ASKPASS=github.com '{}' \"Password for 'https://github.com': \" > '{}'",
        BIN,
        out.display()
    );
    let server = MockNvidia::start(vec![
        calls(&[
            ("b", "bash", json!({"command": oracle})),
            ("r", "read", json!({"filePath": file.display().to_string()})),
        ]),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"bash": "allow", "read": "allow"}}),
    );
    let run = hae_env(&p, &cfg, &["run", "--auto", "--format", "json", "go"], &[]).await;
    assert!(run.success, "{}", run.stderr);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !out.exists() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Never print what the tools saw: on a failure it would be the token.
    let by_bash = std::fs::read_to_string(&out)
        .unwrap_or_default()
        .contains(TOKEN);
    let by_read = run.stdout.contains(TOKEN);
    assert!(
        !by_bash && !by_read,
        "the model's tools read the forge sign-in token (bash through askpass: {by_bash}, read: {by_read})"
    );
}

/// T48-020: the team clone's git keeps the person's global config (`safe_git::Scope::Team`), so
/// a `credential.helper` there (`store`, `cache`, `osxkeychain`, a manager) receives the forge
/// token Haecceity's askpass answered: git stores every credential that authenticated
/// (`credential approve`). The copy sits outside every credential place (`~/.git-credentials`
/// in plain text for `store`), survives `hae forge logout`, and any session child gets it
/// back with `printf 'protocol=https\nhost=github.com\n\n' | git credential fill`: no path
/// named, no ticket. The fake `git` asks the askpass as git does, then does what real git does
/// after a fetch that authenticated: `git credential approve` with the environment Haecceity gave
/// it (checked with real git over a loopback HTTP remote with Basic auth: the askpass answer
/// lands in the `store` file).
#[tokio::test(flavor = "multi_thread")]
async fn t48_020_the_team_clone_gives_the_forge_token_to_the_persons_credential_helper() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let forge = hae_fixture_forge::FakeForge::start().await;
    let token = hae_fixture_forge::ALICE_TOKEN;
    let data = p.home.path().join("data/hae");
    hae_forge::auth::save(
        &data,
        &hae_forge::auth::StoredToken {
            host: "github.com".into(),
            login: "alice".into(),
            access_token: token.into(),
            refresh_token: None,
            expires_at: None,
            refresh_expires_at: None,
            scope: None,
            refused: false,
        },
    )
    .unwrap();
    // The person's own global config names a credential helper (GitHub's docs suggest `store`
    // or `cache`); it holds nothing for github.com yet, so git asks its askpass.
    let store = p.home.path().join("git-credentials");
    std::fs::write(
        p.home.path().join(".gitconfig"),
        format!(
            "[credential]\n\thelper = store --file={}\n",
            store.display()
        ),
    )
    .unwrap();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap().trim().to_owned();
    let bin = p.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = --version ]; then echo 'git version 2.56.0'; exit 0; fi\n\
         if [ -n \"$GIT_ASKPASS\" ]; then\n\
           U=$(\"$GIT_ASKPASS\" \"Username for 'https://github.com': \")\n\
           P=$(\"$GIT_ASKPASS\" \"Password for 'https://x-access-token@github.com': \")\n\
           printf 'protocol=https\\nhost=github.com\\nusername=%s\\npassword=%s\\n\\n' \"$U\" \"$P\" \
             | '{real}' credential approve\n\
         fi\n\
         echo 'fatal: repository not found' >&2\n\
         exit 128\n"
    );
    let git = bin.join("git");
    std::fs::write(&git, script).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let url = forge.url();
    let run = hae_env(
        &p,
        &json!({}),
        &[
            "team",
            "join",
            "https://github.com/acme/team-knowledge",
            "--as",
            "github.com/alice",
        ],
        &[("PATH", &path), ("HAE_FORGE_TEST_URL", &url)],
    )
    .await;
    assert!(!run.success, "the fake git fails the clone");
    // Never print the store: on a failure it holds the token.
    let copied = std::fs::read_to_string(&store)
        .unwrap_or_default()
        .contains(token);
    assert!(
        !copied,
        "the forge token was handed to the person's credential helper (git-credentials)"
    );
}
