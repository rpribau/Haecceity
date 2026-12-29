//! The words of chats in the knowledge core (docs/design/CHATS-IN-ONTOLOGY.md §2, §15 Q10), in
//! ONE table: the owner has not yet seen them (CH0's mock is where they are chosen), so every
//! rendering, every `unknown` reason and the frame sentence take them from here. Change a word
//! in [`chat_word!`] and every surface that prints it follows. The JSON names of the contract
//! (`How::as_str`, the kind names `session`, `turn`) are not words and do not change with them.

/// The table, as a macro so the words can be used in `concat!` for constants (the `unknown`
/// reasons) as well as in `format!`.
#[macro_export]
macro_rules! chat_word {
    (chat) => {
        "chat"
    };
    (chats) => {
        "chats"
    };
    (note) => {
        "note"
    };
    (notes) => {
        "notes"
    };
    (piece) => {
        "piece"
    };
    (made) => {
        "made"
    };
    (carried) => {
        "carried"
    };
    (probable) => {
        "probable"
    };
    (partly) => {
        "partly"
    };
    (listed) => {
        "listed"
    };
    (unknown) => {
        "unknown"
    };
}

pub const CHAT: &str = chat_word!(chat);
pub const CHATS: &str = chat_word!(chats);
pub const NOTE: &str = chat_word!(note);
pub const NOTES: &str = chat_word!(notes);
pub const PIECE: &str = chat_word!(piece);
pub const MADE: &str = chat_word!(made);
pub const CARRIED: &str = chat_word!(carried);
pub const PROBABLE: &str = chat_word!(probable);
pub const PARTLY: &str = chat_word!(partly);
pub const LISTED: &str = chat_word!(listed);
pub const UNKNOWN: &str = chat_word!(unknown);

/// The word a person reads for a `produced` edge's [`crate::How`].
pub fn how(h: crate::How) -> &'static str {
    match h {
        crate::How::Made => MADE,
        crate::How::Carried => CARRIED,
        crate::How::Probable => PROBABLE,
        crate::How::Listed => LISTED,
    }
}

/// The word for a commit of an answer: [`how`], or `partly` when some of the chat's lines are
/// proven in it.
pub fn of(m: &crate::MadeCommit) -> &'static str {
    match m.partly {
        Some(_) => PARTLY,
        None => how(m.how),
    }
}

/// `3 of 5 runs of its lines (41 lines)`.
pub fn runs(p: &crate::Partly) -> String {
    format!(
        "{} of {} {} of its lines ({} lines)",
        p.runs,
        p.of,
        if p.of == 1 { "run" } else { "runs" },
        p.lines
    )
}

/// `1 chat`, `2 chats`.
pub fn chats(n: usize) -> String {
    format!("{n} {}", if n == 1 { CHAT } else { CHATS })
}
