//! A piece of a chat shared with the team (docs/design/CHATS-IN-ONTOLOGY.md §8.3): one signed
//! file `people/<login>/chat/<yyyy>/<mm>/<id>.json` per note or excerpt the person chose, read
//! in full and confirmed. CH1 fixed the shape; CH8 writes the builder, the gate, the reader and
//! the `Verb::ChatPiece` arm. Older readers ignore the folder (`build::classify` answers `None`).
//!
//! Never in a piece: the session id, a turn number, a time finer than the hour, the model, the
//! provider, token counts, tool names or output, absolute paths. Every piece is hostile text to
//! a reader's model.

use serde::{Deserialize, Serialize};

/// The folder of a person's pieces under `people/<login>/`.
pub const CHAT_DIR: &str = "chat";
/// A piece's file is at most this many bytes.
pub const PIECE_MAX_BYTES: usize = 8 * 1024;
/// A note's text, in characters (§8.1 level 2).
pub const NOTE_PIECE_CHARS: usize = 600;
/// An excerpt's text, in characters (§8.1 level 3).
pub const EXCERPT_CHARS: usize = 2_000;
/// `[A28]` Pieces one author may publish in a day before readers withhold the rest; a count of
/// its own, so a day of pieces cannot stop the same person's records.
pub const PIECES_PER_DAY: u32 = 20;
/// At most this many files in `about`.
pub const ABOUT_MAX: usize = 8;

/// What the piece holds: a note (the person's or rewritten text, 600 characters) or an excerpt
/// (a selection of one turn's prompt and final answer with parts cut out, nothing added).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    Note,
    Excerpt,
}

/// Whose words the text started from; a reader treats nothing differently by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaidBy {
    Person,
    Model,
    Both,
}

/// The chat a piece came from. `ref_` and `title` are filled only when that chat's work record
/// is already published (`[A14]` rule 4): else `title` is `""` and `ref` is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceSession {
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub ref_: Option<String>,
    #[serde(default)]
    pub title: String,
    /// `YYYY-MM-DD`.
    pub day: String,
}

/// A file the piece is about, repository-relative, walk-accepted, `team.redact` applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceAbout {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u32>,
}

/// `people/<login>/chat/<yyyy>/<mm>/<id>.json` (§8.3), signed like a record (`.sig`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPiece {
    pub v: u32,
    /// UUID v7.
    pub id: String,
    /// `acct:<host>/<login>`.
    pub author: String,
    /// The publishing key's fingerprint, `SHA256:…`.
    pub key: String,
    pub kind: PieceKind,
    /// Unix seconds, to the hour.
    pub built_at: u64,
    pub session: PieceSession,
    pub text: String,
    pub said_by: SaidBy,
    /// At most [`ABOUT_MAX`]; empty until the person adds a file.
    #[serde(default)]
    pub about: Vec<PieceAbout>,
    /// `repo:<repo id>`.
    pub repository: String,
    /// `card:…` or `null`.
    #[serde(default)]
    pub card: Option<String>,
}

/// The repository path of a piece built at `built_at` (UTC year and month of the hour).
pub fn piece_path(login: &str, id: &str, built_at: u64) -> String {
    let at = chrono::DateTime::from_timestamp(i64::try_from(built_at).unwrap_or(0), 0)
        .unwrap_or_default();
    format!("people/{login}/{CHAT_DIR}/{}/{id}.json", at.format("%Y/%m"))
}

/// `[A14]`, cut 1 of §11.5: level 3 (excerpts) is on since 0.3.2 (T64's retest, T65-001/002
/// fixed), still off for every person until `team.chats.share: "excerpts"` is in their own
/// config and each piece has its own gesture. If this is `false`, `"excerpts"` shares notes as
/// level 2 does and sharing a turn answers [`EXCERPTS_OFF`]; a reader takes an excerpt a newer
/// build signed either way (it is hostile text like every piece). The one switch.
pub const EXCERPTS_IN_THIS_BUILD: bool = true;
/// What sharing a turn answers while [`EXCERPTS_IN_THIS_BUILD`] is off (a build that switches it
/// off again).
pub const EXCERPTS_OFF: &str = "sharing an excerpt of a chat is not in this build; share a note \
     instead: /team share note <id>";
/// What every share gesture answers with `team.chats.share: "off"` (the default).
pub const SHARING_OFF: &str = "chat sharing is off: the web page turns it on, in Settings › Team \
     and forges › Sharing from a chat";
/// What sharing a turn answers while the level is only notes.
pub const NEEDS_EXCERPTS: &str = "sharing a turn needs Notes and excerpts: the web page chooses it, \
     in Settings › Team and forges › Sharing from a chat";
/// A piece's session title, in characters (a record's title cap).
pub const TITLE_MAX: usize = 100;

/// The least a line of an excerpt may be, unless it is a whole line of the turn (T61-007).
pub const EXCERPT_MIN_LINE: usize = 8;

/// What the person chose for a piece, and the text it may come from (§8.2).
#[derive(Debug, Clone)]
pub struct PieceDraft<'a> {
    /// `team.chats.level()`: `off`, `notes` or `excerpts`.
    pub level: &'a str,
    /// [`EXCERPTS_IN_THIS_BUILD`], a parameter so the tests reach both sides of the switch.
    pub excerpts: bool,
    /// What the gesture asks for: `share note` is a note, `share turn` an excerpt.
    pub kind: PieceKind,
    /// The box as the person left it.
    pub text: &'a str,
    /// `[A14]` rule 1, the eligible text: a note's text, or a turn's prompt (`Person`) and final
    /// answer (`Model`), before `scrub` (the builder applies it, the same to both sides).
    pub sources: &'a [(SaidBy, &'a str)],
    /// `acct:<host>/<login>`.
    pub author: &'a str,
    /// This machine's publishing key's fingerprint.
    pub key: &'a str,
    /// The chat's day, `YYYY-MM-DD`.
    pub day: &'a str,
    /// `[A14]` rule 4: `(ref, title)` of the chat's work record, only when it is published.
    pub published: Option<(&'a str, &'a str)>,
    /// The person may blank the title (it then leaves as `""`).
    pub keep_title: bool,
    /// The files the person added (`about` starts empty).
    pub about: &'a [PieceAbout],
    /// `repo:<id>` of the chat's repository.
    pub repository: Option<&'a str>,
    /// The card a note became, when it did.
    pub card: Option<&'a str>,
    pub scope: &'a crate::Scope,
    /// Values `scrub` hides (the engine's `secrets_of`).
    pub secrets: &'a [String],
    /// `team.redact`: path globs dropped from `about`.
    pub redact: &'a [String],
    /// `team.redact_labels`: regexes removed from the text and the title.
    pub redact_labels: &'a [String],
}

/// A piece exactly as it would leave, the lines shown under it and the hash its confirm sends.
#[derive(Debug, Clone, PartialEq)]
pub struct PieceView {
    pub piece: ChatPiece,
    /// The bytes that are signed and pushed.
    pub bytes: String,
    /// "names the variable …", "names the host …", and why an excerpt became a note: shown,
    /// never refused (`[A15]`).
    pub lines: Vec<String>,
    /// `[A14]` rule 3: 16 hex of SHA-256 of the file, its id and hour left out (both are made at
    /// the confirm).
    pub hash: String,
}

/// `[A14]`, `[A15]`: one pure builder for the view and the write of `/team share`. The checks of
/// §8.2 in order: sharing on, the level of the gesture, the eligible text, the caps, a
/// **refusal** for a credential shape (`hide_credentials(text) != text`: nothing is masked and
/// sent), the repository in the roster's scope, the files.
pub fn build_piece(draft: &PieceDraft<'_>, id: &str, now: u64) -> Result<PieceView, String> {
    if !matches!(draft.level, "notes" | "excerpts") {
        return Err(SHARING_OFF.into());
    }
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
    let text = clean(draft.text).trim().to_owned();
    if text.is_empty() {
        return Err("the piece is empty".into());
    }
    let sources: Vec<(SaidBy, String)> = (draft.sources.iter())
        .map(|(who, s)| (*who, clean(s)))
        .collect();
    let mut lines = Vec::new();
    let (kind, said_by) = match draft.kind {
        PieceKind::Excerpt => {
            if !draft.excerpts {
                return Err(EXCERPTS_OFF.into());
            }
            if draft.level != "excerpts" {
                return Err(NEEDS_EXCERPTS.into());
            }
            // `[A14]` rule 2 (T61-007): the box's lines are in the eligible text, in its order
            // (each after the one before), and each is a stretch of at least `EXCERPT_MIN_LINE`
            // characters or a whole line of the turn; else the box is a note. The first must be
            // found, or the selection did not start in a prompt or a final answer.
            let mut at = (0usize, 0usize);
            let mut whose = |line: &str| {
                for (i, (w, s)) in sources.iter().enumerate().skip(at.0) {
                    let from = if i == at.0 { at.1 } else { 0 };
                    if let Some(k) = s[from..].find(line)
                        && (line.chars().count() >= EXCERPT_MIN_LINE
                            || s.lines().any(|l| l.trim() == line))
                    {
                        at = (i, from + k + line.len());
                        return Some(*w);
                    }
                }
                None
            };
            let boxed: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            let found: Vec<Option<SaidBy>> = boxed.iter().map(|l| whose(l)).collect();
            if !boxed
                .first()
                .is_some_and(|l| sources.iter().any(|(_, s)| s.contains(l)))
            {
                return Err(
                    "an excerpt starts in the turn's prompt or final answer, and this text \
                     is not in either"
                        .into(),
                );
            }
            let mut who: Vec<SaidBy> = found.iter().flatten().copied().collect();
            let rewritten = found.iter().any(Option::is_none);
            if rewritten {
                who.push(SaidBy::Person);
                lines.push(format!(
                    "you changed the text, so it leaves as a note (at most {NOTE_PIECE_CHARS} \
                     characters), not an excerpt"
                ));
            }
            let kind = if rewritten {
                PieceKind::Note
            } else {
                PieceKind::Excerpt
            };
            (kind, said_of(&who))
        }
        PieceKind::Note => {
            let (who, source) = (sources.first()).map_or((SaidBy::Person, ""), |(w, s)| (*w, s));
            let who = match who {
                SaidBy::Model if text != source.trim() => SaidBy::Both,
                w => w,
            };
            (PieceKind::Note, who)
        }
    };
    let (cap, what) = match kind {
        PieceKind::Note => (NOTE_PIECE_CHARS, "a note"),
        PieceKind::Excerpt => (EXCERPT_CHARS, "an excerpt"),
    };
    let n = text.chars().count();
    if n > cap {
        return Err(format!(
            "{what} is at most {cap} characters and this one is {n}; cut it down"
        ));
    }
    let shaped = |t: &str| hae_protocol::text::hide_credentials(t) != t;
    if shaped(&text) {
        return Err(
            "the piece holds something shaped like a credential (a token, a key, a \
             password in a URL); take it out and try again"
                .into(),
        );
    }
    let repository = draft
        .repository
        .ok_or("this chat's project has no forge repository the team knows (git remote)")?;
    if !draft.scope.contains(repository) {
        return Err(format!(
            "{} is outside the team's scope",
            hae_protocol::text::visible(repository)
        ));
    }
    let title = match draft.published {
        Some((_, t)) if draft.keep_title => {
            clean(t).split_whitespace().collect::<Vec<_>>().join(" ")
        }
        _ => String::new(),
    };
    if title.chars().count() > TITLE_MAX || shaped(&title) {
        return Err("the chat's title cannot leave as it is; blank it (--no-title)".into());
    }
    if draft.about.len() > ABOUT_MAX {
        return Err(format!("a piece is about {ABOUT_MAX} files at most"));
    }
    let globs = {
        let mut set = globset::GlobSetBuilder::new();
        for g in draft.redact {
            let glob = (globset::GlobBuilder::new(g)
                .literal_separator(false)
                .build())
            .map_err(|e| format!("{} {g:?}: {e}", crate::NEVER_FILES))?;
            set.add(glob);
        }
        set.build().map_err(|e| e.to_string())?
    };
    let mut about = Vec::new();
    for a in draft.about {
        if !path_ok(&a.path) || a.start.zip(a.end).is_some_and(|(s, e)| s > e) {
            return Err(format!(
                "{} is not a file of the repository",
                hae_protocol::text::visible(&a.path)
            ));
        }
        if globs.is_match(&a.path) {
            lines.push(format!(
                "{} is left out (one of the files never published)",
                hae_protocol::text::visible(&a.path)
            ));
        } else {
            about.push(a.clone());
        }
    }
    let piece = ChatPiece {
        v: crate::FILE_VERSION,
        id: id.to_owned(),
        author: draft.author.to_owned(),
        key: draft.key.to_owned(),
        kind,
        built_at: now - now % crate::packet::BUILT_AT_GRANULARITY,
        session: PieceSession {
            ref_: draft.published.map(|(r, _)| r.to_owned()),
            title,
            day: draft.day.to_owned(),
        },
        text,
        said_by,
        about,
        repository: repository.to_owned(),
        card: draft.card.map(str::to_owned),
    };
    // The id may be the view's placeholder; the writer checks the real one (`run_verb`).
    let shape = ChatPiece {
        id: "0".into(),
        ..piece.clone()
    };
    piece_ok(&shape).map_err(|why| format!("not a piece a reader would take ({why})"))?;
    let bytes = crate::repo::json_bytes(&piece).map_err(|e| e.to_string())?;
    if bytes.len() > PIECE_MAX_BYTES {
        return Err(format!("a piece's file is at most {PIECE_MAX_BYTES} bytes"));
    }
    lines.extend(crate::cards::named_lines(&format!(
        "{}\n{}",
        piece.session.title, piece.text
    )));
    let hash = piece_hash(&piece);
    Ok(PieceView {
        piece,
        bytes: String::from_utf8_lossy(&bytes).into_owned(),
        lines,
        hash,
    })
}

fn said_of(who: &[SaidBy]) -> SaidBy {
    let person = who.contains(&SaidBy::Person) || who.contains(&SaidBy::Both);
    let model = who.contains(&SaidBy::Model) || who.contains(&SaidBy::Both);
    match (person, model) {
        (true, true) => SaidBy::Both,
        (false, true) => SaidBy::Model,
        _ => SaidBy::Person,
    }
}

/// `[A14]` rule 3: what a confirm names, the file with its id and hour blanked.
pub fn piece_hash(piece: &ChatPiece) -> String {
    use sha2::{Digest, Sha256};
    let blank = ChatPiece {
        id: String::new(),
        built_at: 0,
        ..piece.clone()
    };
    let bytes = crate::repo::json_bytes(&blank).unwrap_or_default();
    format!("{:x}", Sha256::digest(&bytes))[..16].to_owned()
}

/// A repository-relative path: no root, no home, no `..`, no backslash.
fn path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && !path.starts_with('~')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
}

/// The shape every piece has, for the writer and every reader: the version, a plain id, the
/// caps of its kind, a day, a salted reference or none, plain files, a repository key.
pub fn piece_ok(p: &ChatPiece) -> Result<(), &'static str> {
    let n = |s: &str| s.chars().count();
    let cap = match p.kind {
        PieceKind::Note => NOTE_PIECE_CHARS,
        PieceKind::Excerpt => EXCERPT_CHARS,
    };
    let plain = |s: &str| {
        !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let fits = p.v == crate::FILE_VERSION
        && plain(&p.id)
        && p.author.starts_with("acct:")
        && !p.text.trim().is_empty()
        && n(&p.text) <= cap
        && n(&p.session.title) <= TITLE_MAX
        && chrono::NaiveDate::parse_from_str(&p.session.day, "%Y-%m-%d").is_ok()
        && (p.session.ref_.as_deref()).is_none_or(|r| {
            r.strip_prefix("s:")
                .is_some_and(|h| h.len() == 16 && h.chars().all(|c| c.is_ascii_hexdigit()))
        })
        && p.about.len() <= ABOUT_MAX
        && p.about.iter().all(|a| path_ok(&a.path))
        && p.repository.starts_with("repo:")
        && n(&p.repository) <= 200
        && (p.card.as_deref()).is_none_or(|c| c.starts_with("card:") && n(c) <= 200);
    if fits { Ok(()) } else { Err("malformed") }
}

/// `[A17]`, the rule of [`crate::cards::origin`] for pieces: a piece's chat is the live session
/// row its `session.ref` names only when that row's author is the piece's author (references are
/// public in every record). A piece never makes or relabels a session row.
pub fn origin(
    store: &dyn hae_knowledge::Store,
    piece: &hae_knowledge::Node,
) -> Option<hae_knowledge::Node> {
    let reference = piece.extra.get("session")?.get("ref")?.as_str()?;
    let row = store
        .node(&format!("ses:{reference}"))
        .ok()
        .flatten()
        .filter(hae_knowledge::Node::live)?;
    (row.author.is_some() && row.author == piece.author).then_some(row)
}
