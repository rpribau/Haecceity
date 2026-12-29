//! The team's forge in the sync (docs/design/KNOWLEDGE-CORE-2.md §3.5, §7.1, §9; TK6): the
//! signing keys the forge vouches for (route (a) of §3.5, with one forced refresh after a failed
//! signature, audit F4) and the mirror of the scope's issues and pull requests into the team
//! store as cards (§7.1). Both run inside the sync's blocking task; every forge call has its
//! own deadline and an unreachable forge only means the cache (or nothing) answers.
//!
//! **The rows the mirror writes** (read by `hae_team::kanban`): `Repository member_of
//! Team` (so the board reaches a repository before any packet names it); `Card`
//! `card:<repo id>#<n>` with the forge's fields in `extra` (`state`, `merged`, `is_pull`,
//! `number`, `labels`, `assignees`, `milestone`, `url`, `updated_at`, `references`; the kanban's own
//! `status`, `status_by`, `since`, `stalled`, `history` kept) and `in_repository`; for a pull
//! request a `PullRequest` `pr:<repo id>#<n>` (`state`, `merged`, `number`, `updated_at`) that
//! `links` (structural) its own card and each issue it closes. The repository node keeps
//! `extra.forge_polled_at`, the `since` of the next poll.
//!
//! **What is polled** (TKL): the roster's listed repositories, the repositories each
//! organization of the scope holds on the forge ([`organization_repositories`], listed every
//! sync, so a new repository reaches the board with no manual step), the team store's
//! repositories in scope and the engine's project; least recently polled first, until the
//! sync's 30 s budget is spent (the rest wait for the next sync, first in line then).

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use hae_forge::{BODY_MAX, Forge, ItemState, RepoSlug, WorkItem};
use hae_knowledge::{Batch, Evidence, NewEdge, NewNode, NodeKind, Origin, Relation, Store, Trust};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

/// Each forge call's deadline inside a sync.
pub const CALL_SECS: u64 = 10;
/// Pages read per repository and sync (100 items each).
pub const PAGES_MAX: usize = 20;
/// The first poll of a repository reaches this far back (§7.1: closed items touched in the last
/// 90 days).
pub const FIRST_POLL_DAYS: u64 = 90;
/// Each poll reaches this far before the last one.
pub const OVERLAP_SECS: u64 = 600;
/// On a repository node: how much of each issue's text its cards were filled with.
const BODY_KEPT: &str = "body_kept";
/// Logins whose signing keys are read per sync.
pub const LOGINS_MAX: usize = 200;

thread_local! {
    static CLOSING: std::cell::RefCell<CancellationToken> = Default::default();
}

/// T94-002: runs `f`, a sync on this thread, with its forge calls ending when `closing` is
/// cancelled, and none made after: a call polled on a runtime that is shutting down panics.
pub(crate) fn until_closed<T>(closing: CancellationToken, f: impl FnOnce() -> T) -> T {
    let before = CLOSING.replace(closing);
    let out = f();
    CLOSING.set(before);
    out
}

/// `f` within [`CALL_SECS`]; `None` past it, or when the engine is closing.
fn wait<F: std::future::Future>(rt: &tokio::runtime::Handle, f: F) -> Option<F::Output> {
    let closing = CLOSING.with_borrow(Clone::clone);
    if closing.is_cancelled() {
        return None;
    }
    rt.block_on(closing.run_until_cancelled(async {
        tokio::time::timeout(Duration::from_secs(CALL_SECS), f)
            .await
            .ok()
    }))
    .flatten()
}

fn block<T>(
    rt: &tokio::runtime::Handle,
    f: impl std::future::Future<Output = Result<T, hae_forge::ForgeError>>,
) -> Option<T> {
    wait(rt, f)?.ok()
}

/// The forge's signing-key fingerprints of each login, for `state.forge_keys`.
pub fn signing_keys(
    forge: &dyn Forge,
    rt: &tokio::runtime::Handle,
    logins: &BTreeSet<String>,
) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for login in logins.iter().take(LOGINS_MAX) {
        let Some(keys) = block(rt, forge.public_keys(login)) else {
            continue;
        };
        let mut fps: Vec<String> = keys
            .iter()
            .filter_map(|k| hae_team::sign::PublicKey::from_openssh(k.trim()).ok())
            .map(|k| hae_team::sign::fingerprint(&k))
            .collect();
        fps.sort();
        fps.dedup();
        out.insert(login.clone(), fps);
    }
    out
}

/// The logins of `logins` that `forge` names admin or maintainer (`ForgeRole::Lead`, §8.1) of
/// the team repository `slug`, for `state.forge_leads`: with a forge-listed key, what anchors
/// the first roster (T48-002). `None` when the forge did not answer for every login. A role the
/// forge will not tell this caller (`Forbidden`: a Gitea member asking about another person,
/// GT4) is "the forge does not say": that login is not vouched by the forge, and the roster and
/// the compared fingerprint decide, as for a key that is not on the account.
pub fn leads(
    forge: &dyn Forge,
    rt: &tokio::runtime::Handle,
    slug: &RepoSlug,
    logins: &BTreeSet<String>,
) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for login in logins.iter().take(LOGINS_MAX) {
        let role = wait(rt, forge.role(slug, login))?;
        match role {
            Ok(hae_forge::ForgeRole::Lead) => out.push(login.clone()),
            Ok(_) | Err(hae_forge::ForgeError::Forbidden) => {}
            Err(_) => return None,
        }
    }
    Some(out)
}

/// The repositories each organization of `scope` on `forge`'s host holds (`repo:` keys, archived
/// ones left out): at most [`PAGES_MAX`] pages of 100 per organization, none past `deadline`;
/// an organization that does not answer adds nothing (the known ones are still polled).
pub fn organization_repositories(
    forge: &dyn Forge,
    rt: &tokio::runtime::Handle,
    scope: &hae_team::Scope,
    deadline: Instant,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for org in &scope.organizations {
        let Some((host, owner)) = org.split_once('/') else {
            continue;
        };
        if !hae_forge::host::serves(forge.host(), host) || owner.is_empty() {
            continue;
        }
        let mut cursor = None;
        for _ in 0..PAGES_MAX {
            if Instant::now() >= deadline {
                return out;
            }
            let Some(page) = block(rt, forge.repositories(owner, cursor.take())) else {
                break;
            };
            out.extend(page.items.iter().map(RepoSlug::key));
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
    }
    out
}

/// `repos` with the least recently polled first (never polled before any), so a sync that runs
/// out of budget leaves the next sync the ones it did not reach.
pub fn by_last_poll(store: &dyn Store, repos: BTreeSet<String>) -> Vec<String> {
    let mut out: Vec<(u64, String)> = repos
        .into_iter()
        .map(|r| {
            let at = (store.node(&r).ok().flatten())
                .filter(|n| n.expired_at.is_none())
                .and_then(|n| n.extra.get("forge_polled_at").and_then(Value::as_u64))
                .unwrap_or(0);
            (at, r)
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, r)| r).collect()
}

/// Every issue and pull request of `repo` updated since its last poll, mirrored into `store`.
/// The number of items written; `None` when the forge did not answer.
pub fn mirror(
    store: &dyn Store,
    forge: &dyn Forge,
    rt: &tokio::runtime::Handle,
    team_key: &str,
    repo: &str,
    now: u64,
) -> Option<usize> {
    let slug = RepoSlug::parse(repo)?;
    let polled = store
        .node(repo)
        .ok()
        .flatten()
        .filter(|n| n.expired_at.is_none())
        // T100-005: an older build kept 300 characters of each issue; read them once more.
        .filter(|n| n.extra.get(BODY_KEPT).and_then(Value::as_u64) == Some(BODY_MAX as u64))
        .and_then(|n| n.extra.get("forge_polled_at").and_then(Value::as_u64));
    // Ten minutes of overlap: the forge's clock and this one differ, and a repeated item costs
    // nothing (conditional requests, idempotent rows).
    let since = polled.map_or_else(
        || now.saturating_sub(FIRST_POLL_DAYS * 86_400),
        |p| p.saturating_sub(OVERLAP_SECS),
    );
    let mut items = Vec::new();
    let mut cursor = None;
    for _ in 0..PAGES_MAX {
        let page = block(rt, forge.items(&slug, Some(since), cursor.take()))?;
        items.extend(page.items);
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    apply_items(store, team_key, repo, &items, now).ok()?;
    Some(items.len())
}

fn node(key: &str, kind: NodeKind, label: &str, extra: Value, now: u64) -> NewNode {
    NewNode {
        key: key.to_owned(),
        kind,
        label: label.to_owned(),
        text: String::new(),
        origin: Origin::Det,
        source: "forge".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: now,
        extra,
        trust: Trust::Structural,
        author: None,
        packet: None,
    }
}

fn edge(src: &str, dst: &str, relation: Relation, now: u64) -> NewEdge {
    NewEdge {
        src_key: src.to_owned(),
        dst_key: dst.to_owned(),
        relation,
        origin: Origin::Det,
        source: "forge".into(),
        confidence: 1.0,
        evidence: Evidence::default(),
        valid_from: now,
        trust: Trust::Structural,
        author: None,
        packet: None,
        extra: json!({"by": "forge"}),
    }
}

/// `items` of `repo` as rows of the team store (the module's list), and the poll's time on the
/// repository node.
pub fn apply_items(
    store: &dyn Store,
    team_key: &str,
    repo: &str,
    items: &[WorkItem],
    now: u64,
) -> Result<(), hae_knowledge::KnowledgeError> {
    let id = repo.strip_prefix("repo:").unwrap_or(repo);
    let mut b = Batch::default();
    let existing = store.node(repo)?.filter(|n| n.expired_at.is_none());
    let mut repo_extra = existing
        .as_ref()
        .map(|n| n.extra.clone())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    repo_extra["forge_polled_at"] = json!(now);
    repo_extra[BODY_KEPT] = json!(BODY_MAX);
    let label = existing.as_ref().map_or_else(
        || id.split_once('/').map_or(id, |x| x.1).to_owned(),
        |n| n.label.clone(),
    );
    b.nodes
        .push(node(repo, NodeKind::Repository, &label, repo_extra, now));
    if store.node(team_key)?.is_some() {
        b.edges.push(edge(repo, team_key, Relation::MemberOf, now));
    }
    for item in items {
        let card = format!("card:{id}#{}", item.number);
        let state = match item.state {
            ItemState::Open => "open",
            ItemState::Closed => "closed",
        };
        // The kanban's own fields stay; the forge's are replaced.
        let mut extra = store
            .node(&card)?
            .map(|n| n.extra)
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        let references: Vec<Value> = (item.references.iter())
            .map(|r| json!({"card": crate::team_links::card_key(r), "closes": r.closes}))
            .collect();
        for (k, v) in [
            ("state", json!(state)),
            ("merged", json!(item.merged)),
            ("is_pull", json!(item.is_pull)),
            ("number", json!(item.number)),
            ("labels", json!(item.labels)),
            ("assignees", json!(item.assignees)),
            ("milestone", json!(item.milestone)),
            ("url", json!(item.url)),
            ("updated_at", json!(item.updated_at)),
            (crate::team_links::REFERENCES, json!(references)),
        ] {
            extra[k] = v;
        }
        let title: String = hae_protocol::visible(&item.title)
            .chars()
            .take(hae_team::cards::CARD_TITLE_MAX)
            .collect();
        let mut n = node(&card, NodeKind::Card, &title, extra, now);
        // Cut, and said to be, by the adapter.
        // Each line escaped, the lines kept: `for_human` shows them one by one (T119-002).
        let lines: Vec<String> = item.body_head.lines().map(hae_protocol::visible).collect();
        n.text = lines.join("\n");
        b.nodes.push(n);
        b.edges.push(edge(&card, repo, Relation::InRepository, now));
        if item.is_pull {
            let pr = format!("pr:{id}#{}", item.number);
            b.nodes.push(node(
                &pr,
                NodeKind::PullRequest,
                &title,
                json!({"state": state, "merged": item.merged, "number": item.number,
                       "updated_at": item.updated_at, "head_branch": item.head_branch}),
                now,
            ));
            b.edges.push(edge(&pr, repo, Relation::InRepository, now));
            b.edges.push(edge(&pr, &card, Relation::Links, now));
            for issue in &item.linked_issues {
                let target = format!("card:{id}#{issue}");
                if store.node(&target)?.is_none() && !b.nodes.iter().any(|n| n.key == target) {
                    b.nodes.push(node(
                        &target,
                        NodeKind::Card,
                        &format!("#{issue}"),
                        json!({"number": issue}),
                        now,
                    ));
                    b.edges
                        .push(edge(&target, repo, Relation::InRepository, now));
                }
                b.edges.push(edge(&pr, &target, Relation::Links, now));
            }
        }
    }
    store.apply(b, now)?;
    Ok(())
}

/// The repositories the mirror polls: the roster's listed repositories, and every repository of
/// the team store an organization of the scope covers (§7.1, audit F5).
pub fn scope_repositories(store: &dyn Store, scope: &hae_team::Scope) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = scope.repositories.iter().cloned().collect();
    if let Ok(repos) = hae_team::kanban::nodes_of(store, &[NodeKind::Repository]) {
        out.extend(
            repos
                .into_iter()
                .map(|r| r.key)
                .filter(|k| scope.contains(k) && !k.starts_with("repo:local/")),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sync out of budget leaves the next one the repositories it did not reach: never polled
    /// first, then the oldest poll.
    #[test]
    fn least_recently_polled_first() {
        let store = hae_knowledge::MemStore::new();
        apply_items(&store, "team:x", "repo:github.com/acme/a", &[], 300).unwrap();
        apply_items(&store, "team:x", "repo:github.com/acme/b", &[], 100).unwrap();
        let repos = ["a", "b", "c"].map(|n| format!("repo:github.com/acme/{n}"));
        assert_eq!(
            by_last_poll(&store, repos.iter().cloned().collect()),
            vec![repos[2].clone(), repos[1].clone(), repos[0].clone()]
        );
    }

    /// T100-005: a repository an older build mirrored with 300 characters of each issue is read
    /// once more from the start; after that only what changed since.
    #[test]
    fn an_older_mirror_is_read_again_once() {
        use hae_forge::test_support::{ScriptedForge, issue};
        let store = hae_knowledge::MemStore::new();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let repo = "repo:github.com/acme/a";
        let now = 1_000 * 86_400;
        let forge = ScriptedForge::new("github.com", "alice");
        let mut quiet = issue(1, "Quiet", now - 30 * 86_400);
        quiet.body_head = "the whole text".into();
        forge.item(repo, quiet);
        store
            .apply(
                Batch {
                    nodes: vec![node(
                        repo,
                        NodeKind::Repository,
                        "a",
                        json!({"forge_polled_at": now - 60}),
                        now - 60,
                    )],
                    ..Batch::default()
                },
                now - 60,
            )
            .unwrap();
        let poll = |now| mirror(&store, &forge, rt.handle(), "team:x", repo, now);
        assert_eq!(poll(now), Some(1));
        let card = store.node("card:github.com/acme/a#1").unwrap().unwrap();
        assert_eq!(card.text, "the whole text");
        assert_eq!(poll(now + 60), Some(0), "once");
    }

    /// T119-002: a card keeps the issue's lines; what is hidden in one is still escaped.
    #[test]
    fn a_card_keeps_the_issue_lines() {
        use hae_forge::test_support::{ScriptedForge, issue};
        let store = hae_knowledge::MemStore::new();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let repo = "repo:github.com/acme/a";
        let forge = ScriptedForge::new("github.com", "alice");
        let mut i = issue(1, "Lines", 1_000);
        i.body_head = "one\r\n\r\ntwo\u{202e}".into();
        forge.item(repo, i);
        mirror(&store, &forge, rt.handle(), "team:x", repo, 2_000);
        let card = store.node("card:github.com/acme/a#1").unwrap().unwrap();
        assert_eq!(card.text, "one\n\ntwo\\u{202e}");
    }
}
