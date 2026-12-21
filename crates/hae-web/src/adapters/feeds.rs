//! The `feeds` source (§3.7.3): the groups the planner picked from `sources/feeds.toml`, at most 8 feeds per call,
//! each a conditional GET through the fetcher (robots basis, cached 15 min), items matched against the query terms
//! in their title and summary, best match first, then newest.

use hae_net::{Accept, Net, RedirectPolicy, Request, RobotsBasis, Role, Url};

use super::template::{collapse, strip_tags};
use super::{Hit, SourceError, SourceQuery, cut, n_of, net_error};
use crate::registry::{Feed, Registry, Source};

const MAX_FEEDS: usize = 8;
const FEED_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);

const STOP: &[&str] = &[
    "the", "and", "for", "with", "what", "who", "how", "why", "when", "where", "is", "are", "was",
    "were", "of", "in", "on", "to", "a", "an", "it", "its", "this", "that", "be", "by", "at", "or",
    "as", "from", "about", "latest", "news", "today", "new", "recent", "week", "this",
];

/// Lowercase words of 2+ characters, stop words removed, deduplicated.
pub(crate) fn terms(q: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in q
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#')
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 2 && !STOP.contains(&w.as_str()))
    {
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

pub(crate) async fn query(
    reg: &Registry,
    net: &Net,
    s: &Source,
    q: &SourceQuery,
) -> Result<Vec<Hit>, SourceError> {
    if q.feed_groups.is_empty() {
        return Err(SourceError::Skipped("no feed group fits the query".into()));
    }
    let feeds: Vec<&Feed> = reg
        .feeds()
        .iter()
        .filter(|f| q.feed_groups.contains(&f.group))
        .take(MAX_FEEDS)
        .collect();
    if feeds.is_empty() {
        return Err(SourceError::Skipped(format!(
            "no feeds in {}",
            q.feed_groups.join(", ")
        )));
    }
    let answers = futures::future::join_all(feeds.iter().map(|f| fetch(net, s, f, q))).await;
    let terms = terms(&q.text);
    let mut scored: Vec<(usize, Hit)> = Vec::new();
    let mut errors = Vec::new();
    for (feed, answer) in feeds.iter().zip(answers) {
        match answer {
            Ok(body) => scored.extend(match_items(s, &feed.url, &body, &terms)),
            Err(e) => errors.push(e),
        }
    }
    if errors.len() == feeds.len() {
        return Err(
            if errors.iter().all(|e| matches!(e, SourceError::Offline(_))) {
                errors.swap_remove(0)
            } else {
                SourceError::Failed(format!("every feed failed (first: {})", errors[0]))
            },
        );
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.date.cmp(&a.1.date))
            .then(a.1.url.as_str().cmp(b.1.url.as_str()))
    });
    scored.dedup_by(|a, b| a.1.url == b.1.url);
    Ok(scored
        .into_iter()
        .take(n_of(q) as usize)
        .map(|(_, h)| h)
        .collect())
}

async fn fetch(net: &Net, s: &Source, f: &Feed, q: &SourceQuery) -> Result<Vec<u8>, SourceError> {
    let req = Request {
        accept: Accept::Feed,
        timeout: FEED_TIMEOUT,
        source: Some(s.id.clone()),
        redirects: RedirectPolicy::SameSite,
        robots_basis: RobotsBasis::Robots,
        call: q.call.clone(),
        ..Request::get(f.url.clone(), Role::Fetch)
    };
    net.get(req)
        .await
        .map(|r| r.body.to_vec())
        .map_err(|e| net_error(s, e))
}

/// The feed's items that match `terms` (all items when there are none), with their score.
fn match_items(s: &Source, base: &Url, body: &[u8], terms: &[String]) -> Vec<(usize, Hit)> {
    let Ok(feed) = feed_rs::parser::parse(body) else {
        return Vec::new();
    };
    feed.entries
        .iter()
        .take(500)
        .filter_map(|e| {
            let title = collapse(&strip_tags(&e.title.as_ref()?.content));
            let summary = e
                .summary
                .as_ref()
                .map(|t| strip_tags(&t.content))
                .or_else(|| e.content.as_ref()?.body.as_deref().map(strip_tags))
                .unwrap_or_default();
            let (tl, sl) = (title.to_lowercase(), summary.to_lowercase());
            let score: usize = terms
                .iter()
                .map(|t| {
                    2 * usize::from(tl.contains(t.as_str())) + usize::from(sl.contains(t.as_str()))
                })
                .sum();
            if !terms.is_empty() && score == 0 {
                return None;
            }
            let url = e
                .links
                .iter()
                .find_map(|l| base.join(&l.href).ok())
                .filter(|u| matches!(u.scheme(), "http" | "https"))?;
            let date = e
                .published
                .as_ref()
                .or(e.updated.as_ref())
                .and_then(|d| chrono::DateTime::from_timestamp(d.timestamp().as_second(), 0));
            Some((
                score,
                Hit {
                    source: s.id.clone(),
                    title: if title.is_empty() {
                        url.to_string()
                    } else {
                        title
                    },
                    snippet: (!summary.is_empty()).then(|| cut(&summary, 2_000)),
                    date,
                    also: Vec::new(),
                    body: None,
                    licence: s.licence.clone(),
                    url,
                },
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn query_terms() {
        assert_eq!(
            super::terms("The latest Rust 1.90 release, C++ and c#"),
            ["rust", "90", "release", "c++", "c#"]
        );
    }
}
