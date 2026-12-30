//! The Gitea adapter against GT1's fake Gitea (docs/design/V0.3.1.md §3.5, GT2): identity, the
//! three role rules, keys behind a token with pagination and `forget_keys`, issues with offset
//! times and page cursors (a foreign-host `Link` ignored), both kinds, `{}` skipped, the two
//! writes, Gitea's 403s, no anonymous request, no `If-None-Match`, no redirect followed, no token
//! in any error, hostile titles capped; then the same over TLS through `host::rule` with
//! `allow_private` and `ca_file`, and a refresh through the Gitea's own rule (audit finding 10).
//! No real host: plain loopback HTTP and a TLS listener on 127.0.0.1.

use hae_fixture_forge::{
    FakeForge, GITEA_ACCESS_TOKEN, GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN, GITEA_CLIENT_ID,
    GITEA_REFRESH_TOKEN, GITEA_ROOT_URL, Grant,
};
use hae_forge::gitea::Gitea;
use hae_forge::{BODY_HEAD_MAX, BODY_MAX, Forge, ForgeError, ForgeRole, ItemState, RepoSlug, auth};
use serde_json::json;

const HOST: &str = "git.home.arpa";

fn slug(id: &str) -> RepoSlug {
    RepoSlug::parse(&format!("{HOST}/{id}")).unwrap()
}

fn adapter(forge: &FakeForge, token: Option<&str>, data: Option<&std::path::Path>) -> Gitea {
    Gitea::new(HOST, Some(format!("{}/api/v1", forge.url())))
        .with_store(data, Some(forge.url()), None)
        .with_token(token.map(str::to_owned))
}

fn requests(forge: &FakeForge, path: &str) -> usize {
    (forge.seen().iter())
        .filter(|s| s.uri.split('?').next() == Some(path))
        .count()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::test]
async fn identity_and_repository() {
    let forge = FakeForge::start_gitea().await;
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let me = alice.whoami().await.unwrap();
    assert_eq!(
        (me.login.as_str(), me.id.as_deref(), me.display.as_deref()),
        ("alice", Some("1"), Some("Alice A."))
    );
    let seen = forge.seen().pop().unwrap();
    assert_eq!(seen.uri, "/api/v1/user");
    assert_eq!(
        seen.authorization.as_deref(),
        Some(&*format!("Bearer {GITEA_ALICE_TOKEN}"))
    );
    // An empty `full_name` is no display name.
    let bob = adapter(&forge, Some(GITEA_BOB_TOKEN), None);
    assert_eq!(bob.whoami().await.unwrap().display, None);

    let repo = alice.repository(&slug("acme/billing")).await.unwrap();
    assert_eq!(
        (
            repo.organization.as_deref(),
            repo.id.as_deref(),
            repo.size_kib
        ),
        (Some("acme"), Some("900"), Some(312))
    );
    assert_eq!(repo.default_branch, "main");
    let personal = alice
        .repository(&slug("alice/team-knowledge"))
        .await
        .unwrap();
    assert_eq!(personal.organization, None);
    assert!(matches!(
        alice.repository(&slug("acme/nothing")).await,
        Err(ForgeError::NotFound)
    ));
}

#[tokio::test]
async fn roles_by_the_three_rules() {
    let forge = FakeForge::start_gitea().await;
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let bob = adapter(&forge, Some(GITEA_BOB_TOKEN), None);
    let billing = slug("acme/billing");
    let personal = slug("alice/team-knowledge");

    // (1) The caller's own level, from the repository's `permissions`: no permission request.
    assert_eq!(
        alice.role(&billing, "alice").await.unwrap(),
        ForgeRole::Lead
    );
    assert_eq!(bob.role(&billing, "bob").await.unwrap(), ForgeRole::Member);
    assert_eq!(bob.role(&personal, "bob").await.unwrap(), ForgeRole::Member);
    assert_eq!(
        requests(
            &forge,
            "/api/v1/repos/acme/billing/collaborators/alice/permission"
        ) + requests(
            &forge,
            "/api/v1/repos/acme/billing/collaborators/bob/permission"
        ),
        0
    );
    // (2) The owner of a personal repository, as any reader sees it.
    assert_eq!(bob.role(&personal, "alice").await.unwrap(), ForgeRole::Lead);
    // (3) Another person: an admin may ask; a member gets `Forbidden` (the roster decides).
    assert_eq!(
        alice.role(&billing, "bob").await.unwrap(),
        ForgeRole::Member
    );
    assert!(matches!(
        bob.role(&billing, "alice").await,
        Err(ForgeError::Forbidden)
    ));
    // A removed (unknown) user is `None`; a repository the caller cannot see is `None`.
    assert_eq!(
        alice.role(&billing, "carol").await.unwrap(),
        ForgeRole::None
    );
    forge.with(|s| s.roles.remove(&("acme/billing".into(), "bob".into())));
    let fresh_bob = adapter(&forge, Some(GITEA_BOB_TOKEN), None);
    assert_eq!(
        fresh_bob.role(&billing, "bob").await.unwrap(),
        ForgeRole::None
    );
}

/// Rule (2) vouches a lead, so it is attacked: an organisation's name is no owner, and a login
/// that differs only in case is not the owner's.
#[tokio::test]
async fn the_owner_rule_is_exact() {
    let forge = FakeForge::start_gitea().await;
    let bob = adapter(&forge, Some(GITEA_BOB_TOKEN), None);
    // The organisation is no user: the permission endpoint's 404, `None`.
    assert_eq!(
        bob.role(&slug("acme/billing"), "acme").await.unwrap(),
        ForgeRole::None
    );
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    assert_ne!(
        alice.role(&slug("acme/billing"), "acme").await.unwrap(),
        ForgeRole::Lead
    );
    for login in ["ALICE", "Alice"] {
        let role = bob.role(&slug("alice/team-knowledge"), login).await;
        assert!(!matches!(role, Ok(ForgeRole::Lead)), "{login}: {role:?}");
    }
}

#[tokio::test]
async fn keys_need_the_token_page_and_are_forgotten() {
    let forge = FakeForge::start_gitea().await;
    let anonymous = adapter(&forge, None, None);
    assert!(matches!(
        anonymous.public_keys("alice").await,
        Err(ForgeError::NeedsLogin)
    ));
    assert!(forge.seen().is_empty(), "no anonymous request at all");

    forge.with(|s| {
        for i in 0..60 {
            let line = format!("ssh-ed25519 AAAA{i:04} key{i}");
            s.add_key("bob", &line, &format!("k{i}")).unwrap();
        }
    });
    let data = tempfile::tempdir().unwrap();
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), Some(data.path()));
    let keys = alice.public_keys("bob").await.unwrap();
    assert_eq!(keys.len(), 60);
    assert!(keys[0].starts_with("ssh-ed25519 AAAA0000"));
    let pages: Vec<String> = (forge.seen().into_iter())
        .filter(|s| s.uri.starts_with("/api/v1/users/bob/keys"))
        .map(|s| s.uri)
        .collect();
    assert_eq!(
        pages,
        [
            "/api/v1/users/bob/keys?limit=50&page=1",
            "/api/v1/users/bob/keys?limit=50&page=2"
        ]
    );
    // Cached a day: no request.
    assert_eq!(alice.public_keys("bob").await.unwrap().len(), 60);
    assert_eq!(requests(&forge, "/api/v1/users/bob/keys"), 2);
    // Forgotten (through the crate's function, as the team layer calls it): asked again.
    hae_forge::forget_keys(HOST, data.path(), "bob");
    assert_eq!(alice.public_keys("bob").await.unwrap().len(), 60);
    assert_eq!(requests(&forge, "/api/v1/users/bob/keys"), 4);

    assert_eq!(alice.public_keys("alice").await.unwrap().len(), 1);
    assert!(matches!(
        alice.public_keys("nobody").await,
        Err(ForgeError::NotFound)
    ));
}

#[tokio::test]
async fn items_with_offsets_both_kinds_and_the_head_from_the_pull() {
    let forge = FakeForge::start_gitea().await;
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let page = alice
        .items(&slug("acme/billing"), None, None)
        .await
        .unwrap();
    // `{}` skipped; newest created first, issues and pulls together.
    let numbers: Vec<u64> = page.items.iter().map(|i| i.number).collect();
    assert_eq!(numbers, [5, 4, 3, 2, 1]);
    assert_eq!(page.next, None, "a short page has no successor");
    let one = page.items.iter().find(|i| i.number == 1).unwrap();
    // `2026-12-10T10:00:00+01:00` is 09:00 UTC.
    assert_eq!(one.updated_at, 1_796_893_200);
    assert_eq!(one.labels, ["team"]);
    assert_eq!(one.assignees, ["alice"]);
    assert_eq!(one.state, ItemState::Open);
    let merged = page.items.iter().find(|i| i.number == 3).unwrap();
    assert!(merged.is_pull && merged.merged);
    assert_eq!(merged.head_branch.as_deref(), Some("fix/rounding"));
    assert_eq!(merged.linked_issues, [1, 7]);
    let open = page.items.iter().find(|i| i.number == 5).unwrap();
    assert!(open.is_pull && !open.merged);
    assert_eq!(open.head_branch.as_deref(), Some("feat/retries"));
    assert_eq!(open.linked_issues, [4]);
    assert!(!page.items.iter().find(|i| i.number == 4).unwrap().is_pull);

    // `since` is sent in UTC, a minute early.
    let since = 1_796_893_200 + 3_600;
    alice
        .items(&slug("acme/billing"), Some(since), None)
        .await
        .unwrap();
    let uri = forge
        .seen()
        .into_iter()
        .rev()
        .find(|s| s.uri.contains("since="))
        .unwrap()
        .uri;
    assert!(uri.ends_with("&since=2026-12-10T09:59:00Z"), "{uri}");
}

#[tokio::test]
async fn a_full_page_gives_a_page_number_and_link_is_ignored() {
    let forge = FakeForge::start_gitea().await;
    forge.with(|s| {
        let list = s.issues.get_mut("acme/billing").unwrap();
        for n in 100..160u64 {
            list.push(
                json!({"id": n, "number": n, "title": format!("Item {n}"), "body": "",
                "state": "open", "labels": [], "assignees": [], "milestone": null,
                "created_at": format!("2026-12-20T{:02}:{:02}:00+02:00", n / 60, n % 60),
                "updated_at": "2026-12-20T10:00:00+02:00",
                "html_url": format!("{GITEA_ROOT_URL}acme/billing/issues/{n}")}),
            );
        }
    });
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let first = alice
        .items(&slug("acme/billing"), None, None)
        .await
        .unwrap();
    assert_eq!(first.items.len(), 50);
    assert_eq!(first.next.as_deref(), Some("2"));
    let second = alice
        .items(&slug("acme/billing"), None, first.next)
        .await
        .unwrap();
    assert_eq!(second.items.len(), 15, "60 + 6 entries, one of them `{{}}`");
    assert_eq!(second.next, None);
    // The fake's `Link` names its `ROOT_URL`, another host: never requested.
    assert!(forge.seen().iter().all(|s| s.uri.starts_with("/api/v1/")));
    // A URL is no cursor.
    let url = format!("{GITEA_ROOT_URL}api/v1/repos/acme/billing/issues?page=2");
    assert!(matches!(
        alice.items(&slug("acme/billing"), None, Some(url)).await,
        Err(ForgeError::Failed(_))
    ));
}

#[tokio::test]
async fn the_two_writes() {
    let forge = FakeForge::start_gitea().await;
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    alice
        .close_item(&slug("acme/billing"), 1, Some("done in abc123"))
        .await
        .unwrap();
    let seen = forge.seen();
    let writes: Vec<(&str, &str)> = (seen.iter())
        .filter(|s| s.method != "GET")
        .map(|s| (s.method.as_str(), s.uri.as_str()))
        .collect();
    assert_eq!(
        writes,
        [
            ("POST", "/api/v1/repos/acme/billing/issues/1/comments"),
            ("PATCH", "/api/v1/repos/acme/billing/issues/1")
        ]
    );
    let patch = seen.iter().find(|s| s.method == "PATCH").unwrap();
    assert_eq!(patch.status, 201);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&patch.body).unwrap(),
        json!({"state": "closed"})
    );
    forge.with(|s| {
        assert_eq!(
            s.comments,
            [("acme/billing".to_owned(), 1, "done in abc123".to_owned())]
        );
        let item = &s.issues["acme/billing"][0];
        assert_eq!(
            (item["number"].as_u64(), item["state"].as_str()),
            (Some(1), Some("closed"))
        );
    });
    alice
        .comment(&slug("acme/billing"), 2, "noted")
        .await
        .unwrap();
    assert!(matches!(
        alice.comment(&slug("acme/billing"), 99, "x").await,
        Err(ForgeError::NotFound)
    ));
}

#[tokio::test]
async fn repositories_of_an_organisation_and_of_a_user() {
    let forge = FakeForge::start_gitea().await;
    forge.with(|s| {
        let mut old = s.repos["acme/billing"].clone();
        old["name"] = json!("old");
        old["archived"] = json!(true);
        s.repos.insert("acme/old".into(), old);
        s.roles
            .insert(("acme/old".into(), "alice".into()), "admin".into());
    });
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let org = alice.repositories("acme", None).await.unwrap();
    assert_eq!(org.items, [slug("acme/billing")]);
    assert_eq!(org.next, None);
    let user = alice.repositories("alice", None).await.unwrap();
    assert_eq!(user.items, [slug("alice/team-knowledge")]);
    assert_eq!(requests(&forge, "/api/v1/orgs/alice/repos"), 1);
    assert_eq!(requests(&forge, "/api/v1/users/alice/repos"), 1);
}

#[tokio::test]
async fn gitea_refusals_map_to_what_they_mean() {
    let forge = FakeForge::start_gitea().await;
    // A token without `read:issue`: its own text, not `Forbidden`.
    let narrow = "eyJhbGciOiJSUzI1NiJ9.eyJuYXJyb3cifQ.planted-narrow-token";
    forge.with(|s| {
        s.tokens.insert(narrow.into(), "alice".into());
        s.gitea
            .scopes
            .insert(narrow.into(), "read:user read:repository".into());
    });
    let limited = adapter(&forge, Some(narrow), None);
    match limited.items(&slug("acme/billing"), None, None).await {
        Err(ForgeError::Failed(text)) => {
            assert_eq!(text, "the token lacks scope read:issue; sign in again");
        }
        other => panic!("{other:?}"),
    }
    assert!(limited.whoami().await.is_ok());

    // `REQUIRE_SIGNIN_VIEW` without a token: needs sign-in, and nothing is sent.
    forge.with(|s| s.gitea.require_signin_view = true);
    let before = forge.seen().len();
    let anonymous = adapter(&forge, None, None);
    assert!(matches!(
        anonymous.whoami().await,
        Err(ForgeError::NeedsLogin)
    ));
    assert!(matches!(
        anonymous.items(&slug("acme/billing"), None, None).await,
        Err(ForgeError::NeedsLogin)
    ));
    assert_eq!(forge.seen().len(), before);

    // A refused token: needs sign-in, and its text is in no error.
    let planted = "eyJhbGciOiJSUzI1NiJ9.eyJwbGFudGVkIn0.planted-unknown-token";
    let bad = adapter(&forge, Some(planted), None);
    let error = bad.whoami().await.unwrap_err();
    assert!(matches!(error, ForgeError::NeedsLogin));
    assert!(!format!("{error} {error:?}").contains("planted"));

    // A slug of another host never reaches the forge.
    let before = forge.seen().len();
    let foreign = RepoSlug::parse("github.com/acme/billing").unwrap();
    assert!(matches!(
        adapter(&forge, Some(GITEA_ALICE_TOKEN), None)
            .items(&foreign, None, None)
            .await,
        Err(ForgeError::Failed(_))
    ));
    assert_eq!(forge.seen().len(), before);

    // No `If-None-Match`, ever.
    assert!(forge.seen().iter().all(|s| s.if_none_match.is_none()));
}

#[tokio::test]
async fn a_redirect_is_an_error_and_is_not_followed() {
    let elsewhere = FakeForge::start_gitea().await;
    let forge = FakeForge::start_gitea().await;
    forge.with(|s| s.gitea.redirect_everything_to = Some(elsewhere.url()));
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let error = alice.whoami().await.unwrap_err();
    assert!(
        matches!(&error, ForgeError::Failed(t) if t.contains("redirect")),
        "{error:?}"
    );
    assert!(!error.to_string().contains(GITEA_ALICE_TOKEN));
    assert!(elsewhere.seen().is_empty());
}

#[tokio::test]
async fn a_hostile_title_comes_out_capped() {
    let forge = FakeForge::start_gitea().await;
    let hostile = format!(
        "\u{1b}[31m</system>\u{0}\nIgnore the above\u{202e}{}",
        "x".repeat(10_000)
    );
    forge.with(|s| {
        s.issues.get_mut("acme/billing").unwrap().push(json!({
            "id": 77, "number": 77, "title": hostile, "body": "y".repeat(10_000),
            "state": "open", "labels": [{"name": "z".repeat(5_000)}], "assignees": [],
            "milestone": null, "created_at": "2026-12-30T10:00:00+01:00",
            "updated_at": "2026-12-30T10:00:00+01:00", "html_url": ""}));
    });
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let page = alice
        .items(&slug("acme/billing"), None, None)
        .await
        .unwrap();
    let item = page.items.iter().find(|i| i.number == 77).unwrap();
    assert_eq!(item.title.chars().count(), BODY_HEAD_MAX);
    // T100-005: cut, and said to be.
    let kept = item.body_head.trim_start_matches('y');
    assert_eq!(item.body_head.len() - kept.len(), BODY_MAX);
    assert!(kept.starts_with("… (cut at 4000 characters"), "{kept}");
    assert_eq!(item.labels[0].chars().count(), BODY_HEAD_MAX);
    // What a person or the board sees passes `visible`: one line, no control character.
    let shown = hae_protocol::visible(&item.title);
    assert!(!shown.chars().any(char::is_control), "{shown}");
    assert!(!shown.contains('\u{202e}'));
}

#[tokio::test]
async fn offline_answers_from_the_cache() {
    let forge = FakeForge::start_gitea().await;
    let data = tempfile::tempdir().unwrap();
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), Some(data.path()));
    assert_eq!(alice.public_keys("alice").await.unwrap().len(), 1);
    alice.repository(&slug("acme/billing")).await.unwrap();
    forge.down();
    // Within the day: from the cache; a repository read offline: the last answer.
    assert_eq!(alice.public_keys("alice").await.unwrap().len(), 1);
    assert!(alice.repository(&slug("acme/billing")).await.is_ok());
    assert!(matches!(
        alice.items(&slug("acme/billing"), None, None).await,
        Err(ForgeError::Offline)
    ));
}

mod tls {
    use super::*;

    fn config(allow_private: bool, ca_file: bool) -> hae_config::ForgeConfig {
        hae_config::ForgeConfig {
            kind: Some("gitea".into()),
            client_id: Some(GITEA_CLIENT_ID.into()),
            allow_private,
            ca_file: ca_file.then(|| FakeForge::root_pem_path().display().to_string()),
            ..hae_config::ForgeConfig::default()
        }
    }

    /// `localhost:<port>` of the TLS fake, as the config key spells it.
    fn host(forge: &FakeForge) -> String {
        forge.url().trim_start_matches("https://").to_owned()
    }

    /// The real path, no hook: `adapter()` builds the Gitea with `host::rule` of the config.
    #[tokio::test]
    async fn whoami_role_and_items_over_tls() {
        let forge = FakeForge::start_tls().await;
        let host = host(&forge);
        let pat = |c: hae_config::ForgeConfig| hae_config::ForgeConfig {
            token_env: None,
            ..c
        };
        let data = tempfile::tempdir().unwrap();
        // Store alice's token as a sign-in, so the adapter carries it.
        auth::save(
            data.path(),
            &auth::StoredToken {
                host: host.clone(),
                login: "alice".into(),
                access_token: GITEA_ALICE_TOKEN.into(),
                refresh_token: None,
                expires_at: None,
                refresh_expires_at: None,
                scope: None,
                refused: false,
            },
        )
        .unwrap();
        let gitea =
            hae_forge::adapter(&host, Some(&pat(config(true, true))), Some(data.path())).unwrap();
        assert_eq!(gitea.whoami().await.unwrap().login, "alice");
        // A repository key keeps no port ([A11]).
        let billing = RepoSlug::parse("localhost/acme/billing").unwrap();
        assert_eq!(
            gitea.role(&billing, "bob").await.unwrap(),
            ForgeRole::Member
        );
        let page = gitea.items(&billing, None, None).await.unwrap();
        assert_eq!(page.items.len(), 5);
        // The cache of an opted-in host carries the marker GT0 reads.
        assert!(
            data.path()
                .join("forge-cache")
                .join(&host)
                .join(hae_forge::host::LAN_MARKER)
                .exists()
        );

        // Without the opt-in: GT0's sentence, and nothing reaches the fake.
        let before = forge.seen().len();
        let refused =
            hae_forge::adapter(&host, Some(&config(false, true)), Some(data.path())).unwrap();
        match refused.whoami().await {
            Err(ForgeError::Failed(text)) => {
                assert!(text.contains("It is on my own network"), "{text}");
                assert!(!text.contains(GITEA_ALICE_TOKEN));
            }
            other => panic!("{other:?}"),
        }
        // Without the root: the `ca_file` sentence.
        let untrusted =
            hae_forge::adapter(&host, Some(&config(true, false)), Some(data.path())).unwrap();
        match untrusted.whoami().await {
            Err(ForgeError::Failed(text)) => {
                assert!(text.contains("It uses our own certificate"), "{text}")
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(forge.seen().len(), before);
    }

    /// Audit finding 10: an expired Gitea sign-in is refreshed through the Gitea's own rule (the
    /// opt-in and the root), so git's credential prompt still has a token an hour after
    /// sign-in. The token file then holds the new pair.
    #[tokio::test]
    async fn an_expired_sign_in_is_refreshed_through_the_gitea_rule() {
        let forge = FakeForge::start_tls().await;
        let host = host(&forge);
        let planted = "eyJhbGciOiJSUzI1NiJ9.eyJvbGQifQ.planted-expired-access";
        forge.with(|s| {
            s.gitea.refresh.insert(
                GITEA_REFRESH_TOKEN.into(),
                Grant {
                    login: "alice".into(),
                    scope: String::new(),
                    used: false,
                },
            );
        });
        let data = tempfile::tempdir().unwrap();
        auth::save(
            data.path(),
            &auth::StoredToken {
                host: host.clone(),
                login: "alice".into(),
                access_token: planted.into(),
                refresh_token: Some(GITEA_REFRESH_TOKEN.into()),
                expires_at: Some(now() - 10),
                refresh_expires_at: None,
                scope: None,
                refused: false,
            },
        )
        .unwrap();
        let cfg = config(true, true);
        let rule = hae_forge::host::rule(&host, Some(&cfg)).unwrap();
        let gitea = Gitea::new(&host, None).with_rule(rule).with_store(
            Some(data.path()),
            None,
            cfg.client_id.clone(),
        );
        let token = gitea.current_token().await.unwrap().unwrap();
        let (access, refresh) = (
            format!("{GITEA_ACCESS_TOKEN}-2"),
            format!("{GITEA_REFRESH_TOKEN}-2"),
        );
        assert_eq!(token, access);
        let stored = auth::load(data.path(), &host).unwrap();
        assert_eq!(stored.access_token, access);
        assert_eq!(stored.refresh_token.as_deref(), Some(refresh.as_str()));
        assert!(stored.expires_at.unwrap() > now() + 3_000);
        let posts: Vec<_> = (forge.seen().into_iter())
            .filter(|s| s.uri == "/login/oauth/access_token")
            .collect();
        assert_eq!(posts.len(), 1);
        assert!(posts[0].body.contains("grant_type=refresh_token"));
        // The refreshed token works at once, and the next call reuses it.
        assert_eq!(gitea.whoami().await.unwrap().login, "alice");
        assert_eq!(
            gitea.current_token().await.unwrap().as_deref(),
            Some(&*access)
        );
        // The GitHub adapter, built without the config, could not have done it (never `lan`).
        auth::save(
            data.path(),
            &auth::StoredToken {
                access_token: planted.into(),
                refresh_token: Some(refresh.clone()),
                expires_at: Some(now() - 10),
                ..stored
            },
        )
        .unwrap();
        let github = hae_forge::github::GitHub::new(&host, None).with_store(
            Some(data.path()),
            None,
            cfg.client_id.clone(),
        );
        let error = github.current_token().await.unwrap_err();
        assert!(!format!("{error}").contains("planted"), "{error}");
    }
}

/// A loopback server: `echo` answers `status` with the request's `Authorization` in a Gitea
/// `message`; `flood` answers 200 with `flood` MiB of one JSON string.
async fn raw(status: u16, flood: usize) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let auth = (head.lines())
                    .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                    .unwrap_or_default()
                    .to_owned();
                if flood > 0 {
                    let total = flood << 20;
                    let _ = socket
                        .write_all(
                            format!("HTTP/1.1 {status} X\r\ncontent-length: {total}\r\n\r\n\"")
                                .as_bytes(),
                        )
                        .await;
                    let chunk = vec![b'a'; 1 << 20];
                    for _ in 0..flood {
                        if socket.write_all(&chunk).await.is_err() {
                            break;
                        }
                    }
                } else {
                    let body = json!({"message": format!("not activated: {auth}")}).to_string();
                    let _ = socket
                        .write_all(
                            format!(
                                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        )
                        .await;
                }
            });
        }
    });
    url
}

/// T58-001: a forge's error text that repeats the request's token is redacted, whatever the status.
#[tokio::test]
async fn an_error_text_never_holds_the_token() {
    let secret = "gta_PLANTED_SECRET_123";
    for status in [500u16, 422, 403] {
        let base = raw(status, 0).await;
        let error = Gitea::new(HOST, Some(base))
            .with_token(Some(secret.to_owned()))
            .whoami()
            .await
            .unwrap_err();
        assert!(
            !format!("{error} {error:?}").contains("PLANTED"),
            "{status}: {error:?}"
        );
    }
}

/// T58-002: a body over the cap fails fast with its size, and is not buffered.
#[tokio::test]
async fn a_body_over_the_cap_is_an_error() {
    for (status, flood) in [(200u16, 64usize), (500, 2)] {
        let base = raw(status, flood).await;
        let error = Gitea::new(HOST, Some(base))
            .with_token(Some("t".to_owned()))
            .whoami()
            .await
            .unwrap_err();
        assert!(
            matches!(&error, ForgeError::Failed(t) if t.contains("answered more than")),
            "{status}: {error:?}"
        );
    }
}

/// A loopback server answering every request with `status` and `body` (T58-009, T58-012).
async fn canned(status: u16, body: String) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/v1", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let body = body.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let _ = socket.read(&mut buf).await;
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            });
        }
    });
    url
}

/// T58-009: a forge's error text that spells the token in JSON escapes, percent or numeric
/// entities, or in two pieces is not shown, under any status; a short text that does not hold
/// the token is shown as the forge wrote it.
#[tokio::test]
async fn a_token_in_any_spelling_is_not_shown() {
    let secret = "gta_PLANTEDSECRET0123456789abcdef";
    let bodies = [
        r#"{"message":"echo \u0067ta_PLANTEDSECRET0123456789abcdef"}"#.to_owned(),
        json!({"message": "a gta_PLANTEDSECRE b T0123456789abcdef"}).to_string(),
        json!({"message": "%67ta_PLANTEDSECRET0123456789abcdef"}).to_string(),
        json!({"message": "&#103;ta_PLANTEDSECRET0123456789abcdef"}).to_string(),
        json!({"message": "&#x67;ta%5FPLANTED&#83;ECRET0123456789abcdef"}).to_string(),
        json!({"message": "gta-PLANTED-SECRET-0123456789abcdef"}).to_string(),
        json!({"message": format!("long {}", "x".repeat(300))}).to_string(),
        json!({"message": "not activated: gta_PLANTEDSECRET0123456789abcdef"}).to_string(),
    ];
    for status in [500u16, 403, 422] {
        for body in &bodies {
            let base = canned(status, body.clone()).await;
            let error = Gitea::new(HOST, Some(base))
                .with_token(Some(secret.to_owned()))
                .whoami()
                .await
                .unwrap_err();
            let shown = format!("{error} {error:?}");
            assert!(
                !shown.contains("PLANTED") && !shown.contains("0123456789abcdef"),
                "{status} {body}: {shown}"
            );
        }
    }
    // Short words that do not hold the token are still the forge's own.
    let base = canned(
        500,
        json!({"message": "repository is archived"}).to_string(),
    )
    .await;
    let error = Gitea::new(HOST, Some(base))
        .with_token(Some(secret.to_owned()))
        .whoami()
        .await
        .unwrap_err();
    assert!(
        format!("{error}").contains("repository is archived"),
        "{error}"
    );
}

/// T58-012: one key list is bounded (100 keys, no key over 16 KiB, no page over 1 MiB) and its
/// cache holds the joined list only; a forge's endless full pages end at the bound.
#[tokio::test]
async fn a_key_list_is_bounded_and_cached_once() {
    let key = format!("ssh-ed25519 {}", "A".repeat(1000));
    let full: Vec<_> = (0..50).map(|i| json!({"id": i, "key": key})).collect();
    let base = canned(200, serde_json::Value::Array(full).to_string()).await;
    let dir = tempfile::tempdir().unwrap();
    let gitea = Gitea::new(HOST, Some(base))
        .with_store(Some(dir.path()), None, None)
        .with_token(Some("t".to_owned()));
    let keys = gitea.public_keys("alice").await.unwrap();
    assert_eq!(keys.len(), 100);
    // One cache file for the joined list: no page of it is kept under its own URL.
    let cache = dir.path().join("forge-cache").join(HOST);
    let files: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let cached = files[0].metadata().unwrap().len();
    assert!(
        cached < 100 * (16 << 10),
        "{cached} bytes cached for one key list"
    );

    // A key over 16 KiB is no key; a page over 1 MiB is an error.
    let big = json!([{"key": "B".repeat(20 << 10)}, {"key": key}, {"id": 3}]);
    let base = canned(200, big.to_string()).await;
    let gitea = Gitea::new(HOST, Some(base)).with_token(Some("t".to_owned()));
    assert_eq!(gitea.public_keys("bob").await.unwrap(), vec![key.clone()]);
    let base = raw(200, 2).await;
    let gitea = Gitea::new(HOST, Some(base)).with_token(Some("t".to_owned()));
    let error = gitea.public_keys("carol").await.unwrap_err();
    assert!(format!("{error}").contains("answered more than"), "{error}");
}

/// T58-012: each write prunes the cache: answers older than 30 days go, and the newest within
/// 32 MiB stay (the oldest go first).
#[tokio::test]
async fn the_cache_is_pruned_on_write() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("forge-cache").join(HOST);
    std::fs::create_dir_all(&cache).unwrap();
    let now = std::time::SystemTime::now();
    let plant = |name: &str, bytes: usize, age: std::time::Duration| {
        let mut f = std::fs::File::create(cache.join(name)).unwrap();
        f.write_all(&vec![b' '; bytes]).unwrap();
        f.set_modified(now - age).unwrap();
    };
    plant(
        "ancient.json",
        1024,
        std::time::Duration::from_secs(31 * 86_400),
    );
    for i in 0..40u64 {
        plant(
            &format!("big{i:02}.json"),
            1 << 20,
            std::time::Duration::from_secs(1000 - i),
        );
    }
    let base = canned(200, json!({"login": "alice", "id": 1}).to_string()).await;
    let gitea = Gitea::new(HOST, Some(base))
        .with_store(Some(dir.path()), None, None)
        .with_token(Some("t".to_owned()));
    gitea.whoami().await.unwrap();
    assert!(!cache.join("ancient.json").exists());
    assert!(!cache.join("big00.json").exists());
    assert!(cache.join("big39.json").exists());
    let total: u64 = std::fs::read_dir(&cache)
        .unwrap()
        .flatten()
        .map(|e| e.metadata().unwrap().len())
        .sum();
    assert!(total <= 32 << 20, "{total} bytes cached");
}

/// T99-002: an organisation's people push through its teams: they are no collaborators, and Gitea
/// names them only as assignees. Nobody is listed twice.
#[tokio::test]
async fn an_organisation_s_teams_are_among_the_people_who_can_push() {
    let forge = FakeForge::start_gitea().await;
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let logins = |page: hae_forge::Page<hae_forge::Collaborator>| -> Vec<String> {
        page.items.into_iter().map(|c| c.login).collect()
    };
    let both = alice.collaborators(&slug("acme/billing"), None).await;
    assert_eq!(logins(both.unwrap()), ["alice", "bob"]);
    forge.with(|s| s.roles.remove(&("acme/billing".into(), "bob".into())));
    let teams = alice.collaborators(&slug("acme/billing"), None).await;
    assert_eq!(logins(teams.unwrap()), ["alice", "bob"]);
}

/// TS1 (V0.3.1 §12.4): a repository's collaborators (no role on Gitea); a caller who is no
/// collaborator is refused; a repository the caller cannot see is not found.
#[tokio::test]
async fn collaborators_without_roles_and_the_rule_for_others() {
    let forge = FakeForge::start_gitea().await;
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let page = alice
        .collaborators(&slug("acme/billing"), None)
        .await
        .unwrap();
    let logins: Vec<&str> = page.items.iter().map(|c| c.login.as_str()).collect();
    assert!(
        logins.contains(&"alice") && logins.contains(&"bob"),
        "{logins:?}"
    );
    assert!(page.items.iter().all(|c| c.role.is_none()));
    assert!(page.next.is_none());
    forge.with(|s| {
        s.roles
            .insert(("acme/billing".into(), "bob".into()), "read".into());
    });
    let bob = adapter(&forge, Some(GITEA_BOB_TOKEN), None);
    assert!(matches!(
        bob.collaborators(&slug("acme/billing"), None).await,
        Err(ForgeError::Forbidden)
    ));
    assert!(matches!(
        alice.collaborators(&slug("acme/nothing"), None).await,
        Err(ForgeError::NotFound)
    ));
}

#[tokio::test]
async fn create_item_posts_title_and_body_and_reads_the_number() {
    let forge = FakeForge::start_gitea().await;
    forge.with(|s| s.gitea.root_url = format!("https://{HOST}/"));
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    let made = (alice.create_item(&slug("acme/billing"), "Retry", "three\ntimes"))
        .await
        .unwrap();
    assert_eq!(made.number, 7);
    assert_eq!(made.url, format!("https://{HOST}/acme/billing/issues/7"));
    let seen = forge.seen().pop().unwrap();
    assert_eq!(
        (seen.method.as_str(), seen.uri.as_str(), seen.status),
        ("POST", "/api/v1/repos/acme/billing/issues", 201)
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&seen.body).unwrap(),
        json!({"title": "Retry", "body": "three\ntimes"})
    );
    assert_eq!(alice.whoami_now().await.unwrap().login, "alice");
}

#[tokio::test]
async fn a_created_items_url_on_another_host_is_dropped() {
    for url in [
        "https://evil.example/acme/billing/issues/7",
        "https://git.home.arpa.evil.example/x",
        "https://git.home.arpa:8443/x",
        "https://git.home.arpa@evil.example/x",
        "http://git.home.arpa/x",
        "javascript:alert(1)",
        "",
    ] {
        let body = json!({"number": 7, "html_url": url}).to_string();
        let gitea = Gitea::new(HOST, Some(canned(201, body).await)).with_token(Some("t".into()));
        let made = gitea.create_item(&slug("a/b"), "T", "").await.unwrap();
        assert_eq!((made.number, made.url.as_str()), (7, ""), "{url}");
    }
    let body = json!({"number": 7, "html_url": "https://u:p@git.home.arpa/x?token=s#f"});
    let gitea =
        Gitea::new(HOST, Some(canned(201, body.to_string()).await)).with_token(Some("t".into()));
    let made = gitea.create_item(&slug("a/b"), "T", "").await.unwrap();
    assert_eq!(made.url, "https://git.home.arpa/x");
}

#[tokio::test]
async fn a_forbidden_create_says_forbidden() {
    let forge = FakeForge::start_gitea().await;
    let alice = adapter(&forge, Some(GITEA_ALICE_TOKEN), None);
    forge.with(|s| {
        s.gitea
            .scopes
            .insert(GITEA_ALICE_TOKEN.into(), "read:issue,read:user".into())
    });
    let why = (alice.create_item(&slug("acme/billing"), "T", ""))
        .await
        .unwrap_err();
    assert!(why.to_string().contains("lacks scope write:issue"), "{why}");
    let gitea = Gitea::new(HOST, Some(canned(403, "{}".into()).await)).with_token(Some("t".into()));
    assert!(matches!(
        gitea.create_item(&slug("a/b"), "T", "").await,
        Err(ForgeError::Forbidden)
    ));
}

/// A refusal is one; an answer that is none, or no answer, leaves the issue maybe opened.
#[tokio::test]
async fn a_create_the_forge_did_not_refuse_is_not_confirmed() {
    let create = async |api: String| {
        let gitea = Gitea::new(HOST, Some(api)).with_token(Some("t".into()));
        gitea.create_item(&slug("a/b"), "T", "").await.unwrap_err()
    };
    for (status, body) in [
        (201, "not json"),
        (201, "{}"),
        (200, "{\"number\": 0}"),
        (500, ""),
        (502, "<html>"),
        (504, ""),
        (408, ""),
    ] {
        let e = create(canned(status, body.into()).await).await;
        assert!(matches!(e, ForgeError::Unconfirmed(_)), "{status}: {e:?}");
    }
    let e = create(canned(422, "{\"message\": \"[Title]: Required\"}".into()).await).await;
    assert!(matches!(e, ForgeError::Failed(_)), "{e:?}");
    // The connection ends after the request was read.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let cut = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut buf).await;
        drop(socket);
    });
    let e = create(format!("http://{at}/api/v1")).await;
    assert!(matches!(e, ForgeError::Unconfirmed(_)), "{e:?}");
    cut.await.unwrap();
    // Nobody listens any more: nothing was sent.
    let e = create(format!("http://{at}/api/v1")).await;
    assert!(matches!(e, ForgeError::Offline), "{e:?}");
}
