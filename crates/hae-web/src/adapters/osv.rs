//! OSV (`POST https://api.osv.dev/v1/query`, <https://google.github.io/osv.dev/post-v1-query/>): the only
//! source that POSTs. The body is built here, as JSON, from the planner's package signal; nothing else of the
//! query or the conversation is sent.

use hae_net::Bytes;
use serde_json::json;

use super::SourceQuery;

/// `{"package": {"name", "ecosystem"}, "version"?}`; `None` without a package.
pub(crate) fn body(q: &SourceQuery) -> Option<Bytes> {
    let p = q.package.as_ref()?;
    let ok = |s: &str| !s.is_empty() && s.len() <= 214 && !s.chars().any(char::is_control);
    if !ok(&p.name) || !ok(&p.ecosystem) {
        return None;
    }
    let mut v = json!({"package": {"name": p.name, "ecosystem": p.ecosystem}});
    if let Some(ver) = p.version.as_deref().filter(|v| ok(v)) {
        v["version"] = json!(ver);
    }
    Some(Bytes::from(v.to_string()))
}
