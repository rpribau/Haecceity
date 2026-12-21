//! Stack Exchange (§3.7.2, §0.2 row 3): `/2.3/search/advanced` with `filter=withbody`, then the top answers of
//! those questions (`/2.3/questions/{ids}/answers`, sorted by votes). The question and answer bodies become the
//! hit's `body` (the passage): Stack Overflow pages are never fetched (they answer an unknown bot with 418).
//! The wrapper's `backoff` stops every request to the source for that many seconds; `quota_remaining: 0` stops it
//! until the next UTC day; the registry gate caps the day at 300 keyless requests.

use std::collections::HashMap;

use hae_net::Url;
use serde_json::Value;
use tokio::time::{Duration, Instant};

use super::{Hit, Sent, SourceError, SourceQuery, json, map_items};
use crate::extract::{dom, hidden, markdown};
use crate::registry::{Registry, Source};

/// Answers kept per question.
const ANSWERS_PER_QUESTION: usize = 2;

pub(crate) async fn query(
    reg: &Registry,
    net: &hae_net::Net,
    s: &Source,
    q: &SourceQuery,
) -> Result<Vec<Hit>, SourceError> {
    let (spec, vars) = reg.pick(s, q)?;
    let resp = match reg.send(net, s, spec, &vars, q, None).await? {
        Sent::Ok(r) => r,
        Sent::NotFound => return Err(SourceError::Failed("HTTP 404".into())),
    };
    let v = json::parse(reg, s, &resp)?;
    wrapper(reg, s, &v)?;
    let items = json::items(reg, s, &v)?;
    let mut found: Vec<(Hit, Option<u64>)> = Vec::new();
    for item in items {
        if let Some(h) = map_items(reg, s, &vars, &[item]).pop() {
            let qid = item.get("/question_id").and_then(|v| v.as_u64());
            found.push((h, qid));
        }
    }
    found.truncate(super::n_of(q) as usize);

    let ids: Vec<u64> = found.iter().filter_map(|(_, id)| *id).collect();
    let mut answers: HashMap<u64, Vec<(i64, bool, String)>> = HashMap::new();
    // The answers call is a read: not made under `--no-read`, and only when the search left us free to call again
    // (no backoff, quota left).
    if !ids.is_empty() && !q.no_read && reg.usable(&s.id).is_ok() {
        let base = spec.url.render_url(&vars).unwrap_or_default();
        if let Ok(mut url) = Url::parse(&base) {
            let joined = ids.iter().map(u64::to_string).collect::<Vec<_>>().join(";");
            url.set_path(&format!("/2.3/questions/{joined}/answers"));
            url.query_pairs_mut()
                .append_pair("order", "desc")
                .append_pair("sort", "votes")
                .append_pair(
                    "site",
                    vars.get("site").map_or("stackoverflow", String::as_str),
                )
                .append_pair("filter", "withbody")
                .append_pair("pagesize", &(ids.len() * 3).min(30).to_string());
            // A failed answers call keeps the questions: the search itself succeeded.
            if let Ok(Sent::Ok(r)) = reg.send(net, s, spec, &vars, q, Some(url)).await
                && let Ok(av) = json::parse(reg, s, &r)
                && wrapper(reg, s, &av).is_ok()
            {
                for a in av
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let (Some(qid), Some(body)) = (
                        a.get("question_id").and_then(Value::as_u64),
                        a.get("body").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    let list = answers.entry(qid).or_default();
                    if list.len() < ANSWERS_PER_QUESTION {
                        list.push((
                            a.get("score").and_then(Value::as_i64).unwrap_or(0),
                            a.get("is_accepted")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            body.to_string(),
                        ));
                    }
                }
            }
        }
    }

    Ok(found
        .into_iter()
        .map(|(mut h, qid)| {
            let mut parts = Vec::new();
            if let Some(b) = h.body.take() {
                parts.push(html_to_markdown(&b, &h.url));
            }
            for (score, accepted, body) in
                qid.and_then(|id| answers.remove(&id)).unwrap_or_default()
            {
                parts.push(format!(
                    "Answer (score {score}{}):\n\n{}",
                    if accepted { ", accepted" } else { "" },
                    html_to_markdown(&body, &h.url)
                ));
            }
            let body = parts
                .into_iter()
                .filter(|p| !p.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n---\n\n");
            h.body = (!body.is_empty()).then(|| super::cut(&body, super::MAX_BODY));
            h
        })
        .collect())
}

/// The common wrapper (`backoff`, `quota_remaining`, `error_id`).
fn wrapper(reg: &Registry, s: &Source, v: &Value) -> Result<(), SourceError> {
    if let Some(secs) = v.get("backoff").and_then(Value::as_u64) {
        let until = Instant::now() + Duration::from_secs(secs.min(3_600));
        reg.with_state(&s.id, |st| st.backoff_until = Some(until));
    }
    if v.get("quota_remaining").and_then(Value::as_i64) == Some(0) {
        let today = chrono::Utc::now().date_naive();
        reg.with_state(&s.id, |st| st.quota_day = Some(today));
    }
    if let Some(id) = v.get("error_id") {
        return Err(SourceError::Failed(format!(
            "Stack Exchange answered error {id}: {}",
            super::cut(
                v.get("error_message").and_then(Value::as_str).unwrap_or(""),
                200
            )
        )));
    }
    Ok(())
}

/// A post body (HTML) → markdown, hidden text removed (S3), code blocks kept.
pub(crate) fn html_to_markdown(html: &str, base: &Url) -> String {
    let doc = dom::parse(html);
    hidden::clean(&doc.document);
    let body = dom::body(&doc);
    let mut em = markdown::Emitter::new(base);
    em.walk(&body);
    let md = em
        .blocks
        .iter()
        .map(|b| b.md.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    if md.trim().is_empty() {
        super::template::strip_tags(html)
    } else {
        md
    }
}
