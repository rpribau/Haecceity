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
    /// CHATS-IN-ONTOLOGY.md §7.3 (CH1 the field, CH4 the writer): the salted reference
    /// `s:<16 hex>` of the chat the card came from, written only when the author's
    /// `team.chats.share` is not `off`. A reader resolves it only to a session row of the
    /// card's own author (`[A17]`). Older readers ignore it (no `hae-team` type denies unknown
    /// fields); absent, the card's bytes are what 0.3.0 wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_session: Option<String>,
}

/// `[A17]` The chat a team card came from: the session row its `from_session` names, only when
/// that row is live and its author is the card's author (references are public in every
/// record, so anyone could name someone else's). `None` otherwise, and for a card without one.
pub fn origin(
    store: &dyn hae_knowledge::Store,
    card: &hae_knowledge::Node,
) -> Option<hae_knowledge::Node> {
    let reference = card.extra.get("from_session")?.as_str()?;
    let row = store
        .node(&format!("ses:{reference}"))
        .ok()
        .flatten()
        .filter(hae_knowledge::Node::live)?;
    (row.author.is_some() && row.author == card.author).then_some(row)
}

/// A new UUID v7: a team card's id, and (CH4) a note's, for crates without `uuid`.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// What a person typed or confirmed for a new team-only card (CHATS-IN-ONTOLOGY.md §7.3, CH4).
#[derive(Debug, Clone)]
pub struct CardDraft<'a> {
    pub title: &'a str,
    pub body: &'a str,
    /// `acct:<host>/<login>`.
    pub author: &'a str,
    /// `repo:<repo id>` of the session's repository; `None` for a card about no repository.
    pub repository: Option<&'a str>,
    /// The chat's salted reference, already left out by the caller when `team.chats.share` is
    /// `off`.
    pub from_session: Option<&'a str>,
    pub scope: &'a crate::Scope,
    /// Values `scrub` hides (the engine's `secrets_of`).
    pub secrets: &'a [String],
    /// `team.redact_labels`.
    pub redact_labels: &'a [String],
}

/// A card exactly as it would leave, with the lines shown under it and the hash its confirm
/// sends back.
#[derive(Debug, Clone, PartialEq)]
pub struct CardView {
    pub file: CardFile,
    /// The bytes that are signed and pushed.
    pub bytes: String,
    /// "names the variable …", "names the host …": shown, never refused (`[A15]`).
    pub lines: Vec<String>,
    /// 12 hex of SHA-256 of what the person decides on (title, body, repository, origin): the
    /// id and the time are made at the confirm.
    pub hash: String,
}

/// `[A15]` One pure check for the view and the write of `/card new`: `scrub` with every known
/// secret, `team.redact_labels`, the caps (a title over [`CARD_TITLE_MAX`] is refused, a body is
/// cut to [`CARD_BODY_MAX`]), the repository in the roster's scope, and a **refusal** when the
/// text holds a credential shape (`hide_credentials(text) != text`): nothing is masked and sent.
pub fn build_card(draft: &CardDraft<'_>, id: &str, created: &str) -> Result<CardView, String> {
    let res = (draft.redact_labels.iter())
        .map(|r| regex::Regex::new(r).map_err(|e| format!("{} {r:?}: {e}", crate::NEVER_WORDS)))
        .collect::<Result<Vec<_>, _>>()?;
    let clean = |text: &str| {
        let mut t = hae_protocol::text::scrub(text, draft.secrets);
        for re in &res {
            t = re.replace_all(&t, "").into_owned();
        }
        t
    };
    let title = clean(draft.title)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() {
        return Err("a card needs a title".into());
    }
    if title.chars().count() > CARD_TITLE_MAX {
        return Err(format!(
            "a card's title is at most {CARD_TITLE_MAX} characters"
        ));
    }
    let whole = clean(draft.body);
    let mut body: String = whole.trim().chars().take(CARD_BODY_MAX).collect();
    // T100-005: a cut is said to be one, within the cap every reader checks.
    if whole.trim().chars().count() > CARD_BODY_MAX {
        body.pop();
        body.push('…');
    }
    for (what, text) in [("title", &title), ("body", &body)] {
        if hae_protocol::text::hide_credentials(text) != *text {
            return Err(format!(
                "the card's {what} holds something shaped like a credential (a token, a key, a \
                 password in a URL); take it out and try again"
            ));
        }
    }
    if let Some(repo) = draft.repository
        && !draft.scope.contains(repo)
    {
        return Err(format!(
            "{} is outside the team's scope",
            hae_protocol::text::visible(repo)
        ));
    }
    let file = CardFile {
        v: crate::FILE_VERSION,
        id: id.to_owned(),
        title,
        body,
        author: draft.author.to_owned(),
        created: created.to_owned(),
        state: "open".into(),
        repository: draft.repository.map(str::to_owned),
        labels: Vec::new(),
        assignees: Vec::new(),
        from_session: draft.from_session.map(str::to_owned),
    };
    let bytes = crate::repo::json_bytes(&file)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| e.to_string())?;
    let lines = named_lines(&format!("{}\n{}", file.title, file.body));
    let hash = card_hash(&file);
    Ok(CardView {
        file,
        bytes,
        lines,
        hash,
    })
}

/// `[A15]` The names of variables and the hosts a text holds, as lines shown under its box
/// ("names the variable …", "names the host …"): the skill scanner's two findings, refusing
/// nothing. A card's and a piece's (CH8).
pub fn named_lines(text: &str) -> Vec<String> {
    let scanned = hae_skills::bundle::File {
        path: "card.txt".into(),
        bytes: text.as_bytes().to_vec(),
        executable: false,
    };
    let mut lines: Vec<String> = hae_skills::scan_files(&[scanned])
        .findings
        .into_iter()
        .filter_map(|f| {
            let what = f.what;
            if let Some(rest) = what.strip_prefix("credential named") {
                Some(format!("names the variable{rest}"))
            } else {
                (what.strip_prefix("network endpoint")).map(|rest| format!("names the host{rest}"))
            }
        })
        .collect();
    lines.dedup();
    lines
}

/// What a confirm of `/card new` names: the card less its id and its time.
fn card_hash(card: &CardFile) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for part in [
        card.title.as_str(),
        card.body.as_str(),
        card.author.as_str(),
        card.repository.as_deref().unwrap_or(""),
        card.from_session.as_deref().unwrap_or(""),
    ] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    format!("{:x}", h.finalize())[..12].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../../hae-protocol/tests/fixtures/shapes.rs");

    fn draft<'a>(title: &'a str, body: &'a str, scope: &'a crate::Scope) -> CardDraft<'a> {
        CardDraft {
            title,
            body,
            author: "acct:forge.test/alice",
            repository: Some("repo:forge.test/acme/billing"),
            from_session: None,
            scope,
            secrets: &[],
            redact_labels: &[],
        }
    }

    fn scope() -> crate::Scope {
        crate::Scope {
            organizations: vec!["forge.test/acme".into()],
            repositories: vec![],
        }
    }

    #[test]
    fn a_card_is_built_capped_scrubbed_and_hashed() {
        let scope = scope();
        let body = "b".repeat(400);
        let view = build_card(&draft("  Retry   the export ", &body, &scope), "id1", "t").unwrap();
        assert_eq!(view.file.title, "Retry the export");
        assert_eq!(view.file.body.chars().count(), CARD_BODY_MAX);
        assert!(view.file.body.ends_with('…'));
        assert!(view.bytes.contains("\"id\": \"id1\""), "{}", view.bytes);
        assert!(!view.bytes.contains("from_session"), "absent when off");
        // the id and the time are not part of what the person confirms
        let again = build_card(&draft("Retry the export", &body, &scope), "id2", "u").unwrap();
        assert_eq!(view.hash, again.hash);
        let other = build_card(&draft("Retry the import", &body, &scope), "id1", "t").unwrap();
        assert_ne!(view.hash, other.hash);
        let secrets = ["hunter2-secret".to_owned()];
        let d = CardDraft {
            secrets: &secrets,
            ..draft("Rotate hunter2-secret", "", &scope)
        };
        assert!(!build_card(&d, "i", "t").unwrap().bytes.contains("hunter2"));
    }

    #[test]
    fn refusals_name_the_reason() {
        let scope = scope();
        let refused = |d: CardDraft<'_>| build_card(&d, "i", "t").unwrap_err();
        assert!(refused(draft("", "x", &scope)).contains("needs a title"));
        assert!(refused(draft(&"t".repeat(101), "", &scope)).contains("at most 100"));
        let token = concat!("use gh", "p_abcdefghijklmnopqrstuvwxyz0123456789 here");
        assert!(refused(draft("ok", token, &scope)).contains("shaped like a credential"));
        assert!(refused(draft(token, "", &scope)).contains("title holds"));
        let out = CardDraft {
            repository: Some("repo:forge.test/other/x"),
            ..draft("ok", "", &scope)
        };
        assert!(refused(out).contains("outside the team's scope"));
    }

    /// T107-006: in the title or the body, slashes in the secret or not.
    #[test]
    fn t107_006_a_secret_with_slashes_is_refused_and_a_path_is_not() {
        let scope = scope();
        let build = |title: &str, body: &str| build_card(&draft(title, body, &scope), "i", "t");
        for secret in SECRETS {
            let why = build("ok", &format!("use {secret} now")).unwrap_err();
            assert!(why.contains("shaped like a credential"), "{secret}: {why}");
            if secret.chars().count() <= CARD_TITLE_MAX {
                let why = build(secret, "").unwrap_err();
                assert!(why.contains("title holds"), "{secret}: {why}");
            }
        }
        // A URL's user and password are taken out of the text before the person reads it.
        for (url, password) in URLS {
            let bytes = build(url, url).map(|v| v.bytes).unwrap_or_default();
            for part in password.split(['/', '@', '?']).filter(|p| p.len() > 1) {
                assert!(!bytes.contains(part), "{part}: {bytes}");
            }
        }
        for path in PATHS {
            let view = build(path, &format!("read {path} now")).unwrap();
            assert_eq!(view.file.title, *path);
            assert!(view.file.body.contains(path), "{path}");
        }
    }

    /// T107-017: a secret in a link's path is refused, its query is taken out, a plain link stays.
    #[test]
    fn t107_017_a_secret_in_a_link_does_not_leave() {
        let scope = scope();
        let build = |title: &str, body: &str| build_card(&draft(title, body, &scope), "i", "t");
        for (link, _) in PATH_LINKS {
            let why = build("ok", &format!("see {link} now")).unwrap_err();
            assert!(why.contains("body holds"), "{link}: {why}");
            if link.len() <= CARD_TITLE_MAX {
                let why = build(link, "").unwrap_err();
                assert!(why.contains("title holds"), "{link}: {why}");
            }
        }
        for (link, secret) in QUERY_LINKS {
            let bytes = build(link, link).unwrap().bytes;
            assert!(!bytes.contains(secret), "{bytes}");
        }
        for link in PLAIN_LINKS {
            let view = build("ok", &format!("see {link} now")).unwrap();
            assert!(view.file.body.contains(link), "{link}");
        }
    }

    #[test]
    fn names_and_hosts_are_lines_not_refusals() {
        let scope = scope();
        let view = build_card(
            &draft(
                "Set OPENAI_API_KEY in CI",
                "see https://ci.example.org/settings",
                &scope,
            ),
            "i",
            "t",
        )
        .unwrap();
        assert!(
            view.lines.iter().any(|l| l.starts_with("names the")),
            "{:?}",
            view.lines
        );
    }
}
