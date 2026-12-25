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

// ---- GT3 (docs/design/V0.3.1.md §3.6): `hae forge login` for a Gitea ----

mod gitea {
    use super::*;
    use hae_fixture_forge::{
        FORGEJO_VERSION, GITEA_ACCESS_TOKEN, GITEA_ALICE_TOKEN, GITEA_CLIENT_ID,
        GITEA_REFRESH_TOKEN,
    };
    use std::io::{BufRead, Write};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// How the test's browser hands the address it ended on back.
    #[derive(Clone, Copy)]
    enum Back {
        /// It reaches the loopback listener.
        Listener,
        /// The person pastes it (`--no-browser`).
        Paste,
    }

    /// The `Location` the authorize address answers (curl, trusting the test root only).
    fn authorize(address: &str) -> String {
        let out = Command::new("curl")
            .args(["-s", "-o", "/dev/null", "-w", "%{redirect_url}", "--cacert"])
            .arg(FakeForge::root_pem_path())
            .arg(address)
            .output()
            .expect("curl");
        String::from_utf8(out.stdout).unwrap()
    }

    fn config_of(f: &FakeForge, allow_private: bool) -> (String, Value) {
        let host = f.url().trim_start_matches("https://").to_owned();
        let config = json!({"forge": {host.clone(): {
            "kind": "gitea",
            "client_id": GITEA_CLIENT_ID,
            "allow_private": allow_private,
            "ca_file": FakeForge::root_pem_path(),
        }}});
        (host, config)
    }

    fn env_of(p: &Project, cmd: &mut Command) {
        cmd.current_dir(&p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", p.home.path())
            // Never a real browser: `true` starts and opens nothing.
            .env("BROWSER", "true");
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, p.home.path().join(dir));
        }
    }

    /// `hae forge login <host> <extra>`, the test playing the browser from the address printed on
    /// stderr. No planted secret appears in either stream.
    async fn login(p: &Project, config: &Value, host: &str, extra: &[&str], back: Back) -> Run {
        let mut cmd = Command::new(BIN);
        env_of(p, &mut cmd);
        cmd.args(["forge", "login", host])
            .args(extra)
            .env("HAE_CONFIG_CONTENT", config.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let run = tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            let mut child = cmd.spawn().unwrap();
            let mut stdin = child.stdin.take();
            let mut stdout = child.stdout.take().unwrap();
            let out = std::thread::spawn(move || {
                let mut s = String::new();
                let _ = std::io::Read::read_to_string(&mut stdout, &mut s);
                s
            });
            let stderr = std::io::BufReader::new(child.stderr.take().unwrap());
            let mut err = String::new();
            for line in stderr.lines() {
                let line = line.unwrap();
                let address = line.trim();
                if address.starts_with("https://") && address.contains("/login/oauth/authorize?") {
                    let to = authorize(address);
                    match back {
                        Back::Listener => {
                            let _ = Command::new("curl")
                                .args(["-s", "-o", "/dev/null", &to])
                                .status();
                        }
                        Back::Paste => {
                            let mut pipe = stdin.take().unwrap();
                            writeln!(pipe, "{to}").unwrap();
                        }
                    }
                }
                err.push_str(&line);
                err.push('\n');
                assert!(start.elapsed() < Duration::from_secs(120), "{err}");
            }
            drop(stdin);
            let status = child.wait().unwrap();
            Run {
                success: status.success(),
                code: status.code(),
                stdout: out.join().unwrap(),
                stderr: err,
                elapsed: start.elapsed(),
            }
        })
        .await
        .unwrap();
        for secret in [GITEA_ACCESS_TOKEN, GITEA_REFRESH_TOKEN, "fake-gitea-code-"] {
            assert!(
                !run.stdout.contains(secret) && !run.stderr.contains(secret),
                "{run:?}"
            );
        }
        run
    }

    async fn forge(p: &Project, config: &Value, args: &[&str]) -> Run {
        let args: Vec<&str> = [&["forge"], args].concat();
        hae_env(p, config, &args, &[("BROWSER", "true")]).await
    }

    fn verifier(f: &FakeForge) -> String {
        let seen = f.seen();
        let exchange = seen
            .iter()
            .find(|s| s.uri == "/login/oauth/access_token")
            .expect("no exchange");
        exchange
            .body
            .split('&')
            .find_map(|kv| kv.strip_prefix("code_verifier="))
            .unwrap()
            .to_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pkce_login_over_tls_then_status_and_logout() {
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        let (host, config) = config_of(&f, true);
        let run = login(&p, &config, &host, &[], Back::Listener).await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stdout
                .starts_with(&format!("signed in to {host} as alice\nThis sign-in can read and write every repository alice can on {host}")),
            "{run:?}"
        );
        assert!(run.stderr.contains("/login/oauth/authorize?"), "{run:?}");
        let v = verifier(&f);
        assert!(!run.stdout.contains(&v) && !run.stderr.contains(&v));

        let file = p
            .home
            .path()
            .join(format!("data/hae/forge-auth/{host}/alice.json"));
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(kept["access_token"], GITEA_ACCESS_TOKEN);
        assert_eq!(kept["refresh_token"], GITEA_REFRESH_TOKEN);
        assert!(kept["refresh_expires_at"].is_null(), "{kept}");

        let run = forge(&p, &config, &["status", "--json"]).await;
        assert!(run.success, "{run:?}");
        let out: Value = serde_json::from_str(run.stdout.trim()).unwrap();
        let row = &out["forges"][0];
        assert_eq!(
            (
                &row["kind"],
                &row["source"],
                &row["allow_private"],
                &row["ca_file"],
                &row["login"]
            ),
            (
                &json!("gitea"),
                &json!("pkce"),
                &json!(true),
                &json!(true),
                &json!("alice")
            ),
            "{out}"
        );
        let run = forge(&p, &config, &["status"]).await;
        assert!(
            run.stdout.starts_with(&format!(
                "{host}  alice  (gitea, sign-in, allow_private, ca_file set, expires in "
            )),
            "{run:?}"
        );
        assert!(!run.stdout.contains(GITEA_ACCESS_TOKEN));

        let cache = p.home.path().join(format!("data/hae/forge-cache/{host}"));
        std::fs::create_dir_all(&cache).unwrap();
        let run = forge(&p, &config, &["logout", &host]).await;
        assert_eq!(run.stdout, format!("signed out of {host}\n"), "{run:?}");
        assert!(!file.parent().unwrap().exists() && !cache.exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_the_opt_in_the_host_rule_says_what_to_add() {
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        let (host, config) = config_of(&f, false);
        let run = forge(&p, &config, &["login", &host]).await;
        assert!(!run.success, "{run:?}");
        assert!(
            run.stderr.contains(&format!(
                "{host} is a private name. If it is your own Gitea, say so in the web page: Settings › Team and forges › {host}"
            )),
            "{run:?}"
        );
        assert!(f.seen().is_empty(), "{:?}", f.seen());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_browser_takes_the_pasted_address() {
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        let (host, config) = config_of(&f, true);
        let run = login(&p, &config, &host, &["--no-browser"], Back::Paste).await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stderr.contains("Open this address in a browser"),
            "{run:?}"
        );
        assert!(
            p.home
                .path()
                .join(format!("data/hae/forge-auth/{host}/alice.json"))
                .exists()
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_forgejo_is_refused_and_nothing_is_written() {
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        f.with(|s| s.gitea.version = FORGEJO_VERSION.to_owned());
        let (host, config) = config_of(&f, true);
        let run = forge(&p, &config, &["login", &host]).await;
        assert!(!run.success, "{run:?}");
        assert!(run.stderr.contains("Forgejo"), "{run:?}");
        assert!(!p.home.path().join("data/hae/forge-auth").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_pat_is_checked_and_a_missing_client_id_is_explained() {
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        let (host, mut config) = config_of(&f, true);
        let run = hae_env(
            &p,
            &config,
            &["forge", "login", &host, "--pat-env", "MY_GITEA"],
            &[("MY_GITEA", GITEA_ALICE_TOKEN)],
        )
        .await;
        assert!(run.success, "{run:?}");
        assert!(run.stdout.contains("signs in as alice"), "{run:?}");
        assert!(!run.stdout.contains(GITEA_ALICE_TOKEN) && !run.stderr.contains(GITEA_ALICE_TOKEN));
        assert!(!p.home.path().join("data/hae/forge-auth").exists());

        config["forge"][&host]
            .as_object_mut()
            .unwrap()
            .remove("client_id");
        let run = forge(&p, &config, &["login", &host]).await;
        assert!(!run.success, "{run:?}");
        assert!(
            run.stderr.contains("Site administration › Applications")
                && run.stderr.contains("--pat-env"),
            "{run:?}"
        );
        assert!(f.seen().iter().all(|s| !s.uri.starts_with("/login/")));
    }
}

/// GT4 (§3.7 item 5): `hae forge check <host>` against the fake Gitea over TLS as
/// `forge."localhost:<port>"`: every row, the `ca_file` advice without the root, the opt-in's
/// sentence without it, a Forgejo's warning, a `ca_file` others may write, the layer each key
/// came from. No token in any output.
mod check {
    use super::*;
    use hae_fixture_forge::{FORGEJO_VERSION, GITEA_ALICE_TOKEN};

    fn config_of(f: &FakeForge, allow_private: bool, ca_file: Option<&str>) -> (String, Value) {
        let host = f.url().trim_start_matches("https://").to_owned();
        let mut entry = json!({"kind": "gitea", "client_id": hae_fixture_forge::GITEA_CLIENT_ID,
                               "allow_private": allow_private});
        if let Some(ca) = ca_file {
            entry["ca_file"] = json!(ca);
        }
        (host.clone(), json!({"forge": {host: entry}}))
    }

    fn root() -> String {
        FakeForge::root_pem_path().display().to_string()
    }

    async fn check(p: &Project, config: &Value, args: &[&str]) -> (Run, Vec<Value>) {
        let args: Vec<&str> = [&["forge", "check"], args, &["--json"]].concat();
        let run = hae_env(p, config, &args, &[]).await;
        assert!(
            !run.stdout.contains(GITEA_ALICE_TOKEN) && !run.stderr.contains(GITEA_ALICE_TOKEN),
            "{run:?}"
        );
        assert!(!run.stdout.contains("BEGIN CERTIFICATE"), "{run:?}");
        let out: Value =
            serde_json::from_str(run.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {run:?}"));
        (run, out["checks"].as_array().unwrap().clone())
    }

    fn level<'a>(rows: &'a [Value], check: &str) -> (&'a str, &'a str) {
        let row = rows
            .iter()
            .find(|r| r["check"] == check)
            .unwrap_or_else(|| panic!("no {check} row: {rows:?}"));
        (
            row["level"].as_str().unwrap(),
            row["detail"].as_str().unwrap(),
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_row_ok_against_the_tls_fake() {
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        gitea_repo(&f, &p.home.path().join("srv"), "alice", "team-knowledge");
        let (host, config) = config_of(&f, true, Some(&root()));
        gitea_sign_in(&p, &host, "alice", GITEA_ALICE_TOKEN, None, None);
        let (run, rows) = check(&p, &config, &[&host, "--repo", "alice/team-knowledge"]).await;
        assert!(run.success, "{run:?}");
        let checks: Vec<&str> = rows.iter().map(|r| r["check"].as_str().unwrap()).collect();
        assert_eq!(
            checks,
            [
                "config",
                "allow_private",
                "ca_file",
                "addresses",
                "tls",
                "version",
                "sign-in",
                "role",
                "git"
            ],
            "{rows:?}"
        );
        assert!(rows.iter().all(|r| r["level"] == "ok"), "{rows:#?}");
        assert_eq!(
            level(&rows, "allow_private").1,
            "set (from HAE_CONFIG_CONTENT)"
        );
        assert!(
            level(&rows, "addresses")
                .1
                .contains("127.0.0.1 (private, allowed by allow_private)"),
            "{rows:?}"
        );
        assert_eq!(level(&rows, "version").1, "Gitea 28.5.0");
        assert_eq!(level(&rows, "sign-in").1, "signed in as alice");
        assert_eq!(
            level(&rows, "role").1,
            "alice is lead on alice/team-knowledge"
        );
        // The ls-remote went through the fake's git routes with the sign-in.
        assert!(
            f.seen().iter().any(
                |s| s.uri.starts_with("/alice/team-knowledge.git/info/refs") && s.status == 200
            ),
            "{:?}",
            f.seen()
        );
        // The text form: one line per row, the same words.
        let text = hae_env(&p, &config, &["forge", "check", &host], &[]).await;
        assert!(text.success, "{text:?}");
        assert!(
            text.stdout
                .starts_with("ok    config: kind gitea, client id set\n"),
            "{text:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_is_wrong_is_named() {
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        // No root: the TLS row names ca_file, and the command fails.
        let (host, config) = config_of(&f, true, None);
        let (run, rows) = check(&p, &config, &[&host]).await;
        assert_eq!(run.code, Some(1), "{run:?}");
        let (lvl, detail) = level(&rows, "tls");
        assert_eq!(lvl, "fail");
        assert!(
            detail.contains(&format!(
                "Settings › Team and forges › {host} › It uses our own certificate"
            )),
            "{detail}"
        );
        assert!(
            rows.iter().all(|r| r["check"] != "version"),
            "stops at TLS: {rows:?}"
        );
        // No opt-in: the sentence that names allow_private, and nothing reaches the fake.
        let before = f.seen().len();
        let (host, config) = config_of(&f, false, Some(&root()));
        let (run, rows) = check(&p, &config, &[&host]).await;
        assert_eq!(run.code, Some(1));
        let (lvl, detail) = level(&rows, "addresses");
        assert_eq!(lvl, "fail");
        assert!(detail.contains("It is on my own network"), "{detail}");
        assert_eq!(f.seen().len(), before);
        // No entry at all.
        let (run, rows) = check(&p, &json!({}), &[&host]).await;
        assert_eq!(run.code, Some(1));
        assert_eq!(level(&rows, "config").0, "fail");
        // A Forgejo: a warning, not a failure; not signed in: a warning.
        f.with(|s| s.gitea.version = FORGEJO_VERSION.to_owned());
        let (host, config) = config_of(&f, true, Some(&root()));
        let (run, rows) = check(&p, &config, &[&host]).await;
        assert!(run.success, "{run:?}");
        let (lvl, detail) = level(&rows, "version");
        assert_eq!(lvl, "warn");
        assert!(
            detail.contains("a Forgejo") && detail.contains("--pat-env"),
            "{detail}"
        );
        assert_eq!(level(&rows, "sign-in").0, "warn");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_ca_file_others_may_write_and_the_layers_named() {
        use std::os::unix::fs::PermissionsExt;
        let p = Project::new();
        let f = FakeForge::start_tls().await;
        let loose = p.home.path().join("roots/root.pem");
        std::fs::create_dir_all(loose.parent().unwrap()).unwrap();
        std::fs::copy(FakeForge::root_pem_path(), &loose).unwrap();
        std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o666)).unwrap();
        // allow_private in the user's own file, ca_file in HAE_CONFIG_CONTENT.
        let (host, _) = config_of(&f, true, None);
        let user = p.home.path().join("config/hae/hae.jsonc");
        std::fs::create_dir_all(user.parent().unwrap()).unwrap();
        std::fs::write(
            &user,
            json!({"forge": {&host: {"kind": "gitea", "allow_private": true, "client_id": "x"}}})
                .to_string(),
        )
        .unwrap();
        let content = json!({"forge": {&host: {"ca_file": loose.display().to_string()}}});
        let (run, rows) = check(&p, &content, &[&host]).await;
        assert!(run.success, "{run:?}");
        let (lvl, detail) = level(&rows, "ca_file");
        assert_eq!(lvl, "warn", "{rows:?}");
        assert!(
            detail.contains("other users can write")
                && detail.contains("(from HAE_CONFIG_CONTENT)"),
            "{detail}"
        );
        let (lvl, detail) = level(&rows, "allow_private");
        assert_eq!(lvl, "ok");
        assert!(detail.ends_with("config/hae/hae.jsonc)"), "{detail}");
        // A key file as ca_file is refused by name, its content never shown.
        let key = p.home.path().join("roots/key.pem");
        std::fs::write(
            &key,
            // Split so no secret scanner sees a whole key; the value is unchanged.
            concat!(
                "-----BEGIN PRIVATE ",
                "KEY-----\nplanted-key-body\n-----END PRIVATE KEY-----\n"
            ),
        )
        .unwrap();
        let content = json!({"forge": {&host: {"ca_file": key.display().to_string()}}});
        let (run, rows) = check(&p, &content, &[&host]).await;
        assert_eq!(run.code, Some(1));
        let (lvl, detail) = level(&rows, "ca_file");
        assert_eq!(lvl, "fail");
        assert!(
            detail.contains("private key") && !run.stdout.contains("planted-key-body"),
            "{detail}"
        );
    }
}

/// T58-005: with a proxy variable set, an opted-in host's git connects directly.
#[tokio::test(flavor = "multi_thread")]
async fn git_for_an_opted_in_host_ignores_the_proxy() {
    use hae_fixture_forge::{FakeForge, GITEA_ALICE_TOKEN, GITEA_CLIENT_ID};
    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = proxy.local_addr().unwrap();
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = hits.clone();
    tokio::spawn(async move {
        while let Ok((_, _)) = proxy.accept().await {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });
    let p = Project::new();
    let f = FakeForge::start_tls().await;
    gitea_repo(&f, &p.home.path().join("srv"), "alice", "team-knowledge");
    let host = f.url().trim_start_matches("https://").to_owned();
    gitea_sign_in(&p, &host, "alice", GITEA_ALICE_TOKEN, None, None);
    let entry = json!({"kind": "gitea", "client_id": GITEA_CLIENT_ID, "allow_private": true,
                       "ca_file": FakeForge::root_pem_path()});
    let run = hae_env(
        &p,
        &json!({"forge": {&host: entry}}),
        &["forge", "check", &host, "--repo", "alice/team-knowledge"],
        &[("HTTPS_PROXY", &format!("http://{addr}"))],
    )
    .await;
    assert!(
        run.stdout.contains("ok    git"),
        "{}{}",
        run.stdout,
        run.stderr
    );
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);
}
