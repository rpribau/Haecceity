//! Card lines, withdrawals and team-only cards (docs/design/KNOWLEDGE-CORE-2.md §5.2, §5.4, §6.3,
//! §7.1, §7.2; audit F11). Types: TK0, FROZEN; reading and writing: TK2.
//!
//! `people/<login>/cards.<key8>.jsonl` (+ `.sig` of the whole file, rewritten on each append): the
//! person's own pins and confirmed links, append-only, one file per publishing key so two
//! machines never write one file. `people/<login>/withdrawn.jsonl` (+ `.sig`). `cards/<id>.json`
//! (+ `.sig`): a team-only card, one author each.

use serde::{Deserialize, Serialize};

pub const WITHDRAWN_FILE: &str = "withdrawn.jsonl";
pub const CARDS_DIR: &str = "cards";
/// A team-only card's title (characters).
pub const CARD_TITLE_MAX: usize = 100;
/// A card's body head (characters), mirrored or team-only.
pub const CARD_BODY_MAX: usize = 300;
/// Lines in one `cards.<key8>.jsonl`.
pub const CARD_LINES_MAX: usize = 50_000;

/// `cards.<key8>.jsonl` for a key's `key8` ([`crate::KeyEntry::key8`]).
pub fn cards_file(key8: &str) -> String {
    format!("cards.{key8}.jsonl")
}

/// One line of `cards.<key8>.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardLine {
    pub v: u32,
    /// Unix seconds.
    pub at: u64,
    pub kind: CardLineKind,
    /// A card key.
    pub card: String,
    /// The packet's `session.ref` (a session's link), when the line is about one session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// `<repo id>@<branch>`: a lead confirming a branch confirms every session of it (§6.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// `backlog`, `next`, `doing`, `review`, `done`: the lane of a pin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    /// `acct:<host>/<login>` of the person who pressed the key.
    pub by: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardLineKind {
    /// A confirmed link of a session (or a branch) to the card.
    Link,
    /// "No card" for a session or a branch (triage).
    NoCard,
    /// A status pin.
    Pin,
    /// A pin or a link taken back.
    Unpin,
}

/// One line of `withdrawn.jsonl` (§5.4): every reader expires the packet's rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withdrawn {
    pub v: u32,
    pub packet: String,
    pub at: u64,
}

/// `cards/<id>.json`: a team-only card (§7.1), key `card:<team hash>/<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardFile {
    pub v: u32,
    /// UUID v7.
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// `acct:<host>/<login>`.
    pub author: String,
    /// RFC 3339.
    pub created: String,
    /// `open` or `closed`.
    pub state: String,
    /// `repo:<repo id>` the card is about, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
}
