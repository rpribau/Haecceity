//! MDN (§3.7.2): MDN's own client-side index `search-index.json` (an array of `{title, url}`), read once per 24 h
//! (conditional GET through the fetcher's cache) and searched in memory. The `/api/v1/search` endpoint is
//! disallowed by robots.txt and undocumented: never used.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use super::feeds::terms;
use super::{Hit, Sent, SourceError, SourceQuery, json, map_items, n_of};
use crate::registry::{Registry, Source};

const KEEP: Duration = Duration::from_secs(24 * 3600);
const MAX_ENTRIES: usize = 100_000;

pub(crate) async fn query(
    reg: &Registry,
    net: &hae_net::Net,
    s: &Source,
    q: &SourceQuery,
) -> Result<Vec<Hit>, SourceError> {
    let index = load(reg, net, s, q).await?;
    let terms = terms(&q.text);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let phrase = q.text.trim().to_lowercase();
    let mut scored: Vec<(usize, &Hit)> = index
        .iter()
        .filter_map(|h| {
            let title = h.title.to_lowercase();
            let path = h.url.path().to_lowercase();
            let score: usize = terms
                .iter()
                .map(|t| {
                    3 * usize::from(title.contains(t.as_str()))
                        + usize::from(path.contains(t.as_str()))
                })
                .sum::<usize>()
                + if title == phrase { 10 } else { 0 };
            (score > 0).then_some((score, h))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.title.len().cmp(&b.1.title.len()))
            .then(a.1.url.as_str().cmp(b.1.url.as_str()))
    });
    Ok(scored
        .into_iter()
        .take(n_of(q) as usize)
        .map(|(_, h)| h.clone())
        .collect())
}

/// The parsed index, fetched at most once per 24 h per process (one fetch at a time).
async fn load(
    reg: &Registry,
    net: &hae_net::Net,
    s: &Source,
    q: &SourceQuery,
) -> Result<Arc<Vec<Hit>>, SourceError> {
    let mut slot = reg.mdn.lock().await;
    if let Some((at, idx)) = slot.as_ref()
        && at.elapsed() < KEEP
    {
        return Ok(idx.clone());
    }
    let (spec, vars) = reg.pick(s, q)?;
    let resp = match reg.send(net, s, spec, &vars, q, None).await? {
        Sent::Ok(r) => r,
        Sent::NotFound => return Err(SourceError::Failed("HTTP 404".into())),
    };
    let v = json::parse(reg, s, &resp)?;
    let items = json::items(reg, s, &v)?;
    let mut hits = map_items(reg, s, &vars, &items[..items.len().min(MAX_ENTRIES)]);
    for h in &mut hits {
        h.licence = s.licence.clone();
    }
    let idx = Arc::new(hits);
    *slot = Some((Instant::now(), idx.clone()));
    Ok(idx)
}
