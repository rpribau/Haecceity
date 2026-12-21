//! `robots.txt` and site signals (§3.3, S11; WE2).
//!
//! `texting_robots` does the RFC 9309 group selection and matching (\[A22\]): our product token by role
//! (`haecceity-fetch` or `haecceitybot`), matched as a whole token case-insensitively, all its groups combined,
//! else the `*` group; longest match wins, a tie goes to allow, `*` and `$`, `/robots.txt` always allowed. Our own
//! pre-pass reads what it does not: whether a group names our token (an `api_docs` source obeys such a group, Q15)
//! and the `Content-Signal:` lines of the selected group. Fetch status rules (4xx allow, 5xx and unreachable
//! disallow, the 30-day copy) live in `lib.rs` next to the fetch.

use std::time::Duration;

use crate::{NetError, Role, identity};

/// A parsed `robots.txt` for one origin and one role's token.
#[derive(Debug)]
pub struct Robots {
    rules: Rules,
    /// The origin was not reached for a reason of ours (DNS or connect, a private address, the lists, our bucket or
    /// slots): the page request fails with it, never as a robots refusal (T45-016, T45-020).
    refused: Option<NetError>,
    names_us: bool,
    crawl_delay: Option<Duration>,
    sitemaps: Vec<String>,
    signals: Signals,
}

#[derive(Debug)]
enum Rules {
    AllowAll,
    DisallowAll,
    Parsed(texting_robots::Robot),
}

impl Robots {
    /// What RFC 9309 asks when `robots.txt` cannot be read (5xx, timeout, network error).
    pub fn disallow_all() -> Robots {
        Robots::with(Rules::DisallowAll)
    }

    /// What RFC 9309 allows when `robots.txt` is "unavailable" (any 4xx).
    pub fn allow_all() -> Robots {
        Robots::with(Rules::AllowAll)
    }

    fn with(rules: Rules) -> Robots {
        Robots {
            rules,
            refused: None,
            names_us: false,
            crawl_delay: None,
            sitemaps: Vec::new(),
            signals: Signals::default(),
        }
    }

    /// Disallow-all because the origin could not be reached at all (DNS or connect): for the `https` attempt of an
    /// `http` URL this means "try plain http", not "the site forbids it".
    pub(crate) fn refused(why: NetError) -> Robots {
        Robots {
            refused: Some(why),
            ..Robots::disallow_all()
        }
    }

    pub(crate) fn refusal(&self) -> Option<&NetError> {
        self.refused.as_ref()
    }

    /// Parse a `robots.txt` body (already cut at 500 KiB) for `role`'s token. A body the parser cannot read at
    /// all is treated as disallow-all (fail closed).
    pub fn parse(body: &[u8], role: Role) -> Robots {
        let token = token(role);
        // RFC 9309 §2.2: a line ends with CR, LF or CRLF; the parser only splits on LF. A leading BOM is not a key.
        let text = String::from_utf8_lossy(body);
        let body = text
            .trim_start_matches('\u{feff}')
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let rules = normalise_rules(&body);
        let body = body.as_bytes();
        let robot = match texting_robots::Robot::new(&token, rules.as_bytes()) {
            Ok(r) => r,
            Err(e) => {
                tracing::info!("robots.txt not readable ({e}); treated as disallow-all");
                return Robots::disallow_all();
            }
        };
        let pre = prepass(body, &token);
        Robots {
            refused: None,
            crawl_delay: robot
                .delay
                .filter(|d| d.is_finite() && *d > 0.0)
                .map(|d| Duration::from_secs_f32(d.min(86_400.0))),
            sitemaps: robot.sitemaps.clone(),
            rules: Rules::Parsed(robot),
            names_us: pre.names_us,
            signals: pre.signals,
        }
    }

    /// Whether `path_and_query` (as sent, percent-encoded) may be fetched.
    pub fn allows(&self, path_and_query: &str) -> bool {
        match &self.rules {
            Rules::AllowAll => true,
            Rules::DisallowAll => path_and_query == "/robots.txt",
            Rules::Parsed(r) => r.allowed(&normalise(path_and_query)),
        }
    }

    /// True when a group names our token (not just `*`): such a group is obeyed even by an `api_docs` source.
    pub fn names_us(&self) -> bool {
        self.names_us
    }

    /// `Crawl-delay` of the selected group, honoured in full (\[A2\]).
    pub fn crawl_delay(&self) -> Option<Duration> {
        self.crawl_delay
    }

    pub fn sitemaps(&self) -> &[String] {
        &self.sitemaps
    }

    /// `Content-Signal` of the selected group (`ai-input=no`, `search=no`).
    pub fn signals(&self) -> Signals {
        self.signals
    }
}

/// The product token as `robots.txt` names it, lower-case.
fn token(role: Role) -> String {
    match role {
        Role::Fetch => identity::FETCH_TOKEN,
        Role::Crawl => identity::CRAWL_TOKEN,
    }
    .to_ascii_lowercase()
}

/// One form for a rule and a request path (RFC 9309 §2.2.2, T45-015): percent-encoded unreserved characters are
/// decoded (`%7E` → `~`, `%62` → `b`, as RFC 3986 §6.2.2.2 makes them equivalent), every other escape gets
/// upper-case hex (`%c3%a9` → `%C3%A9`), and raw non-ASCII bytes are encoded (`é` → `%C3%A9`). Reserved characters
/// stay distinct (`%2F` is not `/`).
fn normalise(path: &str) -> String {
    let b = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            if v.is_ascii_alphanumeric() || b"-._~".contains(&v) {
                out.push(v as char);
            } else {
                out.push_str(&format!("%{v:02X}"));
            }
            i += 3;
            continue;
        }
        if b[i].is_ascii() {
            out.push(b[i] as char);
        } else {
            out.push_str(&format!("%{:02X}", b[i]));
        }
        i += 1;
    }
    out
}

/// The body with every `Allow`/`Disallow` value in [`normalise`]'s form, so both sides of a match are compared
/// alike. Other lines are left as written.
fn normalise_rules(body: &str) -> String {
    body.split('\n')
        .map(|line| {
            let Some((k, v)) = line.split_once(':') else {
                return line.to_owned();
            };
            let key = k.trim().trim_start_matches('\u{feff}').to_ascii_lowercase();
            if key != "allow" && key != "disallow" {
                return line.to_owned();
            }
            let value = v.split('#').next().unwrap_or("").trim();
            format!("{k}: {}", normalise(value))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Pre {
    names_us: bool,
    signals: Signals,
}

/// Groups as RFC 9309 §2.1 forms them: consecutive `user-agent` lines open a group, rules follow. Collects the
/// `Content-Signal` lines of the groups that name our token (or of `*` when none does) and of lines before the
/// first group.
fn prepass(body: &[u8], token: &str) -> Pre {
    let text = String::from_utf8_lossy(body);
    let mut groups: Vec<(Vec<String>, Vec<String>)> = Vec::new();
    let mut global: Vec<String> = Vec::new();
    let mut in_agents = false;
    for raw in text.split(['\n', '\r']) {
        let line = raw
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('\u{feff}');
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_owned());
        if k == "user-agent" {
            if !in_agents {
                groups.push((Vec::new(), Vec::new()));
                in_agents = true;
            }
            if let Some(g) = groups.last_mut() {
                g.0.push(v.to_ascii_lowercase());
            }
            continue;
        }
        in_agents = false;
        if k == "content-signal" {
            match groups.last_mut() {
                Some(g) => g.1.push(v),
                None => global.push(v),
            }
        }
    }
    let names_us = groups
        .iter()
        .any(|(agents, _)| agents.iter().any(|a| a == token));
    let wanted = if names_us { token } else { "*" };
    let mut signals = Signals::default();
    let selected = groups
        .iter()
        .filter(|(agents, _)| agents.iter().any(|a| a == wanted))
        .flat_map(|(_, s)| s.iter());
    for value in global.iter().chain(selected) {
        for pair in value.split(',') {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            let no = v.trim().eq_ignore_ascii_case("no");
            match k.trim().to_ascii_lowercase().as_str() {
                "ai-input" if no => signals.no_ai_input = true,
                "search" if no => signals.no_search = true,
                _ => {}
            }
        }
    }
    Pre { names_us, signals }
}

/// Why a response was allowed to be fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobotsDecision {
    /// `robots.txt` allows the path for our token.
    Allowed,
    /// A registry source with `basis = "api_docs"` (Q15); no group names our token.
    ApiDocs,
    /// The request was for `robots.txt` itself.
    Exempt,
}

/// Site and page signals from `Content-Signal:` and `X-Robots-Tag` (§3.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Signals {
    /// `ai-input=no`, or `noai`: never shown to the model.
    pub no_ai_input: bool,
    /// `search=no`: never recorded in the index, never crawled.
    pub no_search: bool,
    pub noindex: bool,
    /// The result shows title and URL only.
    pub nosnippet: bool,
}

/// A request refused because the site's signals forbid it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the site asks that its pages not be used this way (Content-Signal {signal}) [{host}]")]
pub struct SignalBlock {
    pub host: String,
    /// The signal as written, e.g. `ai-input=no`.
    pub signal: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_only_unreserved() {
        assert_eq!(normalise("/%70rivate/%7Ex?a=%2F"), "/private/~x?a=%2F");
        assert_eq!(normalise("/%"), "/%");
        assert_eq!(normalise("/%4"), "/%4");
    }

    #[test]
    fn prepass_selects_our_group_for_signals() {
        let txt = b"Content-Signal: search=yes\nUser-agent: *\nContent-Signal: ai-input=no\n\nUser-agent: haecceity-fetch\nAllow: /\n";
        let p = prepass(txt, "haecceity-fetch");
        assert!(p.names_us && !p.signals.no_ai_input);
        let p = prepass(txt, "haecceitybot");
        assert!(!p.names_us && p.signals.no_ai_input);
    }
}
