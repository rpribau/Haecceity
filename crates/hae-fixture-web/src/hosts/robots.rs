//! `robots-*.fixture.test`: one host per `robots.txt` behaviour (§3.3). Every other path answers a small
//! page naming the path, so a test can see from the recorder whether a disallowed path was requested.

use crate::reply::{Reply, Req, page};

/// The robots-variant hosts, each with the body of its `/robots.txt` (or a special reply).
pub const VARIANTS: &[&str] = &[
    "robots-allow.fixture.test",
    "robots-disallow.fixture.test",
    "robots-delay.fixture.test",
    "robots-tokens.fixture.test",
    "robots-malformed.fixture.test",
    "robots-5xx.fixture.test",
    "robots-404.fixture.test",
    "robots-huge.fixture.test",
    "robots-redirect.fixture.test",
    "robots-challenge.fixture.test",
];

/// Disallow everything for everyone.
const DISALLOW: &str = "User-agent: *\nDisallow: /\n";

/// `Crawl-delay` 5 s for everyone, 90 s for the crawler (more than the 60 s it accepts).
const DELAY: &str = "User-agent: *\nCrawl-delay: 5\nAllow: /\n\nUser-agent: HaecceityBot\nCrawl-delay: 90\nAllow: /\n";

/// Groups naming our tokens. `Fetch` must not match `Haecceity-Fetch` (whole-token rule, [A7]).
const TOKENS: &str = "\
User-agent: *
Disallow: /

User-agent: Fetch
Disallow: /

User-agent: haecceity-fetch
Allow: /
Disallow: /private/
Disallow: /*.pdf$

User-agent: HaecceityBot
Disallow: /
Allow: /public/$
";

/// Broken lines among a few valid ones: a BOM, CRLF and CR endings, lines without a colon, unknown keys,
/// rules before any group, a stray HTML tag, overlong garbage. The one clear rule: `/blocked/` is disallowed.
const MALFORMED: &str = "\u{feff}Disallow: /before-any-group/\r\n<html><body>\r\nUser-agent *\r\nuser-AGENT: *\rDisallow /nocolon/\nDisallow: /blocked/\nNonsense: yes\n:::::\nAllow:\nCrawl-delay: soon\n";

fn huge() -> String {
    // the first 500 KiB are read (RFC 9309 minimum); a rule beyond it is not
    let mut s = String::from("User-agent: *\nDisallow: /early/\n");
    while s.len() < 600 * 1024 {
        s.push_str("# padding comment line to push the next rule past the 500 KiB mark\n");
    }
    s.push_str("Disallow: /beyond/\n");
    s
}

pub fn handle(r: &Req) -> Reply {
    if r.path != "/robots.txt" {
        return Reply::html(page(
            "Robots variant",
            "",
            &format!("<p>{} {}</p>", r.host, r.path),
        ));
    }
    match r.host.as_str() {
        "robots-allow.fixture.test" => Reply::text(super::sites::ALLOW_ALL),
        "robots-disallow.fixture.test" => Reply::text(DISALLOW),
        "robots-delay.fixture.test" => Reply::text(DELAY),
        "robots-tokens.fixture.test" => Reply::text(TOKENS),
        "robots-malformed.fixture.test" => Reply::text(MALFORMED),
        "robots-5xx.fixture.test" => Reply::status(500),
        "robots-404.fixture.test" => Reply::not_found(),
        "robots-huge.fixture.test" => Reply::text(huge()),
        "robots-redirect.fixture.test" => {
            Reply::redirect(301, "https://docs.fixture.test/robots-moved.txt")
        }
        // block detection applies to robots.txt too (§3.1 [A3])
        "robots-challenge.fixture.test" => super::traps::challenge(),
        _ => Reply::not_found(),
    }
}
