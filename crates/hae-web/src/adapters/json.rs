//! JSON sources: the body is parsed and the `[response]` mapping picks the items (§3.7.1). A JSON source that
//! answers HTML, or an answer without the item list, is "mapping broke": the second in a row disables the source
//! for the process.

use hae_net::Response;
use serde_json::Value;

use super::SourceError;
use super::template::Item;
use crate::registry::{Registry, Source};

/// HTML where data was expected: a maintenance page, a login wall, a changed API.
pub(crate) fn looks_html(resp: &Response) -> bool {
    let ct = resp.content_type.to_ascii_lowercase();
    if ct.starts_with("text/html") || ct.starts_with("application/xhtml") {
        return true;
    }
    let head = String::from_utf8_lossy(&resp.body[..resp.body.len().min(512)]).to_ascii_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}

pub(crate) fn broke(reg: &Registry, s: &Source, why: &str) -> SourceError {
    let off = reg.record_broken(&s.id, why);
    SourceError::Failed(format!(
        "{}: {why} (mapping broke{})",
        s.title,
        if off {
            "; source disabled for this session"
        } else {
            ""
        }
    ))
}

pub(crate) fn parse(reg: &Registry, s: &Source, resp: &Response) -> Result<Value, SourceError> {
    if looks_html(resp) {
        return Err(broke(reg, s, "answered HTML where JSON was expected"));
    }
    serde_json::from_slice(&resp.body)
        .map_err(|e| SourceError::Failed(format!("{}: unreadable JSON ({e})", s.title)))
}

/// The items at `response.items`: an array, or one object. Anything else means the mapping no longer fits.
pub(crate) fn items<'a>(
    reg: &Registry,
    s: &Source,
    v: &'a Value,
) -> Result<Vec<&'a dyn Item>, SourceError> {
    match v.pointer(&s.response.items) {
        Some(Value::Array(a)) => Ok(a.iter().map(|x| x as &dyn Item).collect()),
        Some(o @ Value::Object(_)) => Ok(vec![o as &dyn Item]),
        _ => Err(broke(
            reg,
            s,
            &format!("no item list at {:?}", s.response.items),
        )),
    }
}
