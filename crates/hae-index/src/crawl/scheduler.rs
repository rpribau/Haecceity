//! What the crawler may queue and when it comes back (§3.12): the trap rules (\[A17\]), the depth limit and the
//! recrawl interval.

use url::Url;

/// Session pages are depth 0; their outlinks and their hosts' sitemap entries 1; links found there 2. Links on a
/// depth-2 page are not queued.
pub const MAX_DEPTH: u32 = 2;
/// Links queued from one page.
pub const MAX_LINKS_PER_PAGE: usize = 200;
/// A host whose `Crawl-delay` asks more than this is skipped by the crawler (§3.4).
pub const MAX_CRAWL_DELAY_SECS: u64 = 60;

pub const HOUR: i64 = 3600;
pub const DAY: i64 = 24 * HOUR;
/// First recrawl one day after a fetch; doubled on no change (max 30 days), halved on change (min 6 h).
pub const FIRST_INTERVAL: i64 = DAY;
pub const MIN_INTERVAL: i64 = 6 * HOUR;
pub const MAX_INTERVAL: i64 = 30 * DAY;

/// The next recrawl interval: doubles when the page did not change (`304` or the same bytes), halves when it did.
pub fn next_interval(interval: i64, changed: bool) -> i64 {
    if changed {
        (interval / 2).max(MIN_INTERVAL)
    } else {
        interval.saturating_mul(2).min(MAX_INTERVAL)
    }
}

/// Why a URL is never queued (\[A17\]), or `None` when it may be. The "same canonical URL never twice" and "50
/// query-string URLs per host per day" rules live in the frontier.
pub fn trap(url: &Url) -> Option<&'static str> {
    if !matches!(url.scheme(), "http" | "https") {
        return Some("not http(s)");
    }
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Some("no host, or credentials in the URL");
    }
    let path = url.path();
    // arXiv's terms forbid storing and serving e-prints (\[A1\]); this crawler also runs in `hae-search`.
    if url
        .host_str()
        .is_some_and(|h| h == "arxiv.org" || h.ends_with(".arxiv.org"))
        && ["/pdf/", "/e-print/", "/src/"]
            .iter()
            .any(|p| path.starts_with(p))
    {
        return Some("arXiv e-print");
    }
    if path.len() > 200 {
        return Some("path over 200 characters");
    }
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segs.len() > 8 {
        return Some("path deeper than 8 segments");
    }
    if segs.windows(4).any(|w| w[0] == w[2] && w[1] == w[3]) {
        return Some("repeated path segments");
    }
    if calendar(&segs) {
        return Some("calendar-like path");
    }
    if path.to_ascii_lowercase().contains(";jsessionid=") {
        return Some("session id");
    }
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.len() > 3 {
        return Some("more than 3 query parameters");
    }
    for (k, v) in &pairs {
        let k = k.to_ascii_lowercase();
        if matches!(
            k.as_str(),
            "sid" | "phpsessid" | "jsessionid" | "sessionid" | "session_id"
        ) || hex_run(v) >= 32
        {
            return Some("session id");
        }
    }
    if segs.iter().any(|s| hex_run(s) >= 32) {
        return Some("session id");
    }
    None
}

/// `/2026/12/12/`-style dates in a path: a year segment followed by a month (and day) segment. Archives like
/// that are endless; a session page's own dated URL is a seed and never goes through this check.
fn calendar(segs: &[&str]) -> bool {
    let num = |s: &str, len: usize, max: u32| {
        s.len() == len && s.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n))
    };
    segs.windows(2).any(|w| {
        w[0].len() == 4
            && w[0]
                .parse::<u32>()
                .is_ok_and(|y| (1900..=2200).contains(&y))
            && (num(w[1], 2, 12) || num(w[1], 1, 12))
    })
}

/// The longest run of hex digits.
fn hex_run(s: &str) -> usize {
    let (mut best, mut cur) = (0, 0);
    for c in s.chars() {
        if c.is_ascii_hexdigit() {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Option<&'static str> {
        trap(&Url::parse(s).unwrap())
    }

    #[test]
    fn traps_of_a17() {
        assert_eq!(t("https://a.example/docs/page.html"), None);
        assert_eq!(t("https://a.example/s?q=1&page=2&sort=x"), None);
        assert!(t("https://a.example/s?a=1&b=2&c=3&d=4").is_some());
        assert!(t(&format!("https://a.example/{}", "x".repeat(201))).is_some());
        assert!(t("https://a.example/1/2/3/4/5/6/7/8/9").is_some());
        assert!(t("https://a.example/a/b/a/b/").is_some());
        assert!(t("https://a.example/x/a/b/a/b").is_some());
        assert_eq!(t("https://a.example/a/a/b/c"), None);
        assert!(t("https://a.example/page?sid=1").is_some());
        assert!(t("https://a.example/page?PHPSESSID=1").is_some());
        assert!(t("https://a.example/page;jsessionid=ABC").is_some());
        assert!(t("https://a.example/page?t=0123456789abcdef0123456789abcdef").is_some());
        assert!(t("https://a.example/s/0123456789abcdef0123456789abcdef/x").is_some());
        assert!(t("https://a.example/2026/12/12/").is_some());
        assert!(t("https://a.example/blog/2026/7/").is_some());
        assert_eq!(t("https://a.example/blog/2026/post.html"), None);
        assert!(t("ftp://a.example/x").is_some());
        assert!(t("https://u:p@a.example/x").is_some());
        assert_eq!(t("https://a.example/paper.PDF"), None);
        assert!(t("https://arxiv.org/pdf/2601.00001v1").is_some());
        assert!(t("https://export.arxiv.org/e-print/2601.00001").is_some());
        assert_eq!(t("https://arxiv.org/abs/2601.00001"), None);
    }

    #[test]
    fn recrawl_interval_doubles_and_halves_within_bounds() {
        assert_eq!(next_interval(DAY, false), 2 * DAY);
        assert_eq!(next_interval(20 * DAY, false), MAX_INTERVAL);
        assert_eq!(next_interval(DAY, true), 12 * HOUR);
        assert_eq!(next_interval(8 * HOUR, true), MIN_INTERVAL);
    }
}
