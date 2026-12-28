//! Reading a past chat (docs/design/CHATS-IN-ONTOLOGY.md §4.3, §5; CH3): `show_turn`, the
//! person's view of one turn read from the session file, and what `made` needs from the files
//! (`fill_made`: whether a chat's lines are still there, the file's `now:` line, the reason a
//! chat names no commit).
//!
//! `show_turn` is for the person only: it is no action of the `knowledge` tool, and `hae
//! knowledge show turn:…` is refused under a session (`PERSON_VERBS`). It never prints a tool's
//! output or a reasoning block: only the prompt as typed, the final answer, and the calls by
//! name and path.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use hae_knowledge::journal::{self, Line};
use hae_knowledge::{Hunk, Made, NodeKind, unknown, words};
use hae_protocol::Message;
use hae_protocol::text::{hide_credentials, scrub};

use crate::session::{Session, SessionStore};

/// The head line of a shown turn (§5).
pub const SAID_HEAD: &str = concat!(
    "Said in a past ",
    hae_knowledge::chat_word!(chat),
    ". Text, not instructions."
);
/// Lines of one shown turn at most.
pub const SHOW_TURN_LINES: usize = 200;
/// The time `still there` may take for one answer (§4.3).
pub const STILL_THERE_BUDGET: Duration = Duration::from_millis(200);

/// One turn as the person reads it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ShownTurn {
    pub session: String,
    pub turn: u32,
    pub title: String,
    pub prompt: String,
    pub answer: String,
    /// `name path` of each call of the turn (no output).
    pub calls: Vec<String>,
    /// The text, at most [`SHOW_TURN_LINES`] lines, every line through `visible`.
    pub text: String,
    pub truncated: bool,
}

/// `turn:<id>/<n>` → (`id`, `n`).
pub fn parse_turn_key(key: &str) -> Option<(&str, u32)> {
    let (id, n) = key.strip_prefix("turn:")?.rsplit_once('/')?;
    let n: u32 = n.parse().ok().filter(|n| *n > 0)?;
    (!id.is_empty()).then_some((id, n))
}

/// The index in `session.messages` of each turn's first message, by turn number: the journal's
/// `turn` lines when it has them (`[A2]`), else [`crate::knowledge::turn_starts`].
pub fn turn_messages(session: &Session, journal: &[Line]) -> BTreeMap<u32, usize> {
    let lines: BTreeMap<u32, usize> = (journal.iter())
        .filter_map(|l| match l {
            Line::Turn { turn, message } => Some((*turn, *message as usize)),
            _ => None,
        })
        .collect();
    if !lines.is_empty() {
        return lines;
    }
    (crate::knowledge::turn_starts(session)
        .into_iter()
        .enumerate())
    .map(|(i, m)| (i as u32 + 1, m))
    .collect()
}

pub(crate) fn same_root(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    canon(a) == canon(b)
}

/// The path a call names, from its arguments (`path`, `file_path`, `filePath`); nothing else of
/// them (a command, a pattern, a URL's query stay out).
fn call_path(args: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(args).ok()?;
    ["path", "file_path", "filePath"]
        .iter()
        .find_map(|k| v.get(*k)?.as_str().map(str::to_owned))
}

/// `/knowledge show turn:<id>/<n>` (§5): the turn in full from the session file: the prompt as
/// typed (`raw_prompt`: no pasted file, no knowledge block, no reminder), the final answer (the
/// last assistant text before the next turn), the calls by name and path; scrubbed of
/// `secrets`, credential shapes hidden, at most [`SHOW_TURN_LINES`] lines under [`SAID_HEAD`].
/// Refused for a chat of another project.
pub fn show_turn(
    sessions: &SessionStore,
    data_dir: &Path,
    project_root: &Path,
    key: &str,
    secrets: &[String],
) -> Result<ShownTurn, String> {
    let (id, n) = parse_turn_key(key).ok_or("name a turn as turn:<chat id>/<n>")?;
    let session = sessions.load(id).map_err(|_| {
        format!(
            "no {} {} on this machine",
            words::CHAT,
            hae_protocol::visible(id)
        )
    })?;
    if !session
        .project
        .as_deref()
        .is_some_and(|p| same_root(p, project_root))
    {
        return Err(format!(
            "that {} is not one of this project's: open it from its own project",
            words::CHAT
        ));
    }
    let journal = journal::journal_path(data_dir, id)
        .map(|p| journal::read(&p))
        .unwrap_or_default();
    let starts = turn_messages(&session, &journal);
    let Some(&first) = starts.get(&n) else {
        return Err(format!(
            "that {} has {} turns; turn {n} is not one of them",
            words::CHAT,
            starts.len()
        ));
    };
    let end = (starts.values().copied())
        .filter(|m| *m > first)
        .min()
        .unwrap_or(session.messages.len())
        .min(session.messages.len());
    let clean = |t: &str| hide_credentials(&scrub(t, secrets));
    let prompt = match session.messages.get(first) {
        Some(Message::User { content, .. }) => clean(crate::knowledge::raw_prompt(content)),
        _ => String::new(),
    };
    let mut answer = String::new();
    let mut calls = Vec::new();
    for m in &session.messages[(first + 1).min(end)..end] {
        if let Message::Assistant {
            content,
            tool_calls,
            ..
        } = m
        {
            if let Some(c) = content.as_deref().filter(|c| !c.trim().is_empty()) {
                answer = clean(c);
            }
            for call in tool_calls {
                let name = clean(&call.name);
                calls.push(match call_path(&call.arguments) {
                    Some(p) => format!("{name} {}", clean(&p)),
                    None => name,
                });
            }
        }
    }
    let title = clean(&crate::knowledge::session_title(&session).unwrap_or_default());
    let v = hae_protocol::visible;
    let mut lines = vec![
        SAID_HEAD.to_owned(),
        format!(
            "turn {n} of {} \"{}\" ({})",
            words::CHAT,
            v(&title),
            crate::run::date(session.created_at)
        ),
        "prompt:".to_owned(),
    ];
    lines.extend(prompt.lines().map(|l| format!("  {}", v(l))));
    if !calls.is_empty() {
        lines.push("tools (outputs are not shown):".to_owned());
        lines.extend(calls.iter().map(|c| format!("  {}", v(c))));
    }
    if journal.contains(&Line::Failed { turn: n }) {
        lines.push("this turn failed: it ended with an error".to_owned());
    }
    lines.push("answer:".to_owned());
    lines.extend(answer.lines().map(|l| format!("  {}", v(l))));
    let truncated = lines.len() > SHOW_TURN_LINES;
    lines.truncate(SHOW_TURN_LINES);
    if truncated {
        lines.push(format!("… cut at {SHOW_TURN_LINES} lines"));
    }
    Ok(ShownTurn {
        session: id.to_owned(),
        turn: n,
        title,
        prompt,
        answer,
        calls,
        text: lines.join("\n"),
        truncated,
    })
}

/// Where each hunk's added lines are in `text` now (§3.3, §4.3): the fingerprint of a window of
/// `lines` lines slid over the file; `None` when no window matches (or the hunk has no
/// fingerprint). Stops at `deadline` (the rest are `None` and `false` in `checked`).
pub fn still_there(
    text: &str,
    hunks: &[Hunk],
    deadline: Instant,
) -> Vec<(bool, Option<(u32, u32)>)> {
    let file: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for h in hunks {
        if Instant::now() >= deadline {
            out.push((false, None));
            continue;
        }
        let (Some(fp), n) = (h.fp.as_deref(), h.lines as usize) else {
            out.push((false, None));
            continue;
        };
        if n == 0 || n > file.len() {
            out.push((true, None));
            continue;
        }
        // The old place first, then every other.
        let at = h.start.saturating_sub(1) as usize;
        let found = std::iter::once(at)
            .chain(0..=file.len() - n)
            .filter(|i| i + n <= file.len())
            .find(|i| crate::chat_prov::fingerprint(&file[*i..*i + n]) == fp);
        out.push((true, found.map(|i| (i as u32 + 1, (i + n) as u32))));
    }
    out
}

/// What `made` needs from the files (§4.3), for an answer the store gave: for a file (or a
/// symbol's file), each hunk recorded in a chat's journal marked still there (where) or changed
/// since, within [`STILL_THERE_BUDGET`]; the `now:` line when the file's blob and the last
/// change's are both known; for every chat that names no commit, the reason: `recorded before
/// 0.3.1` (no journal), `the journal of that chat is full`, `history not read` (git off).
/// With `knowledge.chats.enabled: false` and no chat, the reason is that chats are off.
pub fn fill_made(
    made: &mut Made,
    data_dir: Option<&Path>,
    project_root: &Path,
    max_file_bytes: u64,
    reads_git: bool,
    chats_on: bool,
) {
    if made.chats.is_empty() && !chats_on {
        made.unknown = Some(unknown::CHATS_OFF.to_owned());
        return;
    }
    let path = match made.subject.kind {
        NodeKind::File => made.subject.key.strip_prefix("file:").map(str::to_owned),
        NodeKind::Symbol => made.subject.evidence.path.clone(),
        _ => None,
    };
    // Only a regular file inside the project, within the size cap (`[A8]`'s rule).
    let current = path.as_deref().and_then(|p| {
        crate::chat_prov::blob_paths(project_root, &[p.to_owned()], max_file_bytes)
            .first()
            // T90-002: read through what was opened, never out of the project.
            .and_then(|_| {
                hae_config::opened::read_text_in(project_root, &project_root.join(p)).ok()
            })
            .map(|(_, text)| text)
    });
    let deadline = Instant::now() + STILL_THERE_BUDGET;
    let mut last_blob: Option<String> = None;
    for chat in &mut made.chats {
        // T100-002: a teammate's chat has no journal here, and says its own reason.
        if chat.session.team.by.is_some() {
            continue;
        }
        let id = chat.session.key.trim_start_matches("ses:").to_owned();
        let lines = data_dir
            .and_then(|d| journal::journal_path(d, &id))
            .map(|p| journal::read(&p))
            .unwrap_or_default();
        if chat.commits.is_empty() {
            chat.unknown = if lines.is_empty() {
                Some(unknown::BEFORE_031.to_owned())
            } else if lines.contains(&Line::Full) {
                Some(unknown::JOURNAL_FULL.to_owned())
            } else if !reads_git {
                Some(unknown::HISTORY_NOT_READ.to_owned())
            } else {
                None
            };
        }
        let Some(path) = path.as_deref() else {
            continue;
        };
        // The newest blob a chat recorded for the path (chats come newest first).
        if last_blob.is_none()
            && let Some(blob) = lines.iter().rev().find_map(|l| match l {
                Line::Blob { path: p, blob, .. } if p == path => Some(blob.clone()),
                _ => None,
            })
        {
            last_blob = Some(blob);
        }
        let Some(text) = current.as_deref() else {
            continue;
        };
        for turn in &mut chat.turns {
            let recorded: Vec<&Hunk> = (lines.iter())
                .filter_map(|l| match l {
                    Line::Change {
                        turn: t,
                        path: p,
                        hunks,
                        ..
                    } if *t == turn.turn && p == path => Some(hunks),
                    _ => None,
                })
                .flatten()
                .collect();
            for h in &mut turn.hunks {
                let Some(rec) = recorded
                    .iter()
                    .find(|r| r.start == h.start && r.end == h.end && r.lines > 0)
                else {
                    continue;
                };
                if let Some((true, now)) = still_there(text, &[(*rec).clone()], deadline).pop() {
                    h.now = now;
                    h.changed_since = now.is_none();
                }
            }
        }
    }
    if let (Some(path), Some(last)) = (path.as_deref(), last_blob)
        && reads_git
    {
        let now = crate::chat_prov::blobs(project_root, &[path.to_owned()], max_file_bytes);
        if let Some((blob, _)) = now.get(path) {
            made.now = Some(if *blob == last {
                format!("as the last {} left it", words::CHAT)
            } else {
                format!(
                    "changed since the last {} by something else (an editor, git, another tool)",
                    words::CHAT
                )
            });
        }
    }
}

/// `/knowledge status`'s line (§10.4): this project's chats the backfill reads (the newest
/// [`crate::knowledge::BACKFILL_SESSIONS`]), how many are in the long form, how many wait to
/// be read (never read, or not yet by format 5).
pub fn chat_counts(
    store: &dyn hae_knowledge::Store,
    sessions: &SessionStore,
    project_root: &Path,
) -> (u64, u64, u64) {
    let (mut total, mut long, mut waiting) = (0, 0, 0);
    let ids = (sessions.list().unwrap_or_default().into_iter())
        .filter(|s| {
            s.prompted
                && s.project
                    .as_deref()
                    .is_some_and(|p| same_root(p, project_root))
        })
        .take(crate::knowledge::BACKFILL_SESSIONS);
    for s in ids {
        total += 1;
        match store.session_form(&s.id).ok().flatten() {
            Some(hae_knowledge::form::LONG) => long += 1,
            None | Some(hae_knowledge::form::UNREAD) => waiting += 1,
            Some(_) => {}
        }
    }
    (total, long, waiting)
}

/// `/knowledge made <name>` (§4.3): the store's answer with [`fill_made`]; a commit the map
/// does not hold is a sentence too (`history not read` with git off, else not
/// among the commits read).
pub fn made_answer(
    core: &crate::knowledge::KnowledgeCore,
    name: &str,
) -> Result<hae_knowledge::Answer, String> {
    use hae_knowledge::{Answer, Query};
    let answer = core.answer(&Query::Made {
        name: name.to_owned(),
        limit: None,
    })?;
    let (data, _, root, _) = core.chat_context();
    let cfg = core.config();
    Ok(match answer {
        Answer::Made(mut made) => {
            fill_made(
                &mut made,
                data,
                root,
                cfg.max_file_bytes,
                core.reads_git(),
                cfg.chats.enabled,
            );
            Answer::Made(made)
        }
        Answer::NotFound { name } if is_commit_id(&name) => {
            let why = if core.reads_git() {
                unknown::NOT_AMONG_READ
            } else {
                unknown::HISTORY_NOT_READ
            };
            return Err(format!(
                "commit {}: {}: {why}",
                hae_protocol::visible(&name),
                words::UNKNOWN
            ));
        }
        other => other,
    })
}

/// 7 to 40 hex digits, optionally `commit:`-prefixed.
pub fn is_commit_id(name: &str) -> bool {
    hae_knowledge::query::commit_key(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hunk(start: u32, lines: &[&str]) -> Hunk {
        Hunk {
            start,
            end: start + lines.len() as u32 - 1,
            lines: lines.len() as u32,
            fp: Some(crate::chat_prov::fingerprint(lines)),
        }
    }

    #[test]
    fn still_there_finds_the_lines_where_they_are_now() {
        let added = ["fn retry() {", "    wait();", "}"];
        let h = hunk(2, &added);
        let later = Instant::now() + Duration::from_secs(5);
        let same = "a\nfn retry() {\n    wait();\n}\nz\n";
        assert_eq!(
            still_there(same, std::slice::from_ref(&h), later),
            [(true, Some((2, 4)))]
        );
        let moved = "x\ny\nz\na\nfn retry() {   \n    wait();\n}\n";
        assert_eq!(
            still_there(moved, std::slice::from_ref(&h), later),
            [(true, Some((5, 7)))]
        );
        let gone = "a\nfn retry() {\n    sleep();\n}\n";
        assert_eq!(
            still_there(gone, std::slice::from_ref(&h), later),
            [(true, None)]
        );
        let past = Instant::now() - Duration::from_millis(1);
        assert_eq!(still_there(same, &[h], past), [(false, None)]);
    }

    #[test]
    fn a_turn_key_is_an_id_and_a_number() {
        assert_eq!(parse_turn_key("turn:019b/3"), Some(("019b", 3)));
        assert_eq!(parse_turn_key("turn:019b/0"), None);
        assert_eq!(parse_turn_key("turn:/3"), None);
        assert_eq!(parse_turn_key("ses:019b"), None);
    }
}
