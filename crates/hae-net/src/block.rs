//! Block and challenge-page detection (§3.1 "Block detection" and "Status handling" \[A3\]). A detected block
//! stops: the host is marked for one hour for that role and is never retried, solved, or fetched another way.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::header::HeaderMap;

use crate::Role;

pub(crate) const BLOCK_FOR: Duration = Duration::from_secs(3600);
/// How much of a body is looked at for markers.
pub(crate) const SNIFF: usize = 64 * 1024;

const BODY_MARKERS: &[&str] = &[
    "just a moment",
    "challenge-platform",
    "attention required",
    "access denied",
    "captcha",
    "g-recaptcha",
    "h-captcha",
    "cf-turnstile",
    "are you a robot",
    "pardon our interruption",
    "request unsuccessful. incapsula",
];
const VENDORS: &[&str] = &[
    "cloudflare",
    "akamaighost",
    "datadome",
    "perimeterx",
    "awselb",
];

/// A block seen in the status and headers alone: any 418, `cf-mitigated: challenge`, or a bot-protection
/// vendor's `Server` with 403 or 503. Returns the marker for the log.
pub(crate) fn from_head(status: u16, headers: &HeaderMap) -> Option<String> {
    if status == 418 {
        return Some("status 418".into());
    }
    let h = |n: &str| {
        headers
            .get(n)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    if h("cf-mitigated").contains("challenge") {
        return Some("cf-mitigated: challenge".into());
    }
    let server = h("server");
    if matches!(status, 403 | 503)
        && let Some(v) = VENDORS.iter().find(|v| server.contains(*v))
    {
        return Some(format!("server {v} with {status}"));
    }
    None
}

/// A challenge marker in the first 64 KiB of a body.
pub(crate) fn body_marker(body: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(&body[..body.len().min(SNIFF)]).to_ascii_lowercase();
    BODY_MARKERS.iter().copied().find(|m| text.contains(m))
}

/// A `200` page that is mostly a challenge: under 200 characters of visible text and a marker (a CAPTCHA
/// served as 200). A normal long page that mentions "captcha" is not a block.
pub(crate) fn short_challenge(body: &[u8]) -> Option<&'static str> {
    let marker = body_marker(body)?;
    (visible_text_len(&body[..body.len().min(SNIFF)]) < 200).then_some(marker)
}

/// Characters outside tags, `<script>` and `<style>` (rough: enough to tell a challenge from a page).
fn visible_text_len(body: &[u8]) -> usize {
    let s = String::from_utf8_lossy(body).to_ascii_lowercase();
    let mut n = 0;
    let mut rest = s.as_str();
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            let skip_to = ["script", "style"]
                .iter()
                .find(|t| rest[1..].starts_with(*t))
                .and_then(|t| rest.find(&format!("</{t}")).map(|i| i + 2 + t.len()));
            let end = skip_to.unwrap_or(0);
            match rest[end..].find('>') {
                Some(i) => rest = &rest[end + i + 1..],
                None => break,
            }
        } else {
            if !c.is_whitespace() {
                n += 1;
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    n
}

/// Hosts that refused us, per role, for one hour.
#[derive(Default)]
pub(crate) struct Blocked(Mutex<HashMap<(String, Role), Instant>>);

impl Blocked {
    pub(crate) fn mark(&self, host: &str, role: Role) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((host.to_owned(), role), Instant::now() + BLOCK_FOR);
    }

    pub(crate) fn is_blocked(&self, host: &str, role: Role) -> bool {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(&(host.to_owned(), role)) {
            Some(until) if *until > Instant::now() => true,
            Some(_) => {
                map.remove(&(host.to_owned(), role));
                false
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers() {
        let mut h = HeaderMap::new();
        assert!(from_head(418, &h).is_some());
        assert!(from_head(403, &h).is_none());
        h.insert("server", "cloudflare".parse().unwrap());
        assert!(from_head(403, &h).is_some() && from_head(200, &h).is_none());
        let page = format!(
            "<html><body><p>{}</p><p>We use a captcha on signup.</p></body></html>",
            "word ".repeat(100)
        );
        assert!(short_challenge(page.as_bytes()).is_none());
        let challenge = "<html><head><script>var x='long script text that is not visible at all, '.repeat(9)</script></head><body>Just a moment...</body></html>";
        assert_eq!(short_challenge(challenge.as_bytes()), Some("just a moment"));
    }
}
