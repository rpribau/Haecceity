//! GitHub search (`github-repos`, `github-issues`): one host bucket shared by both (10 searches a minute keyless,
//! 30 with the user's token, sent as `Authorization: Bearer` to `api.github.com` only). A rate-limited answer is a
//! 403 or 429 with `x-ratelimit-remaining: 0` (<https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api>);
//! the fetcher turns it into `Blocked`/`RateLimited`, `adapters::net_error` names the cause. A 200 without `items`
//! but with a `message` is GitHub's error shape.

use serde_json::Value;

use super::SourceError;

pub(crate) fn check(v: &Value) -> Result<(), SourceError> {
    match (v.get("items"), v.get("message").and_then(Value::as_str)) {
        (None, Some(m)) => Err(SourceError::Failed(format!(
            "GitHub answered: {}",
            super::cut(m, 200)
        ))),
        _ => Ok(()),
    }
}
