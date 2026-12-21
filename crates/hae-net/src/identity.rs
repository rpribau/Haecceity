//! The declared identity of every request (WEB-ENGINE.md §3.2). Final in WE0.
//!
//! Two product tokens so a site can allow one and refuse the other: `Haecceity-Fetch` for requests a person's
//! session asked for, `HaecceityBot` for the crawler and `hae-search`. No other identifying header is sent,
//! and a request is never retried under another identity.

use crate::Role;

/// The public page that says who we are, what we honour and how to block us.
/// Published 2026-12-19 on the owner's GitHub Pages; its text is `docs/BOT.md` (rebuild from `docs/bot-page/`).
/// The release gate in `docs/RELEASING.md` fails if the old reserved placeholder comes back (Q2).
pub const BOT_URL: &str = "https://rpribau.github.io/haecceity-bot/";

/// Product token of `Role::Fetch` (user-triggered requests: tools, `/web`, CLI, skill downloads).
pub const FETCH_TOKEN: &str = "Haecceity-Fetch";

/// Product token of `Role::Crawl` (the opt-in crawler and `hae-search`).
pub const CRAWL_TOKEN: &str = "HaecceityBot";

/// `Haecceity-Fetch/<version> (+<BOT_URL>)` or `HaecceityBot/<version> (+<BOT_URL>)`.
pub fn user_agent(role: Role) -> String {
    let token = match role {
        Role::Fetch => FETCH_TOKEN,
        Role::Crawl => CRAWL_TOKEN,
    };
    format!("{token}/{} (+{BOT_URL})", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_agents_are_declared_and_honest() {
        let v = env!("CARGO_PKG_VERSION");
        assert_eq!(
            user_agent(Role::Fetch),
            format!("Haecceity-Fetch/{v} (+https://rpribau.github.io/haecceity-bot/)")
        );
        assert_eq!(
            user_agent(Role::Crawl),
            format!("HaecceityBot/{v} (+https://rpribau.github.io/haecceity-bot/)")
        );
        for role in [Role::Fetch, Role::Crawl] {
            let ua = user_agent(role);
            assert!(!ua.contains("Mozilla") && !ua.contains("Chrome"), "{ua}");
            assert!(ua.is_ascii() && !ua.contains(['\r', '\n']), "{ua}");
        }
    }
}
