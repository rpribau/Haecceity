//! Forgetting a chat (docs/design/CHATS-IN-ONTOLOGY.md §9.4; CH7). A promise to the person,
//! defined by a test (`tests/chat_forget.rs`: an id and planted phrases and words, then every
//! byte of the temporary data and state folders searched), not by a list of calls. In order:
//!
//! 1. **Shared copies**: the chat's published work record and each piece of it this person
//!    shared are withdrawn (`Verb::Withdraw`; one not pushed is reported as still shared), and their rows deleted from
//!    this machine's team store.
//! 2. **The store**: every row of the chat deleted, the search index's terms with them, the file
//!    rewritten and its log truncated, and a tombstone (`KnowledgeCore::forget_chat`).
//! 3. **Notes**: unlinked from the chat (they are the person's words), or dropped with `--notes`.
//! 4. **Files**: the chat's pictures (AT2), its checkpoints (REWIND.md RW1) and its session file, the trace, the journal, the spill
//!    folders of its truncated tool outputs (and its subagents'), the team core's local state for
//!    it and its queued packets; and every line naming it in the line files of the state folder
//!    (the ledger, the web request log, the log).
//!
//! A chat this engine has open is refused (the engine saves it after every step). Only a person
//! at a surface may forget (`commands::acts_for_person`); there is no shell verb (`[A13]`).

use std::path::{Path, PathBuf};

use hae_knowledge::journal;
use serde::Serialize;

use crate::knowledge::KnowledgeCore;
use crate::team::TeamCore;

/// What forget cannot reach, said in the ask and the answer.
pub const CANNOT_REACH: &str = "Forget cannot reach: the team repository's history and every \
teammate's clone of it (a withdrawn item stays there); the provider that received the chat; \
backups you made; a MEMORY.md or learned.md entry written during it; the web engine's cache of \
pages it read; a card made from one of its notes (withdraw the card on its own); a piece you \
shared before its work record was published (it names no chat: withdraw it with /team \
withdraw); a chat made from it with /branch (forget that one too); a copy open in another hae \
(close it there first, or it comes back at its next save).";

/// T61-003: the copies of the store the product set aside itself (`core.sqlite.corrupt-<unix>`,
/// with their `-wal` and `-shm`), beside the live one. Each holds every chat of the project as it
/// was and may not open, so forget does not rewrite them: it names them, and the person decides.
/// T64-003: the team store is a store of the same kind, set aside the same way.
pub fn set_aside_copies(core: &KnowledgeCore, team: Option<&TeamCore>) -> Vec<String> {
    let mut found = aside_of(core.store().as_ref());
    if let Some(team) = team {
        found.extend(aside_of(team.store().as_ref()));
    }
    found.sort();
    found.dedup();
    found
}

fn aside_of(store: &dyn hae_knowledge::Store) -> Vec<String> {
    let Some(dir) = store.path().and_then(Path::parent) else {
        return Vec::new();
    };
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("core.sqlite")
                && !matches!(
                    name.as_str(),
                    "core.sqlite" | "core.sqlite-wal" | "core.sqlite-shm"
                )
        })
        .map(|e| e.path().display().to_string())
        .collect()
}

/// Where the engine keeps what forget deletes beside the data folder.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// `EngineDeps::spill_dir`: one folder per session of truncated tool outputs.
    pub spill_root: PathBuf,
    /// `EngineDeps::trust_state_dir` (`hae_config::state_dir()` in the binary): its line files
    /// (the ledger, the web request log, the log) lose the lines that name the chat. `None`:
    /// nothing there is touched.
    pub state_dir: Option<PathBuf>,
}

/// A chat named by the person, resolved in this project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chat {
    pub id: String,
    pub title: String,
    /// Its subagents' sessions (from the journal and the trace).
    pub children: Vec<String>,
}

/// What forget did, for the reply's `data`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub session: String,
    pub nodes: u64,
    pub edges: u64,
    pub withdrawn: Vec<String>,
    pub notes_unlinked: usize,
    pub notes_dropped: usize,
    pub files: Vec<String>,
    pub lines: usize,
    /// Files that still name the chat and that forget does not rewrite (not a line file).
    pub not_reached: Vec<String>,
    /// Steps that failed, said to the person.
    pub errors: Vec<String>,
}

/// `name`: the chat's key `ses:<id>`, its id, or the first 8 or more characters of the id of one
/// of this project's chats. `open`: the chat this engine has open, refused.
pub fn resolve(core: &KnowledgeCore, name: &str, open: &str) -> Result<Chat, String> {
    let (data, sessions, root, _) = core.chat_context();
    let (Some(data), Some(sessions)) = (data, sessions) else {
        return Err("/knowledge forget: this session has no session files".into());
    };
    let name = name.trim();
    let name = name.strip_prefix("ses:").unwrap_or(name);
    if journal::journal_path(data, name).is_none() {
        return Err(
            "name a chat by its key (ses:<id>), its id or the first 8 characters of it".into(),
        );
    }
    let mine: Vec<String> = (sessions.list().unwrap_or_default().into_iter())
        .filter(|s| {
            s.project
                .as_deref()
                .is_some_and(|p| crate::chat_read::same_root(p, root))
        })
        .map(|s| s.id)
        .collect();
    let id = if mine.iter().any(|m| m == name)
        || core
            .store()
            .node(&format!("ses:{name}"))
            .ok()
            .flatten()
            .is_some()
    {
        name.to_owned()
    } else {
        let hits: Vec<&String> = (mine.iter())
            .filter(|m| name.len() >= 8 && m.starts_with(name))
            .collect();
        match hits.as_slice() {
            [one] => (*one).clone(),
            [] => {
                return Err(match sessions.load(name) {
                    Ok(_) => {
                        "that chat is not one of this project's: forget it from its own project"
                            .into()
                    }
                    Err(_) => format!(
                        "no chat {} in this project (/knowledge chats lists them)",
                        hae_protocol::visible(name)
                    ),
                });
            }
            _ => {
                return Err(format!(
                    "{} names more than one chat; give more of its id",
                    hae_protocol::visible(name)
                ));
            }
        }
    };
    if id == open {
        return Err(
            "this chat is open here: start a new chat (/new) or switch to another, then forget it"
                .into(),
        );
    }
    let session = sessions.load(&id).ok();
    let title = session
        .as_ref()
        .and_then(crate::knowledge::session_title)
        .or_else(|| (core.store().node(&format!("ses:{id}")).ok().flatten()).map(|n| n.label))
        .unwrap_or_default();
    let mut children: Vec<String> = Vec::new();
    for line in journal::journal_path(data, &id)
        .map(|p| journal::read(&p))
        .unwrap_or_default()
    {
        if let journal::Line::Child { session, .. } = line {
            children.push(session);
        }
    }
    for r in crate::knowledge::read_trace(&data.join("traces").join(format!("{id}.jsonl"))) {
        if let crate::trace::TraceRecord::Subagent { session, .. } = r {
            children.push(session);
        }
    }
    children.retain(|c| journal::journal_path(data, c).is_some() && *c != id);
    children.sort();
    children.dedup();
    Ok(Chat {
        id,
        title,
        children,
    })
}

/// The ask: what will go, what will be withdrawn, what cannot be reached, and the confirm line.
pub fn ask(
    core: &KnowledgeCore,
    team: Option<&TeamCore>,
    chat: &Chat,
    drop_notes: bool,
) -> (String, serde_json::Value) {
    let (data, _, root, _) = core.chat_context();
    let notes = data
        .map(|d| crate::notes::read(&crate::notes::path(d, root)))
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.session.as_deref() == Some(chat.id.as_str()))
        .count();
    let shared = team.map(|t| shared_of(t, &chat.id)).unwrap_or_default();
    let mut lines = vec![format!(
        "Forget the chat \"{}\" ({})? This deletes its session file, its pictures, the copies of files kept for going back, its trace, its journal, every row of it in the knowledge map and the search index, its saved tool outputs{}, and every line naming it in the ledger and the logs.",
        hae_protocol::visible(&chat.title),
        hae_protocol::visible(&chat.id),
        if chat.children.is_empty() {
            String::new()
        } else {
            format!(" and its {} subagent chats", chat.children.len())
        },
    )];
    lines.push(match (notes, drop_notes) {
        (0, _) => "It has no notes.".to_owned(),
        (n, false) => format!("Its {n} notes stay (your words) and lose their link to the chat; add --notes to drop them too."),
        (n, true) => format!("Its {n} notes are dropped too (--notes)."),
    });
    if !shared.is_empty() {
        lines.push(format!(
            "{} shared items will be withdrawn; they stay in the team repository's history.",
            shared.len()
        ));
    }
    let aside = set_aside_copies(core, team);
    if !aside.is_empty() {
        lines.push(format!(
            "A damaged copy of the knowledge map (or the team's) was set aside and still holds this chat and older ones; forget does not rewrite it. Delete it yourself when you no longer need it: {}",
            aside.iter().map(|f| hae_protocol::visible(f)).collect::<Vec<_>>().join(", ")
        ));
    }
    lines.push(CANNOT_REACH.to_owned());
    lines.push(format!(
        "To forget it: /knowledge forget {}{} --yes",
        chat.id,
        if drop_notes { " --notes" } else { "" }
    ));
    let data = serde_json::json!({ "forget": { "chat": chat, "notes": notes, "shared": shared } });
    (lines.join("\n"), data)
}

/// §9.4 in its order. Errors of one step are reported and the next steps still run: a partial
/// forget says what is left, it never stops halfway silently.
pub fn forget(
    core: &KnowledgeCore,
    team: Option<&TeamCore>,
    places: &Places,
    chat: &Chat,
    drop_notes: bool,
    now: u64,
) -> Report {
    let (data, sessions, root, secrets) = core.chat_context();
    let mut r = Report {
        session: chat.id.clone(),
        ..Report::default()
    };
    let ids: Vec<&str> = std::iter::once(chat.id.as_str())
        .chain(chat.children.iter().map(String::as_str))
        .collect();
    // 1. Shared copies.
    if let Some(team) = team {
        for packet in shared_of(team, &chat.id) {
            match team.withdraw(&packet) {
                Ok(_) => r.withdrawn.push(packet.clone()),
                // Nothing is kept for a later sync (T93-004): the person has to ask again.
                Err(e) => r.errors.push(format!(
                    "{packet} is still shared with the team, `/team withdraw {packet}` takes it \
                     back: {e}"
                )),
            }
            if let Err(e) = team.store().forget_session(&packet, now) {
                r.errors
                    .push(format!("the team store's rows of {packet}: {e}"));
            }
        }
        // What the chat did to this machine's board (T96-002): its links name the reference.
        let reference = hae_team::packet::session_ref(&team.paths().hash, &chat.id);
        if let Err(e) = team.store().forget_session(&reference, now) {
            r.errors
                .push(format!("the team store's rows of this chat: {e}"));
        }
        team.forget_local(&chat.id);
        r.files.extend(outbox_packets(team, &chat.id));
    }
    // 2. The store (and the tombstone).
    for id in &ids {
        match core.forget_chat(id, now) {
            Ok(f) => {
                r.nodes += f.nodes;
                r.edges += f.edges;
            }
            Err(e) => r.errors.push(format!("the knowledge map: {e}")),
        }
    }
    // T61-003: the copies of the store the product set aside are named, never silently left.
    r.not_reached.extend(set_aside_copies(core, team));
    let Some(data) = data else {
        return r;
    };
    // 3. Notes.
    let notes = crate::notes::path(data, root);
    match crate::notes::forget_session(&notes, &chat.id, drop_notes) {
        Ok((unlinked, dropped)) => {
            r.notes_unlinked = unlinked.len();
            r.notes_dropped = dropped.len();
            // The store deleted the notes' rows with the chat; the kept ones come back unlinked.
            if !unlinked.is_empty() {
                let batch = crate::notes::mirror(&unlinked, secrets, &|card| card.to_owned());
                if let Err(e) = core.store().apply(batch, now) {
                    r.errors.push(format!("the notes' rows: {e}"));
                }
            }
        }
        Err(e) => r.errors.push(e),
    }
    // 4. Files.
    for id in &ids {
        if let Some(sessions) = sessions {
            let folders = ["blobs", "checkpoints"].map(|f| (f, data.join(f).join(id)));
            let had = folders.clone().map(|(_, folder)| folder.is_dir());
            match sessions.delete(id) {
                Ok(true) => r.files.push(format!("sessions/{id}.json")),
                Ok(false) => {}
                Err(e) => r.errors.push(e.to_string()),
            }
            for ((name, folder), had) in folders.iter().zip(had) {
                if had && !folder.exists() {
                    r.files.push(format!("{name}/{id}/"));
                }
            }
        }
        for (path, name) in [
            (
                data.join("traces").join(format!("{id}.jsonl")),
                format!("traces/{id}.jsonl"),
            ),
            (
                journal::chats_dir(data).join(format!("{id}.jsonl")),
                format!("chats/{id}.jsonl"),
            ),
        ] {
            match std::fs::remove_file(&path) {
                Ok(()) => r.files.push(name),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => r.errors.push(format!("{name}: {e}")),
            }
        }
        let spill = places.spill_root.join(id);
        if spill.is_dir() {
            match std::fs::remove_dir_all(&spill) {
                Ok(()) => r.files.push(format!("{}/", spill.display())),
                Err(e) => r.errors.push(format!("{}: {e}", spill.display())),
            }
        }
    }
    if let Some(state) = &places.state_dir {
        for id in &ids {
            sweep(state, id, &mut r);
        }
    }
    r
}

/// The reply's text for a finished forget.
pub fn said(chat: &Chat, r: &Report) -> String {
    let mut lines = vec![format!(
        "forgot the chat \"{}\": {} rows of the map, {} files{}",
        hae_protocol::visible(&chat.title),
        r.nodes + r.edges,
        r.files.len(),
        if r.lines > 0 {
            format!(", {} log lines", r.lines)
        } else {
            String::new()
        }
    )];
    if r.notes_unlinked > 0 {
        lines.push(format!(
            "{} notes kept, from a chat you forgot",
            r.notes_unlinked
        ));
    }
    if r.notes_dropped > 0 {
        lines.push(format!("{} notes dropped", r.notes_dropped));
    }
    if !r.withdrawn.is_empty() {
        lines.push(format!(
            "{} shared items withdrawn; they stay in the team repository's history",
            r.withdrawn.len()
        ));
    }
    for f in &r.not_reached {
        lines.push(format!(
            "still names the chat (not rewritten): {}",
            hae_protocol::visible(f)
        ));
    }
    for e in &r.errors {
        lines.push(format!("not done: {}", hae_protocol::visible(e)));
    }
    lines.push(CANNOT_REACH.to_owned());
    lines.join("\n")
}

/// The ids of the chat's published work record and of the pieces of it this person shared that
/// name it (`session.ref`, the salted reference), from the team store and the team clone.
fn shared_of(team: &TeamCore, session: &str) -> Vec<String> {
    let Some(me) = team.me() else {
        return Vec::new();
    };
    let paths = team.paths();
    let reference = hae_team::packet::session_ref(&paths.hash, session);
    let mut out = Vec::new();
    if let Ok(Some(row)) = team.store().node(&format!("ses:{reference}"))
        && row.author.as_deref() == Some(me.account.as_str())
        && let Some(packet) = row.packet
    {
        out.push(packet);
    }
    for id in pieces_of(team, session) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The ids of the pieces of the chat this person shared that are still shared: a file of theirs
/// under `people/<login>/chat/` in the team clone naming the chat's salted reference
/// (`session.ref`), whose row in the team store is live or not read by a sync yet (a verified
/// withdrawal expires the row). A piece shared before the chat's record was published names no
/// chat and is not found (CH8's notes). `/knowledge chats` and a chat's `open` say it (CH6).
pub(crate) fn pieces_of(team: &TeamCore, session: &str) -> Vec<String> {
    let Some(me) = team.me() else {
        return Vec::new();
    };
    let paths = team.paths();
    let reference = hae_team::packet::session_ref(&paths.hash, session);
    let login = me.account.rsplit('/').next().unwrap_or_default();
    let chat = paths
        .clone_dir()
        .join("people")
        .join(login)
        .join(hae_team::chat::CHAT_DIR);
    let store = team.store();
    let mut out = Vec::new();
    for file in files_under(&chat) {
        if file.extension().is_some_and(|e| e == "json")
            && let Ok(bytes) = std::fs::read(&file)
            && let Ok(piece) = serde_json::from_slice::<hae_team::chat::ChatPiece>(&bytes)
            && piece.author == me.account
            && piece.session.ref_.as_deref() == Some(reference.as_str())
            && !out.contains(&piece.id)
        {
            let row = store.node(&hae_team::build::piece_key(&piece.id));
            if row.is_ok_and(|r| r.is_none_or(|n| n.live())) {
                out.push(piece.id);
            }
        }
    }
    out
}

/// Queued packets of the chat in the team outbox, deleted; their names.
fn outbox_packets(team: &TeamCore, session: &str) -> Vec<String> {
    let paths = team.paths();
    let reference = hae_team::packet::session_ref(&paths.hash, session);
    let mut gone = Vec::new();
    for file in files_under(&paths.outbox()) {
        if let Ok(bytes) = std::fs::read(&file)
            && let Ok(p) = serde_json::from_slice::<hae_team::Packet>(&bytes)
            && p.session.reference == reference
            && std::fs::remove_file(&file).is_ok()
        {
            gone.push(format!(
                "outbox/{}",
                file.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
    }
    gone
}

/// Regular files under `dir`, recursively, never through a link.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => out.push(e.path()),
                _ => {}
            }
        }
    }
    out
}

/// Line files a forget rewrites: the ledger, the web request log, the log, and their rotated
/// copies (`ledger.1.jsonl`, `log.jsonl.1`).
fn is_line_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    [".jsonl", ".log", ".jsonl.1", ".log.1"]
        .iter()
        .any(|s| name.ends_with(s))
}

/// Every file of the state folder: a line file loses the lines that name `id`; any other file
/// that names it is listed as not reached (the trust store and others hold no chat).
fn sweep(state: &Path, id: &str, r: &mut Report) {
    // shortcut: files over 64 MiB are not read (no line file of the state folder grows past
    // its rotation at 4 MiB); listed as not reached if one ever does.
    const MAX: u64 = 64 << 20;
    for file in files_under(state) {
        let Ok(meta) = std::fs::metadata(&file) else {
            continue;
        };
        let shown = file
            .strip_prefix(state)
            .unwrap_or(&file)
            .display()
            .to_string();
        if meta.len() > MAX {
            r.not_reached.push(shown);
            continue;
        }
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        if !bytes.windows(id.len()).any(|w| w == id.as_bytes()) {
            continue;
        }
        if !is_line_file(&file) {
            r.not_reached.push(shown);
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut kept = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            if line.contains(id) {
                r.lines += 1;
            } else {
                kept.push_str(line);
            }
        }
        if let Err(e) = replace_file(&file, kept.as_bytes()) {
            r.errors.push(format!("{shown}: {e}"));
        }
    }
}

/// `bytes` written to a temporary file beside `path` (`0600`) and renamed over it; a link is
/// never written through.
pub(crate) fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
        return Err(std::io::Error::other("not a plain file"));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.forget-{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    std::io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_drops_the_lines_and_lists_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path();
        std::fs::create_dir_all(state.join("learn")).unwrap();
        std::fs::create_dir_all(state.join("trust")).unwrap();
        let ledger = state.join("learn/ledger.jsonl");
        std::fs::write(
            &ledger,
            "{\"session\":\"ses_a\"}\n{\"session\":\"ses_b\"}\n{\"parent\":\"ses_a\"}\n",
        )
        .unwrap();
        std::fs::write(state.join("trust/x.json"), "{\"s\": \"ses_a\"}").unwrap();
        let mut r = Report::default();
        sweep(state, "ses_a", &mut r);
        assert_eq!(
            std::fs::read_to_string(&ledger).unwrap(),
            "{\"session\":\"ses_b\"}\n"
        );
        assert_eq!(r.lines, 2);
        assert_eq!(r.not_reached, ["trust/x.json"]);
    }
}
