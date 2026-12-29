//! Notes: ideas and decisions of a chat, kept by the person (docs/design/CHATS-IN-ONTOLOGY.md
//! §7; CH4). The file of record is `<data_dir>/chats/notes/<project hash>.jsonl` (`[A18]`: under
//! the chats folder, which the credential gate keeps from every tool in every mode), `0600`,
//! append-only, one JSON object per line: a note, a later `{"drop": "<id>"}`, or a later
//! `{"card_of": "<id>", "card": "<card key>"}` when the note became a card. The knowledge store
//! mirrors each live note as `mem:note/<id>` (`hae_knowledge::observe`'s `Note` arm); a rebuild
//! reads this file again, so deleting `<data_dir>/knowledge/` loses nothing the person wrote.
//!
//! A note is never saved silently: only `/note` (the person's typed text, or **keep** of what
//! the model tier named, after it is shown) writes one, and only where a person drives the
//! engine (`commands::acts_for_person`). No tool, hook or model call writes this file.

use std::io::Write;
use std::path::{Path, PathBuf};

use hae_knowledge::observe::{NOTE_CHARS, NOTE_PREFIX};
use hae_knowledge::{Batch, Observation};
use serde::{Deserialize, Serialize};

/// Live notes in one project; the next one is refused.
pub const NOTES_MAX: usize = 2_000;
/// The `v` of a note line.
pub const NOTE_VERSION: u32 = 1;

/// One note line of the file (§7.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub v: u32,
    /// UUID v7.
    pub id: String,
    /// Unix seconds.
    pub at: u64,
    /// Scrubbed and with credential shapes hidden before it was written; at most [`NOTE_CHARS`].
    pub text: String,
    /// The chat it was saved from, and its turn (the journal's or `turn_starts`' numbering).
    pub session: Option<String>,
    pub turn: Option<u32>,
    /// Whose words the text is: `person` (typed) or `model` (kept from a model-named node).
    pub said_by: String,
    /// `model` when kept from what the model tier named; else `None`.
    pub suggested_by: Option<String>,
    /// The card key it became, when the line was written with one.
    pub card: Option<String>,
}

/// A line of the file: a note, or a later fact about one.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Line {
    Drop { drop: String },
    Card { card_of: String, card: String },
    Note(Note),
}

/// What the person asks to save.
#[derive(Debug, Clone, Default)]
pub struct NewNote {
    pub text: String,
    pub session: Option<String>,
    pub turn: Option<u32>,
    pub suggested_by: Option<String>,
}

/// `<data_dir>/chats/notes/<project hash>.jsonl`, the hash being the project's store folder name
/// (`hae_knowledge::store_dir`).
pub fn path(data_dir: &Path, project_root: &Path) -> PathBuf {
    let store = hae_knowledge::store_dir(data_dir, project_root);
    let hash = store.file_name().map_or_else(
        || "project".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    hae_knowledge::journal::chats_dir(data_dir)
        .join("notes")
        .join(format!("{hash}.jsonl"))
}

/// The live notes of `path`, oldest first (drops and card lines applied). A missing file, a
/// link, or a line that does not parse (a torn last line, a hand edit) gives nothing for it.
pub fn read(path: &Path) -> Vec<Note> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Vec::new();
    };
    if !meta.is_file() {
        return Vec::new();
    }
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut notes: Vec<Note> = Vec::new();
    for line in text.lines() {
        match serde_json::from_str::<Line>(line) {
            Ok(Line::Note(n)) if n.v == NOTE_VERSION && !notes.iter().any(|m| m.id == n.id) => {
                notes.push(n)
            }
            Ok(Line::Drop { drop }) => notes.retain(|n| n.id != drop),
            Ok(Line::Card { card_of, card }) => {
                if let Some(n) = notes.iter_mut().find(|n| n.id == card_of) {
                    n.card = Some(card);
                }
            }
            _ => {}
        }
    }
    notes
}

/// The note `id` names: the whole id or a prefix of at least 8 characters that only one note has.
pub fn find<'a>(notes: &'a [Note], id: &str) -> Result<&'a Note, String> {
    let id = id.trim();
    if let Some(n) = notes.iter().find(|n| n.id == id) {
        return Ok(n);
    }
    let hits: Vec<&Note> = if id.len() >= 8 {
        notes.iter().filter(|n| n.id.starts_with(id)).collect()
    } else {
        Vec::new()
    };
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "no note {} in this project (/note lists them)",
            hae_protocol::visible(id)
        )),
        _ => Err(format!(
            "{} names more than one note; give more of its id",
            hae_protocol::visible(id)
        )),
    }
}

/// The text as it is written: scrubbed with every known secret, credential shapes hidden,
/// trimmed. `Err` for an empty text or one over [`NOTE_CHARS`].
pub fn clean(text: &str, secrets: &[String]) -> Result<String, String> {
    let text = hae_protocol::text::hide_credentials(&hae_protocol::text::scrub(text, secrets));
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err("a note needs some text".into());
    }
    let n = text.chars().count();
    if n > NOTE_CHARS {
        return Err(format!(
            "a note is at most {NOTE_CHARS} characters (this one is {n})"
        ));
    }
    Ok(text)
}

/// Save a note (the caller is the person's gesture). Under the file's lock: the cap of
/// [`NOTES_MAX`] live notes, then one appended line.
pub fn save(path: &Path, new: NewNote, secrets: &[String], now: u64) -> Result<Note, String> {
    let text = clean(&new.text, secrets)?;
    let note = Note {
        v: NOTE_VERSION,
        id: hae_team::cards::new_id(),
        at: now,
        text,
        session: new.session,
        turn: new.turn,
        said_by: if new.suggested_by.is_some() {
            "model".into()
        } else {
            "person".into()
        },
        suggested_by: new.suggested_by,
        card: None,
    };
    let line = serde_json::to_string(&note).map_err(|e| e.to_string())?;
    locked(path, || {
        if read(path).len() >= NOTES_MAX {
            return Err(format!(
                "this project has {NOTES_MAX} notes, the most it keeps; /note drop <id> one first"
            ));
        }
        append(path, &line)
    })?;
    Ok(note)
}

/// Drop note `id`: a later `{"drop": id}` line. The dropped note is returned.
pub fn drop(path: &Path, id: &str) -> Result<Note, String> {
    locked(path, || {
        let notes = read(path);
        let note = find(&notes, id)?.clone();
        append(path, &serde_json::json!({ "drop": note.id }).to_string())?;
        Ok(note)
    })
}

/// Record that note `id` became `card`.
pub fn set_card(path: &Path, id: &str, card: &str) -> Result<Note, String> {
    locked(path, || {
        let notes = read(path);
        let mut note = find(&notes, id)?.clone();
        append(
            path,
            &serde_json::json!({ "card_of": note.id, "card": card }).to_string(),
        )?;
        note.card = Some(card.to_owned());
        Ok(note)
    })
}

/// CH7 (§9.4 step 3): the notes of `session` lose their chat and turn, or with `drop` go; the
/// file is written again whole (live notes only, a card folded into its note), so no line of it
/// names the chat any more. Under the file's lock; a temporary file renamed over it, `0600`.
/// `(unlinked, dropped)` notes.
pub fn forget_session(
    path: &Path,
    session: &str,
    drop: bool,
) -> Result<(Vec<Note>, Vec<Note>), String> {
    locked(path, || {
        let mut notes = read(path);
        let (mine, _): (Vec<&Note>, Vec<&Note>) = notes
            .iter()
            .partition(|n| n.session.as_deref() == Some(session));
        if mine.is_empty() && !std::fs::read(path).is_ok_and(|b| contains(&b, session)) {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut unlinked = Vec::new();
        let mut dropped = Vec::new();
        notes.retain_mut(|n| {
            if n.session.as_deref() != Some(session) {
                return true;
            }
            if drop {
                dropped.push(n.clone());
                return false;
            }
            n.session = None;
            n.turn = None;
            unlinked.push(n.clone());
            true
        });
        rewrite(path, &notes)?;
        Ok((unlinked, dropped))
    })
}

/// The notes of `session` that cite one of `turns` lose their turn and keep their chat
/// (docs/design/REWIND.md §6.5): the number will be another turn's. Each with the turn it lost,
/// for [`link_turns`].
pub fn unlink_turns(
    path: &Path,
    session: &str,
    turns: &[u32],
) -> Result<Vec<(String, u32)>, String> {
    change_turns(path, |n| {
        let lost = n.turn.filter(|t| turns.contains(t))?;
        (n.session.as_deref() == Some(session)).then(|| {
            n.turn = None;
            (n.id.clone(), lost)
        })
    })
}

/// `/redo`: the notes [`unlink_turns`] unlinked cite their turns again; one the person dropped
/// since stays dropped. How many.
pub fn link_turns(path: &Path, session: &str, notes: &[(String, u32)]) -> Result<usize, String> {
    let linked = change_turns(path, |n| {
        let (id, turn) = notes.iter().find(|(id, _)| *id == n.id)?;
        (n.turn.is_none() && n.session.as_deref() == Some(session)).then(|| {
            n.turn = Some(*turn);
            (id.clone(), *turn)
        })
    })?;
    Ok(linked.len())
}

/// `change` over every live note, under the file's lock; the file is written again when one
/// changed.
fn change_turns(
    path: &Path,
    change: impl FnMut(&mut Note) -> Option<(String, u32)>,
) -> Result<Vec<(String, u32)>, String> {
    // No note was ever saved here: no folder and no lock file is made for it.
    if !path.exists() {
        return Ok(Vec::new());
    }
    locked(path, || {
        let mut notes = read(path);
        let changed: Vec<_> = notes.iter_mut().filter_map(change).collect();
        if !changed.is_empty() {
            rewrite(path, &notes)?;
        }
        Ok(changed)
    })
}

/// The file written again whole, a temporary file renamed over it.
fn rewrite(path: &Path, notes: &[Note]) -> Result<(), String> {
    let mut text = String::new();
    for n in notes {
        text.push_str(&serde_json::to_string(n).map_err(|e| e.to_string())?);
        text.push('\n');
    }
    crate::chat_forget::replace_file(path, text.as_bytes())
        .map_err(|e| format!("cannot write the notes file: {e}"))
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// The store's view of a note.
pub fn observation(note: &Note) -> Observation {
    Observation::Note {
        id: note.id.clone(),
        text: note.text.clone(),
        session: note.session.clone(),
        turn: note.turn,
        suggested_by: note.suggested_by.clone(),
        card: note.card.clone(),
        at: note.at,
    }
}

/// The batch that mirrors `notes` into a project store, with a `Card` node for each card a note
/// links (labelled by `card_label`, else its key) so the `links` edge has its end.
pub fn mirror(notes: &[Note], secrets: &[String], card_label: &dyn Fn(&str) -> String) -> Batch {
    let mut batch = Batch::default();
    for note in notes {
        let b = hae_knowledge::observe(&observation(note), secrets);
        batch.nodes.extend(b.nodes);
        batch.edges.extend(b.edges);
        if let Some(card) = &note.card {
            batch.nodes.push(hae_knowledge::NewNode {
                key: card.clone(),
                kind: hae_knowledge::NodeKind::Card,
                label: card_label(card)
                    .chars()
                    .take(hae_team::cards::CARD_TITLE_MAX)
                    .collect(),
                text: String::new(),
                origin: hae_knowledge::Origin::Det,
                source: "team".into(),
                confidence: 1.0,
                evidence: hae_knowledge::Evidence::default(),
                valid_from: note.at,
                extra: serde_json::json!({}),
                trust: hae_knowledge::Trust::Structural,
                author: None,
                packet: None,
            });
        }
    }
    batch.sort();
    batch
}

/// The batch that removes a dropped note's row.
pub fn unmirror(id: &str) -> Batch {
    Batch {
        expire: vec![format!("{NOTE_PREFIX}{id}")],
        ..Batch::default()
    }
}

fn locked<T>(path: &Path, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    if let Some(dir) = path.parent() {
        make_dirs(dir)?;
    }
    crate::staging::locked(path, f).map_err(|e| format!("cannot lock the notes file: {e}"))?
}

/// The chats folder and its `notes/` folder, `0700`.
fn make_dirs(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot make the notes folder: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for d in [Some(dir), dir.parent()].into_iter().flatten() {
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        }
    }
    Ok(())
}

/// One line at the end of `path` (`0600`), never through a link. A torn last line (no final
/// newline) is closed first, so it stays one bad line and the new one parses.
fn append(path: &Path, line: &str) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && !meta.is_file()
    {
        return Err("the notes file is not a plain file; refusing to write through it".into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true).read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // shortcut: the link check above and this open are two steps (no O_NOFOLLOW without a
        // new dependency); the folder is denied to every tool, so only the person's own
        // processes can race it.
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("cannot write the notes file: {e}"))?;
    let torn = std::fs::read(path)
        .ok()
        .is_some_and(|b| !b.is_empty() && !b.ends_with(b"\n"));
    let text = format!("{}{line}\n", if torn { "\n" } else { "" });
    file.write_all(text.as_bytes())
        .map_err(|e| format!("cannot write the notes file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(text: &str) -> NewNote {
        NewNote {
            text: text.into(),
            session: Some("s1".into()),
            turn: Some(2),
            suggested_by: None,
        }
    }

    #[test]
    fn save_read_drop_and_card() {
        let tmp = tempfile::tempdir().unwrap();
        let p = path(tmp.path(), tmp.path());
        assert!(p.starts_with(tmp.path().join("chats").join("notes")));
        // `[A18]`: inside the chats folder the credential gate keeps from every tool.
        assert!(hae_knowledge::journal::is_chats_path(tmp.path(), &p));
        let a = save(&p, new("Retry three times"), &[], 10).unwrap();
        let b = save(&p, new("Fail with the invoice id"), &[], 11).unwrap();
        assert_eq!(a.said_by, "person");
        assert_eq!(read(&p).len(), 2);
        drop(&p, &a.id).unwrap();
        set_card(&p, &b.id, "card:t/1").unwrap();
        let live = read(&p);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].card.as_deref(), Some("card:t/1"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&p), 0o600);
            assert_eq!(mode(p.parent().unwrap()), 0o700);
        }
        assert!(find(&live, "nope-nope").is_err());
        assert_eq!(find(&live, &b.id[..13]).unwrap().id, b.id);
    }

    #[test]
    fn two_writers_at_once_lose_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let p = path(tmp.path(), tmp.path());
        std::thread::scope(|s| {
            for w in 0..2 {
                let p = &p;
                s.spawn(move || {
                    for i in 0..20 {
                        save(p, new(&format!("writer {w} note {i}")), &[], 1).unwrap();
                    }
                });
            }
        });
        assert_eq!(read(&p).len(), 40);
    }

    #[test]
    fn a_torn_last_line_is_skipped_and_the_next_one_parses() {
        let tmp = tempfile::tempdir().unwrap();
        let p = path(tmp.path(), tmp.path());
        save(&p, new("first"), &[], 1).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(br#"{"v":1,"id":"torn","at":2,"te"#).unwrap();
        save(&p, new("third"), &[], 3).unwrap();
        let texts: Vec<String> = read(&p).into_iter().map(|n| n.text).collect();
        assert_eq!(texts, ["first", "third"]);
    }

    #[test]
    fn the_cap_refuses_the_next_note() {
        let tmp = tempfile::tempdir().unwrap();
        let p = path(tmp.path(), tmp.path());
        make_dirs(p.parent().unwrap()).unwrap();
        let mut text = String::new();
        for i in 0..NOTES_MAX {
            let n = Note {
                v: 1,
                id: format!("id-{i}"),
                at: 1,
                text: "x".into(),
                session: None,
                turn: None,
                said_by: "person".into(),
                suggested_by: None,
                card: None,
            };
            text.push_str(&serde_json::to_string(&n).unwrap());
            text.push('\n');
        }
        std::fs::write(&p, text).unwrap();
        let err = save(&p, new("one more"), &[], 1).unwrap_err();
        assert!(err.contains("/note drop"), "{err}");
        drop(&p, "id-0").unwrap();
        save(&p, new("one more"), &[], 1).unwrap();
    }

    #[test]
    fn secrets_and_credential_shapes_are_hidden_before_the_write() {
        let tmp = tempfile::tempdir().unwrap();
        let p = path(tmp.path(), tmp.path());
        let secrets = ["sk-configured-value-123".to_owned()];
        let token = concat!("gh", "p_abcdefghijklmnopqrstuvwxyz0123456789");
        save(
            &p,
            new(&format!("keys sk-configured-value-123 and {token}")),
            &secrets,
            1,
        )
        .unwrap();
        let bytes = std::fs::read_to_string(&p).unwrap();
        assert!(!bytes.contains("sk-configured-value-123"), "{bytes}");
        assert!(!bytes.contains(token), "{bytes}");
        assert!(clean(&"x".repeat(NOTE_CHARS + 1), &[]).is_err());
        assert!(clean("   ", &[]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_neither_read_nor_written_through() {
        let tmp = tempfile::tempdir().unwrap();
        let p = path(tmp.path(), tmp.path());
        make_dirs(p.parent().unwrap()).unwrap();
        let target = tmp.path().join("elsewhere.jsonl");
        std::fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, &p).unwrap();
        assert!(save(&p, new("x"), &[], 1).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "");
        assert!(read(&p).is_empty());
    }

    #[test]
    fn the_mirror_is_a_confirmed_note_with_its_turn_and_card() {
        let note = Note {
            v: 1,
            id: "019b".into(),
            at: 5,
            text: "Retry".into(),
            session: Some("s1".into()),
            turn: Some(3),
            said_by: "model".into(),
            suggested_by: Some("model".into()),
            card: Some("card:t/9".into()),
        };
        let b = mirror(&[note], &[], &|_| "Retry the export".into());
        let n = b.nodes.iter().find(|n| n.key == "mem:note/019b").unwrap();
        assert_eq!(n.trust, hae_knowledge::Trust::Confirmed);
        assert_eq!(n.origin, hae_knowledge::Origin::User);
        assert_eq!(n.extra["suggested_by"], "model");
        let card = b.nodes.iter().find(|n| n.key == "card:t/9").unwrap();
        assert_eq!(card.label, "Retry the export");
        let rel: Vec<_> = b
            .edges
            .iter()
            .map(|e| (e.relation, e.dst_key.as_str()))
            .collect();
        assert!(rel.contains(&(hae_knowledge::Relation::Records, "turn:s1/3")));
        assert!(rel.contains(&(hae_knowledge::Relation::Links, "card:t/9")));
    }
}
