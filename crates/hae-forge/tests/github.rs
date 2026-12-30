//! The GitHub adapter against the loopback fake forge (docs/design/KNOWLEDGE-CORE-2.md §12 row
//! Forge): identity, roles, signing keys, issues with pagination and pull-request details, the
//! two writes, conditional requests (304 uncharged), the cache's lifetimes, backoff on 403/429,
//! offline answers from the cache, 401 → needs sign-in, no redirect followed, no token in any
//! error. No real host.

use hae_fixture_forge::{ALICE_TOKEN, BOB_TOKEN, FakeForge, LIMIT};
use hae_forge::github::GitHub;
use hae_forge::{Forge, ForgeError, ForgeRole, ItemState, RepoSlug};
use serde_json::Value;
use serde_json::json;

fn slug() -> RepoSlug {
    RepoSlug::parse("repo:github.com/acme/billing").unwrap()
}

fn adapter(forge: &FakeForge, token: &str, data: Option<&std::path::Path>) -> GitHub {
    GitHub::new("github.com", Some(forge.url()))
        .with_store(data, Some(forge.url()), None)
        .with_token(Some(token.to_owned()))
}

fn requests(forge: &FakeForge, path: &str) -> usize {
    forge
        .seen()
        .iter()
        .filter(|s| s.uri.split('?').next() == Some(path))
        .count()
}

#[tokio::test]
async fn identity_repository_and_roles() {
    let forge = FakeForge::start().await;
    let gh = adapter(&forge, ALICE_TOKEN, None);
    let me = gh.whoami().await.unwrap();
    assert_eq!(
        (me.login.as_str(), me.id.as_deref(), me.display.as_deref()),
        ("alice", Some("101"), Some("Alice A."))
    );
    let seen = forge.seen().pop().unwrap();
    assert_eq!(
        seen.authorization.as_deref(),
        Some(&*format!("Bearer {ALICE_TOKEN}"))
    );
    assert_eq!(seen.accept.as_deref(), Some("application/vnd.github+json"));
    assert_eq!(seen.api_version.as_deref(), Some("2026-03-10"));

    let repo = gh.repository(&slug()).await.unwrap();
    assert_eq!(repo.default_branch, "main");
    assert_eq!(repo.organization.as_deref(), Some("acme"));
    assert_eq!(repo.id.as_deref(), Some("900"));
    assert!(repo.has_issues);
    let missing = RepoSlug::parse("github.com/acme/nothing").unwrap();
    assert!(matches!(
        gh.repository(&missing).await,
        Err(ForgeError::NotFound)
    ));

    for (login, role) in [
        ("alice", ForgeRole::Lead),
        ("carol", ForgeRole::Lead),
        ("dave", ForgeRole::Member),
        ("bob", ForgeRole::Reader),
        ("erin", ForgeRole::Reader),
        ("zed", ForgeRole::None),
    ] {
        assert_eq!(gh.role(&slug(), login).await.unwrap(), role, "{login}");
    }
    assert!(gh.team_member("acme", "leads", "alice").await.unwrap());
    assert!(!gh.team_member("acme", "leads", "bob").await.unwrap());
    assert_eq!(gh.limits().remaining.map(|r| r < LIMIT), Some(true));
}

#[tokio::test]
async fn signing_keys_need_no_sign_in() {
    let forge = FakeForge::start().await;
    let gh = GitHub::new("github.com", Some(forge.url()));
    let keys = gh.public_keys("alice").await.unwrap();
    assert_eq!(keys.len(), 1);
    assert!(keys[0].starts_with("ssh-ed25519 "));
    assert!(gh.public_keys("nobody").await.unwrap().is_empty());
    let seen = forge.seen();
    assert!(seen.iter().all(|s| s.authorization.is_none()));
    assert!(seen[0].uri.starts_with("/users/alice/ssh_signing_keys"));
    // Everything else wants a sign-in, and none is asked for without a token.
    assert!(matches!(gh.whoami().await, Err(ForgeError::NeedsLogin)));
    assert_eq!(requests(&forge, "/user"), 0);
}

#[tokio::test]
async fn items_pages_pull_requests_and_since() {
    let forge = FakeForge::start().await;
    forge.with(|s| {
        let list = s.issues.get_mut("acme/billing").unwrap();
        for n in 10..130u64 {
            list.push(
                json!({"number": n, "title": format!("Item {n}"), "body": "x".repeat(400),
                "state": "open", "labels": ["plain", {"name": "obj"}], "assignees": [],
                "milestone": {"title": "Q1"}, "updated_at": "2026-12-15T00:00:00Z",
                "html_url": format!("https://github.com/acme/billing/issues/{n}")}),
            );
        }
    });
    let gh = adapter(&forge, ALICE_TOKEN, None);
    let first = gh.items(&slug(), None, None).await.unwrap();
    assert_eq!(first.items.len(), 100);
    let next = first.next.clone().expect("a second page");
    let second = gh.items(&slug(), None, Some(next)).await.unwrap();
    assert_eq!(second.items.len(), 25);
    assert_eq!(second.next, None);

    let all: Vec<_> = first.items.iter().chain(&second.items).collect();
    let by = |n: u64| all.iter().find(|i| i.number == n).unwrap();
    let merged = by(3);
    assert!(merged.is_pull && merged.merged);
    assert_eq!(merged.state, ItemState::Closed);
    assert_eq!(merged.head_branch.as_deref(), Some("fix/rounding"));
    assert_eq!(merged.linked_issues, vec![1, 7]);
    let open_pr = by(5);
    assert!(open_pr.is_pull && !open_pr.merged);
    assert_eq!(open_pr.linked_issues, vec![4]);
    let issue = by(1);
    assert!(!issue.is_pull && issue.head_branch.is_none());
    assert_eq!(issue.labels, vec!["team"]);
    assert_eq!(issue.assignees, vec!["alice"]);
    assert_eq!(issue.updated_at, 1_796_893_200); // 2026-12-10T09:00:00Z
    let long = by(10);
    assert_eq!(long.body_head, "x".repeat(400), "whole (T100-005)");
    assert_eq!(long.labels, vec!["plain", "obj"]);
    assert_eq!(long.milestone.as_deref(), Some("Q1"));
    assert_eq!(
        forge
            .seen()
            .iter()
            .filter(|s| s.uri.contains("/pulls/"))
            .count(),
        2
    );

    // `since` is sent as ISO 8601 and only later items come back.
    let since = gh
        .items(&slug(), Some(1_797_066_000), None) // 2026-12-12T09:00:00Z
        .await
        .unwrap();
    let seen = forge.seen();
    let last_list = seen
        .iter()
        .rev()
        .find(|s| s.uri.contains("/issues?"))
        .unwrap();
    assert!(
        last_list.uri.contains("since=2026-12-12T09%3A00%3A00Z")
            || last_list.uri.contains("since=2026-12-12T09:00:00Z"),
        "{}",
        last_list.uri
    );
    assert!(
        since.items.iter().all(|i| i.number >= 3),
        "{:?}",
        since.items.len()
    );

    // A cursor pointing anywhere but the API root is refused without a request.
    let n = forge.seen().len();
    let foreign = gh
        .items(&slug(), None, Some("https://evil.example.com/steal".into()))
        .await;
    assert!(matches!(foreign, Err(ForgeError::Failed(_))));
    assert_eq!(forge.seen().len(), n);
}

#[tokio::test]
async fn writes_close_and_comment() {
    let forge = FakeForge::start().await;
    let gh = adapter(&forge, ALICE_TOKEN, None);
    gh.close_item(&slug(), 1, Some("done in #3")).await.unwrap();
    gh.comment(&slug(), 4, "looking").await.unwrap();
    forge.with(|s| {
        assert_eq!(
            s.comments,
            vec![
                ("acme/billing".to_owned(), 1, "done in #3".to_owned()),
                ("acme/billing".to_owned(), 4, "looking".to_owned())
            ]
        );
        assert_eq!(s.issues["acme/billing"][0]["state"], "closed");
    });
    let patch = forge
        .seen()
        .into_iter()
        .find(|s| s.method == "PATCH")
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&patch.body).unwrap(),
        json!({"state": "closed", "state_reason": "completed"})
    );
    assert!(matches!(
        gh.comment(&slug(), 999, "x").await,
        Err(ForgeError::NotFound)
    ));
}

#[tokio::test]
async fn conditional_requests_and_cache_lifetimes() {
    let forge = FakeForge::start().await;
    let data = tempfile::tempdir().unwrap();
    let gh = adapter(&forge, ALICE_TOKEN, Some(data.path()));

    // `whoami` (1 h) and `role`/`public_keys` (24 h): the second call asks nothing.
    gh.whoami().await.unwrap();
    gh.whoami().await.unwrap();
    assert_eq!(requests(&forge, "/user"), 1);
    gh.role(&slug(), "bob").await.unwrap();
    gh.role(&slug(), "bob").await.unwrap();
    gh.public_keys("alice").await.unwrap();
    gh.public_keys("alice").await.unwrap();
    assert_eq!(
        requests(&forge, "/repos/acme/billing/collaborators/bob/permission"),
        1
    );
    assert_eq!(requests(&forge, "/users/alice/ssh_signing_keys"), 1);
    // The forced refresh after a failed signature asks again.
    gh.forget_keys("alice");
    gh.public_keys("alice").await.unwrap();
    assert_eq!(requests(&forge, "/users/alice/ssh_signing_keys"), 2);

    // Items are always asked, conditionally: the second answer is a 304, not charged.
    let first = gh.items(&slug(), None, None).await.unwrap();
    let charged = forge.with(|s| s.remaining);
    let again = gh.items(&slug(), None, None).await.unwrap();
    assert_eq!(first, again);
    let lists: Vec<_> = forge
        .seen()
        .into_iter()
        .filter(|s| s.uri.contains("/issues?"))
        .collect();
    assert_eq!(lists.len(), 2);
    assert_eq!(lists[0].if_none_match, None);
    assert!(lists[1].if_none_match.is_some());
    assert_eq!(lists[1].status, 304);
    assert_eq!(forge.with(|s| s.remaining), charged, "a 304 is not charged");
    assert_eq!(gh.limits().remaining, Some(charged));
    assert_eq!(gh.limits().reset_at, Some(2_000_000_000));

    // The cache: 0600 files in a 0700 directory, named by the URL's hash, no token inside.
    let dir = data.path().join("forge-cache/github.com");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(path.file_stem().unwrap().len(), 64);
            assert!(
                !std::fs::read_to_string(&path)
                    .unwrap()
                    .contains(ALICE_TOKEN)
            );
        }
    }
}

#[tokio::test]
async fn backoff_honours_retry_after_and_the_reset() {
    let forge = FakeForge::start().await;
    let gh = adapter(&forge, ALICE_TOKEN, None);
    forge.with(|s| s.throttle = Some((429, Some(120))));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    match gh.whoami().await {
        Err(ForgeError::RateLimited(until)) => assert!((now + 119..=now + 122).contains(&until)),
        other => panic!("{other:?}"),
    }
    // Blocked: no request until then, even when the forge would answer.
    forge.with(|s| s.throttle = None);
    let n = forge.seen().len();
    assert!(matches!(gh.whoami().await, Err(ForgeError::RateLimited(_))));
    assert_eq!(forge.seen().len(), n);

    // A secondary limit named only in a 403's message waits a minute; any other 403 is
    // `Forbidden` and blocks nothing.
    let gh = GitHub::new("ghe-a.test", Some(forge.url())).with_token(Some(BOB_TOKEN.into()));
    forge.with(|s| {
        s.remaining = LIMIT;
        s.forbid = Some("Resource not accessible by integration".into());
    });
    assert!(matches!(gh.whoami().await, Err(ForgeError::Forbidden)));
    forge.with(|s| s.forbid = Some("You have exceeded a secondary rate limit.".into()));
    match gh.whoami().await {
        Err(ForgeError::RateLimited(until)) => assert!((now + 59..=now + 62).contains(&until)),
        other => panic!("{other:?}"),
    }
    forge.with(|s| s.forbid = None);

    // A 403 with the primary limit spent waits for `x-ratelimit-reset`.
    let gh = GitHub::new("ghe.test", Some(forge.url())).with_token(Some(BOB_TOKEN.into()));
    forge.with(|s| s.throttle = Some((403, None)));
    match gh.whoami().await {
        Err(ForgeError::RateLimited(until)) => assert_eq!(until, 2_000_000_000),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn offline_answers_from_the_cache() {
    let forge = FakeForge::start().await;
    let data = tempfile::tempdir().unwrap();
    let gh = adapter(&forge, ALICE_TOKEN, Some(data.path()));
    let items = gh.items(&slug(), None, None).await.unwrap();
    forge.down();
    tokio::task::yield_now().await;
    assert_eq!(gh.items(&slug(), None, None).await.unwrap(), items);
    // Nothing cached: offline.
    assert!(matches!(gh.whoami().await, Err(ForgeError::Offline)));
    assert!(matches!(
        gh.comment(&slug(), 1, "x").await,
        Err(ForgeError::Offline)
    ));
}

#[tokio::test]
async fn refused_token_needs_sign_in_and_no_redirect_is_followed() {
    let forge = FakeForge::start().await;
    let gh = adapter(&forge, "ghp_wrong_token_value", None);
    let e = gh.whoami().await.unwrap_err();
    assert!(matches!(e, ForgeError::NeedsLogin), "{e:?}");

    let elsewhere = FakeForge::start().await;
    forge.with(|s| s.redirect_user = Some(format!("{}/user?token={ALICE_TOKEN}", elsewhere.url())));
    let gh = adapter(&forge, ALICE_TOKEN, None);
    let e = gh.whoami().await.unwrap_err();
    let text = e.to_string();
    assert!(text.contains("redirect"), "{text}");
    assert!(!text.contains(ALICE_TOKEN), "{text}");
    assert!(elsewhere.seen().is_empty(), "the redirect was followed");
}

#[tokio::test]
async fn no_token_or_credentials_in_errors() {
    let forge = FakeForge::start().await;
    // A self-hosted API root with credentials in it is never asked.
    let url = forge
        .url()
        .replace("http://", &format!("http://x:{ALICE_TOKEN}@"));
    let gh = GitHub::new("ghe.test", Some(url)).with_token(Some(ALICE_TOKEN.into()));
    let e = gh.whoami().await.unwrap_err();
    assert!(!format!("{e} {e:?}").contains(ALICE_TOKEN), "{e:?}");
    assert!(forge.seen().is_empty());
    // A plain-HTTP or private API root is refused (T13).
    for root in ["http://api.github.com", "https://10.1.2.3/api/v3"] {
        let gh = GitHub::new("ghe.test", Some(root.into())).with_token(Some(ALICE_TOKEN.into()));
        assert!(
            matches!(gh.whoami().await, Err(ForgeError::Failed(_))),
            "{root}"
        );
    }
}

/// TKL: an organization's repositories, page by page, archived ones left out; an owner that is
/// no organization (404) is listed as a user; the cursor is only the forge's own address.
#[tokio::test]
async fn repositories_of_an_organization_or_a_user() {
    let forge = FakeForge::start().await;
    forge.with(|s| {
        for n in 0..150 {
            s.repos.insert(
                format!("acme/r{n:03}"),
                json!({"id": 1000 + n, "name": format!("r{n:03}"), "full_name": format!("acme/r{n:03}"),
                       "owner": {"login": "acme", "type": "Organization"}, "archived": n == 7}),
            );
        }
        s.repos.insert(
            "alice/dotfiles".into(),
            json!({"id": 5, "name": "dotfiles", "full_name": "alice/dotfiles",
                   "owner": {"login": "alice", "type": "User"}}),
        );
    });
    let gh = adapter(&forge, ALICE_TOKEN, None);
    let first = gh.repositories("acme", None).await.unwrap();
    assert_eq!(
        first.items.len(),
        99,
        "a page of 100, the archived r007 left out"
    );
    assert_eq!(first.items[0].key(), "repo:github.com/acme/billing");
    let second = gh.repositories("acme", first.next.clone()).await.unwrap();
    assert!(second.next.is_none());
    let all: Vec<String> = first
        .items
        .iter()
        .chain(&second.items)
        .map(RepoSlug::key)
        .collect();
    assert_eq!(all.len(), 150, "151 repositories, one archived");
    assert!(!all.contains(&"repo:github.com/acme/r007".to_owned()));
    assert_eq!(requests(&forge, "/orgs/acme/repos"), 2);
    let seen = forge.seen();
    let org = seen
        .iter()
        .find(|s| s.uri.starts_with("/orgs/acme/repos?"))
        .unwrap();
    assert!(
        org.uri.contains("type=all") && org.uri.contains("per_page=100"),
        "{}",
        org.uri
    );

    let user = gh.repositories("alice", None).await.unwrap();
    assert_eq!(
        user.items.iter().map(RepoSlug::key).collect::<Vec<_>>(),
        vec!["repo:github.com/alice/dotfiles"]
    );
    assert_eq!(requests(&forge, "/users/alice/repos"), 1);
    assert!(matches!(
        gh.repositories(
            "acme",
            Some("https://elsewhere.example/orgs/acme/repos?page=2".into())
        )
        .await,
        Err(ForgeError::Failed(_))
    ));
}

/// TS1 (V0.3.1 §12.4): a repository's collaborators with their role, two pages of 100; a
/// caller without push access is refused (403, GitHub's rule); an answer over the cap is an error.
#[tokio::test]
async fn collaborators_with_roles_two_pages_and_the_push_rule() {
    let forge = FakeForge::start().await;
    let slug = RepoSlug::parse("repo:github.com/acme/billing").unwrap();
    forge.with(|s| {
        for n in 0..120 {
            s.roles
                .insert(("acme/billing".into(), format!("u{n:03}")), "write".into());
        }
    });
    let gh = adapter(&forge, ALICE_TOKEN, None);
    let first = gh.collaborators(&slug, None).await.unwrap();
    assert_eq!(first.items.len(), 100);
    assert_eq!(first.items[0].login, "alice");
    assert_eq!(first.items[0].role.as_deref(), Some("admin"));
    let second = gh.collaborators(&slug, first.next.clone()).await.unwrap();
    assert_eq!(second.items.len(), 25, "125 in all");
    assert!(second.next.is_none());
    // bob reads only: GitHub lists collaborators to people with push access.
    let bob = adapter(&forge, BOB_TOKEN, None);
    assert!(matches!(
        bob.collaborators(&slug, None).await,
        Err(ForgeError::Forbidden)
    ));
    assert!(matches!(
        gh.collaborators(&slug, Some("https://evil.example/".into()))
            .await,
        Err(ForgeError::Failed(_))
    ));
    // A 3 MB answer is refused by the capped reader.
    forge.with(|s| {
        s.roles.retain(|(r, _), _| r != "acme/billing");
        s.roles
            .insert(("acme/billing".into(), "alice".into()), "admin".into());
        for n in 0..100 {
            s.roles.insert(
                (
                    "acme/billing".into(),
                    format!("{n:03}{}", "x".repeat(30_000)),
                ),
                "write".into(),
            );
        }
    });
    let error = gh.collaborators(&slug, None).await.unwrap_err();
    assert!(
        matches!(&error, ForgeError::Failed(t) if t.contains("answered more than")),
        "{error:?}"
    );
}

#[tokio::test]
async fn create_item_posts_title_and_body_and_reads_the_number() {
    let forge = FakeForge::start().await;
    let gh = adapter(&forge, ALICE_TOKEN, None);
    let made = (gh.create_item(&slug(), "Retry three times", "Line one\n\n@bob"))
        .await
        .unwrap();
    assert_eq!(
        (made.number, made.url.as_str()),
        (6, "https://github.com/acme/billing/issues/6")
    );
    let seen = forge.seen().pop().unwrap();
    assert_eq!(
        (seen.method.as_str(), seen.uri.as_str(), seen.status),
        ("POST", "/repos/acme/billing/issues", 201)
    );
    assert_eq!(
        serde_json::from_str::<Value>(&seen.body).unwrap(),
        json!({"title": "Retry three times", "body": "Line one\n\n@bob"})
    );
    // The next read has it.
    let page = gh.items(&slug(), None, None).await.unwrap();
    let item = page.items.iter().find(|i| i.number == 6).unwrap();
    assert_eq!(item.title, "Retry three times");
    let missing = RepoSlug::parse("github.com/acme/nothing").unwrap();
    assert!(matches!(
        gh.create_item(&missing, "T", "").await,
        Err(ForgeError::NotFound)
    ));
    // Another host's repository is never posted to this one.
    let n = forge.seen().len();
    let other = RepoSlug::parse("git.other.test/acme/billing").unwrap();
    assert!(gh.create_item(&other, "T", "").await.is_err());
    assert_eq!(forge.seen().len(), n);
}

#[tokio::test]
async fn a_forbidden_create_says_forbidden() {
    let forge = FakeForge::start().await;
    forge.with(|s| s.forbid = Some("Resource not accessible".into()));
    let gh = adapter(&forge, ALICE_TOKEN, None);
    assert!(matches!(
        gh.create_item(&slug(), "T", "").await,
        Err(ForgeError::Forbidden)
    ));
    assert_eq!(forge.seen().len(), 1, "tried once");
}

/// The cached name is of whoever asked before; a write is sent as whoever is signed in now.
#[tokio::test]
async fn whoami_now_does_not_read_the_cached_name() {
    let forge = FakeForge::start().await;
    let data = tempfile::tempdir().unwrap();
    let gh = adapter(&forge, ALICE_TOKEN, Some(data.path()));
    assert_eq!(gh.whoami().await.unwrap().login, "alice");
    let gh = adapter(&forge, BOB_TOKEN, Some(data.path()));
    assert_eq!(gh.whoami().await.unwrap().login, "alice", "the cache");
    assert_eq!(gh.whoami_now().await.unwrap().login, "bob");
    forge.down();
    assert!(gh.whoami_now().await.is_err());
}
