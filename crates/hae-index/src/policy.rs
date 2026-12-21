//! The record policy (§3.11, §4.4 [A5]). `Index::record` applies [`decide`] to every page; the rows that depend on
//! the HTTP exchange rather than the page (`no-store`, a source key, an error status) are [`response_recordable`],
//! which the engine (WE9) checks before it calls `record`, because `Page` does not carry them. The remaining rows are
//! the engine's by construction: `index.record: false` means no index is opened, and a denied host is never fetched.

use hae_web::Page;

/// Pages with less extracted text than this are not recorded.
pub const MIN_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Not recorded; the reason is for the debug log.
    Skip(&'static str),
    /// Recorded in full.
    Full,
    /// `nosnippet`: title and URL only are kept.
    TitleOnly,
}

pub fn decide(page: &Page) -> Decision {
    let s = &page.signals;
    if !matches!(page.url.scheme(), "http" | "https") {
        Decision::Skip("not an http(s) page")
    } else if s.noindex {
        Decision::Skip("noindex")
    } else if s.no_search {
        Decision::Skip("Content-Signal search=no")
    } else if s.no_ai_input {
        Decision::Skip("Content-Signal ai-input=no or noai")
    } else if page.markdown.trim().chars().count() < MIN_CHARS {
        Decision::Skip("under 200 characters of text")
    } else if s.nosnippet {
        Decision::TitleOnly
    } else {
        Decision::Full
    }
}

/// The exchange-level rows: only a 2xx answer without `Cache-Control: no-store`, fetched without a source key.
/// The engine (`hae-web`, which records) holds the one definition; this name stays for WE8's callers.
pub use hae_web::engine::response_recordable;
