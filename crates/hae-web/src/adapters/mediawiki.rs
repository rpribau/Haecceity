//! MediaWiki Action API sources (`wikipedia`, `wiktionary`, `wikinews`, `wikidata`, `archwiki`). The request and
//! mapping are data; what is specific is the error object a wiki returns with status 200
//! (<https://www.mediawiki.org/wiki/API:Errors_and_warnings>) and the API:Etiquette rule of serial requests, which
//! the registry gate (`concurrency = 1`) and the fetcher's `api_docs` lane both enforce.

use serde_json::Value;

use super::SourceError;

/// `{"error": {"code": …, "info": …}}` → a failure that names the code (e.g. `ratelimited`, `maxlag`).
pub(crate) fn check(v: &Value) -> Result<(), SourceError> {
    match v.get("error") {
        Some(e) => Err(SourceError::Failed(format!(
            "the wiki answered an error: {} ({})",
            e.get("code").and_then(Value::as_str).unwrap_or("unknown"),
            super::cut(e.get("info").and_then(Value::as_str).unwrap_or(""), 200)
        ))),
        None => Ok(()),
    }
}
