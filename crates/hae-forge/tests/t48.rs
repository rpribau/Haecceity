//! T48: independent security round on the team layer (docs/bugs/T48-011.md). The loopback fake
//! forge only; no real host.

use hae_fixture_forge::{ALICE_TOKEN, FakeForge};
use hae_forge::github::GitHub;
use hae_forge::{Forge, RepoSlug};

/// T48-011: `/card close <n>` and `/card comment <n>` take the slug from the project's git remote
/// (`repo:<host>/<owner>/<name>`) and send it to the team's forge adapter, which builds the URL
/// from owner and name and never looks at the host: a project on `gitlab.com/acme/billing`
/// closes issue 42 of `github.com/acme/billing` with the person's GitHub token.
#[tokio::test]
async fn t48_011_a_write_for_another_host_goes_to_this_forge() {
    let forge = FakeForge::start().await;
    let gh = GitHub::new("github.com", Some(forge.url()))
        .with_store(None, Some(forge.url()), None)
        .with_token(Some(ALICE_TOKEN.to_owned()));
    let elsewhere = RepoSlug::parse("repo:gitlab.com/acme/billing").unwrap();
    let close = gh.close_item(&elsewhere, 1, None).await;
    let comment = gh.comment(&elsewhere, 4, "looking").await;
    let writes: Vec<String> = forge
        .seen()
        .into_iter()
        .filter(|s| s.method != "GET")
        .map(|s| format!("{} {}", s.method, s.uri))
        .collect();
    assert!(
        writes.is_empty() && close.is_err() && comment.is_err(),
        "github.com was written for a gitlab.com repository: {writes:?}"
    );
}
