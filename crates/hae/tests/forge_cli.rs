//! TK3: `hae forge login|logout|status` against the fake forge (docs/design/
//! KNOWLEDGE-CORE-2.md §12 row Binary): the device flow with `forge.<host>.client_id`, a
//! personal access token through an environment variable (checked, never stored), no client id
//! → the PAT hint, `status --json`, logout. A token never appears in any output. No real host.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;

use common::*;
use hae_fixture_forge::{ALICE_TOKEN, CLIENT_ID, DEVICE_TOKEN, FakeForge};
use serde_json::{Value, json};

async fn forge_cmd(
    p: &Project,
    f: &FakeForge,
    config: &Value,
    args: &[&str],
    env: &[(&str, &str)],
) -> Run {
    let url = f.url();
    let mut all = vec![("HAE_FORGE_TEST_URL", url.as_str())];
    all.extend_from_slice(env);
    let args: Vec<&str> = [&["forge"], args].concat();
    let run = hae_env(p, config, &args, &all).await;
    for secret in [ALICE_TOKEN, DEVICE_TOKEN] {
        assert!(
            !run.stdout.contains(secret) && !run.stderr.contains(secret),
            "{run:?}"
        );
    }
    run
}

#[tokio::test(flavor = "multi_thread")]
async fn device_login_status_logout() {
    let p = Project::new();
    let f = FakeForge::start().await;
    f.with(|s| {
        s.device_script = ["authorization_pending".to_owned()].into();
        s.expiring = true;
    });
    let config = json!({"forge": {"github.com": {"client_id": CLIENT_ID}}});
    let run = forge_cmd(&p, &f, &config, &["login", "github.com"], &[]).await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stderr.contains("https://github.com/login/device"),
        "{run:?}"
    );
    assert!(run.stderr.contains("WDJB-MJHT"), "{run:?}");
    assert_eq!(run.stdout, "signed in to github.com as alice\n");
    let file = p
        .home
        .path()
        .join("data/hae/forge-auth/github.com/alice.json");
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(kept["access_token"], DEVICE_TOKEN);
    assert!(
        kept["refresh_token"].is_string() && kept["expires_at"].is_u64(),
        "{kept}"
    );

    let run = forge_cmd(&p, &f, &config, &["status", "--json"], &[]).await;
    assert!(run.success, "{run:?}");
    let out: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(out["forges"].as_array().unwrap().len(), 1, "{out}");
    let row = &out["forges"][0];
    assert_eq!(
        (
            &row["host"],
            &row["login"],
            &row["source"],
            &row["needs_sign_in"]
        ),
        (
            &json!("github.com"),
            &json!("alice"),
            &json!("device"),
            &json!(false)
        )
    );
    let run = forge_cmd(&p, &f, &config, &["status"], &[]).await;
    assert_eq!(run.stdout, "github.com  alice\n", "{run:?}");

    let run = forge_cmd(&p, &f, &config, &["logout", "github.com"], &[]).await;
    assert_eq!(run.stdout, "signed out of github.com\n", "{run:?}");
    assert!(!file.exists());
    let run = forge_cmd(&p, &f, &config, &["status"], &[]).await;
    assert!(
        run.stdout.starts_with("not signed in to any forge"),
        "{run:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pat_is_checked_and_not_stored() {
    let p = Project::new();
    let f = FakeForge::start().await;
    let run = forge_cmd(
        &p,
        &f,
        &json!({}),
        &["login", "github.com", "--pat-env", "MY_GH_TOKEN", "--json"],
        &[("MY_GH_TOKEN", ALICE_TOKEN)],
    )
    .await;
    assert!(run.success, "{run:?}");
    let out: Value = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(
        out,
        json!({"host": "github.com", "login": "alice", "source": "env", "token_env": "MY_GH_TOKEN"})
    );
    assert!(!p.home.path().join("data/hae/forge-auth").exists());
    assert_eq!(
        f.seen().pop().unwrap().authorization.as_deref(),
        Some(&*format!("Bearer {ALICE_TOKEN}"))
    );

    // A refused PAT.
    let run = forge_cmd(
        &p,
        &f,
        &json!({}),
        &["login", "github.com", "--pat-env", "MY_GH_TOKEN"],
        &[("MY_GH_TOKEN", "ghp_not_known")],
    )
    .await;
    assert!(!run.success);
    assert!(run.stderr.contains("needs sign-in"), "{run:?}");
    assert!(!run.stderr.contains("ghp_not_known"), "{run:?}");

    // `token_env` in the config shows in status (set or not), without the token.
    let config = json!({"forge": {"github.com": {"token_env": "MY_GH_TOKEN"}}});
    let run = forge_cmd(
        &p,
        &f,
        &config,
        &["status"],
        &[("MY_GH_TOKEN", ALICE_TOKEN)],
    )
    .await;
    assert_eq!(
        run.stdout, "github.com  token from $MY_GH_TOKEN (set)\n",
        "{run:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_client_id_the_pat_is_the_way() {
    let p = Project::new();
    let f = FakeForge::start().await;
    // A GitHub Enterprise Server host gets no default app.
    let ghes = json!({"forge": {"ghe.corp.com": {"kind": "github"}}});
    let run = forge_cmd(&p, &f, &ghes, &["login", "ghe.corp.com"], &[]).await;
    assert!(!run.success);
    assert!(run.stderr.contains("--pat-env"), "{run:?}");
    assert!(f.seen().is_empty(), "nothing was asked");
    let run = forge_cmd(&p, &f, &json!({}), &["login", "gitlab.com"], &[]).await;
    assert!(!run.success);
    assert!(
        run.stderr
            .contains("not a forge Haecceity can sign in to yet"),
        "{run:?}"
    );
}

/// dev-OAUTH: github.com signs in with Haecceity's own app and no config at all.
#[tokio::test(flavor = "multi_thread")]
async fn github_com_needs_no_config() {
    let p = Project::new();
    let f = FakeForge::start().await;
    f.with(|s| {
        s.client_id = hae_forge::github::GITHUB_COM_CLIENT_ID.to_owned();
        s.expiring = true;
    });
    let run = forge_cmd(&p, &f, &json!({}), &["login", "GitHub.com"], &[]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.stdout, "signed in to github.com as alice\n");
    let code = &f.seen()[0];
    assert_eq!(code.uri, "/login/device/code");
    assert_eq!(
        code.body,
        format!(
            "client_id={}&scope=repo+read%3Aorg",
            hae_forge::github::GITHUB_COM_CLIENT_ID
        )
    );
    assert!(
        p.home
            .path()
            .join("data/hae/forge-auth/github.com/alice.json")
            .exists()
    );
}

/// dev-OAUTH: git's credential prompt for the team clone refreshes an expired device-flow token
/// with Haecceity's own app and stores the rotated pair; a dead refresh token answers nothing.
#[tokio::test(flavor = "multi_thread")]
async fn git_askpass_refreshes_an_expired_sign_in() {
    use hae_fixture_forge::REFRESH_TOKEN;
    let p = Project::new();
    let f = FakeForge::start().await;
    f.with(|s| {
        s.client_id = hae_forge::github::GITHUB_COM_CLIENT_ID.to_owned();
        s.expiring = true;
    });
    let data = p.home.path().join("data/hae");
    let expired = |refresh: &str| {
        hae_forge::auth::save(
            &data,
            &hae_forge::auth::StoredToken {
                host: "github.com".into(),
                login: "alice".into(),
                access_token: "ghu_expired".into(),
                refresh_token: Some(refresh.into()),
                expires_at: Some(1),
                refresh_expires_at: None,
                scope: None,
                refused: false,
            },
        )
        .unwrap();
    };
    expired(REFRESH_TOKEN);
    let run = ask(&p, &f).await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.stdout.trim(), DEVICE_TOKEN);
    let kept = hae_forge::auth::load(&data, "github.com").unwrap();
    assert_eq!(
        kept.refresh_token.as_deref(),
        Some(&*format!("{REFRESH_TOKEN}-1"))
    );
    assert!(kept.expires_at.unwrap() > 1_000_000_000);

    expired("ghr_revoked");
    let run = ask(&p, &f).await;
    assert!(!run.success && run.stdout.is_empty(), "{run:?}");
    assert!(!run.stderr.contains("ghr_revoked"), "{run:?}");
    assert!(hae_forge::auth::load(&data, "github.com").unwrap().refused);
}

/// Asks as the team clone's git does: with the host and a live one-time ticket (T48-016).
async fn ask(p: &Project, f: &FakeForge) -> Run {
    let url = f.url();
    let tickets = p.home.path().join("data/hae/forge-auth/askpass");
    let ticket = hae_team::repo::issue_ticket(&tickets, "github.com").unwrap();
    hae_env(
        p,
        &json!({}),
        &["Password for 'https://x-access-token@github.com': "],
        &[
            ("HAE_GIT_ASKPASS", "github.com"),
            ("HAE_GIT_ASKPASS_TICKET", &ticket.secret),
            ("HAE_FORGE_TEST_URL", url.as_str()),
        ],
    )
    .await
}

/// T48-016: the askpass answers only a caller that holds a live ticket for the host, which only
/// the git process the engine starts is given: no ticket, a made-up one, one for another host
/// and one already dropped (its git has exited) get nothing.
#[tokio::test(flavor = "multi_thread")]
async fn git_askpass_answers_only_a_live_ticket() {
    use hae_team::repo::issue_ticket;
    const TOKEN: &str = "ghu_T48Bticket000000000000000000000000";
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
    let tickets = data.join("forge-auth/askpass");
    let other = issue_ticket(&tickets, "gitlab.com").unwrap();
    let dropped = issue_ticket(&tickets, "github.com").unwrap().secret.clone();
    let live = issue_ticket(&tickets, "github.com").unwrap();
    let made_up = "0".repeat(64);
    let cases = [
        (None, false),
        (Some(made_up.as_str()), false),
        (Some(other.secret.as_str()), false),
        (Some(dropped.as_str()), false),
        (Some(live.secret.as_str()), true),
    ];
    for (i, (ticket, answers)) in cases.into_iter().enumerate() {
        let mut env = vec![("HAE_GIT_ASKPASS", "github.com")];
        env.extend(ticket.map(|t| ("HAE_GIT_ASKPASS_TICKET", t)));
        let run = hae_env(
            &p,
            &json!({}),
            &["Password for 'https://x-access-token@github.com': "],
            &env,
        )
        .await;
        // Never print what came back: on a failure it would be the token.
        assert_eq!(run.stdout.trim() == TOKEN, answers, "case {i}");
        assert_eq!(run.success, answers, "case {i}");
    }
}
