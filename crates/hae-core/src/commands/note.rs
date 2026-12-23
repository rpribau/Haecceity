//! `/note`: ideas and decisions of a chat, kept by the person (docs/design/CHATS-IN-ONTOLOGY.md
//! §7.1, §7.2; CH4). `/note` lists this project's notes; `/note <text>` saves one against the
//! chat's last turn, `/note turn <n> <text>` against turn `n`; `/note keep <key>` shows what the
//! model tier named and the turn it cites, and `/note keep <key> <hash>` keeps it (`[A27]`: shown
//! before it is saved); `/note drop <id>`; `/note show <id>`. Every writing form needs a person
//! at the engine (`commands::ACTS_FOR_PERSON`); the reading forms do not. It never starts a turn.

use std::path::PathBuf;

use hae_knowledge::{NodeKind, Origin, Relation, Store};
use hae_protocol::commands::{Busy, CommandDef, Group, Surfaces};
use hae_protocol::visible;
use sha2::{Digest, Sha256};

use super::{Builtin, CommandCtx, Reply};
use crate::notes::{self, NewNote, Note};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "note",
        summary: "keep an idea or decision of this chat as a note (yours, never in a prompt)",
        args: "[<text> | turn <n> <text> | keep <key> [<hash>] | drop <id> | show <id>]",
        group: Group::Context,
        takes_args: true,
        busy: Busy::Now,
        // `[A12]`: not offered to `hae run`; the engine's person gate refuses it there anyway.
        surfaces: Surfaces {
            tui: true,
            headless: false,
            ui: true,
        },
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /note [<text> | turn <n> <text> | turn turn:<chat>/<n> <text> | keep <key> [<hash>] | drop <id> | show <id>]";

/// The kinds the model tier names that a person may keep (§7.2).
const KEEPABLE: [NodeKind; 3] = [NodeKind::Decision, NodeKind::Problem, NodeKind::Fact];

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let args = args.trim();
    let (verb, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let rest = rest.trim();
    let file = file(ctx)?;
    match verb {
        "" => list(ctx, &file),
        "show" if !rest.is_empty() => show(&file, rest),
        "drop" if !rest.is_empty() => {
            let note = notes::drop(&file, rest)?;
            if let Some(kc) = &ctx.knowledge {
                let _ = kc
                    .store()
                    .apply(notes::unmirror(&note.id), super::team::now());
            }
            Ok(Reply::plain(format!("dropped note {}", note.id)))
        }
        "keep" if !rest.is_empty() => keep(ctx, &file, rest),
        "turn" => {
            let (n, text) = rest.split_once(char::is_whitespace).ok_or(USAGE)?;
            // CH6: a turn of a past chat, as the map names it (`turn:<chat>/<n>`): only a turn
            // this project's map holds, so another project's chat is never pointed at.
            if let Some((chat, n)) = crate::chat_read::parse_turn_key(n) {
                let kc = ctx.knowledge.as_deref().ok_or(super::KNOWLEDGE_OFF)?;
                let known = kc.store().node(&format!("turn:{chat}/{n}"));
                if !known.is_ok_and(|t| t.is_some_and(|t| t.live())) {
                    return Err(format!(
                        "this project's map has no turn {n} of chat {}",
                        visible(chat)
                    ));
                }
                return save_in(ctx, &file, text, Some(chat.to_owned()), Some(n));
            }
            let n: u32 = n.parse().map_err(|_| USAGE.to_owned())?;
            let last = last_turn(ctx);
            if n == 0 || last.is_none_or(|last| n > last) {
                return Err(format!(
                    "this chat has no turn {n} (its last is {})",
                    last.unwrap_or(0)
                ));
            }
            save(ctx, &file, text, Some(n))
        }
        "show" | "drop" | "keep" => Err(USAGE.into()),
        _ => save(ctx, &file, args, last_turn(ctx)),
    }
}

/// This project's notes file, under the data folder the sessions are saved in.
fn file(ctx: &CommandCtx) -> Result<PathBuf, String> {
    let data = (ctx.store.as_ref())
        .and_then(|s| s.dir.parent().map(std::path::Path::to_path_buf))
        .ok_or("no data folder to keep notes in")?;
    Ok(notes::path(&data, &ctx.loaded.project_root))
}

/// The chat's last turn: the journal's when it has `turn` lines (`[A2]`), else the session file's
/// turn starts. `None` before the first turn.
fn last_turn(ctx: &CommandCtx) -> Option<u32> {
    let id = &ctx.live.session_id;
    let data = ctx.store.as_ref()?.dir.parent()?.to_path_buf();
    let journal = hae_knowledge::journal::journal_path(&data, id)
        .map(|p| hae_knowledge::journal::read(&p))
        .unwrap_or_default();
    let from_journal = journal
        .iter()
        .filter_map(|l| match l {
            hae_knowledge::journal::Line::Turn { turn, .. } => Some(*turn),
            _ => None,
        })
        .max();
    let turns = from_journal.or_else(|| {
        let session = super::saved_session(ctx).ok()?;
        Some(crate::knowledge::turn_starts(&session).len() as u32)
    })?;
    (turns > 0).then_some(turns)
}

fn save(
    ctx: &CommandCtx,
    file: &std::path::Path,
    text: &str,
    turn: Option<u32>,
) -> Result<Reply, String> {
    let session = turn.map(|_| ctx.live.session_id.clone());
    save_in(ctx, file, text, session, turn)
}

/// A person's note against `turn` of the chat `session` (this one, or a past one from the map).
fn save_in(
    ctx: &CommandCtx,
    file: &std::path::Path,
    text: &str,
    session: Option<String>,
    turn: Option<u32>,
) -> Result<Reply, String> {
    let here = session.as_deref() == Some(ctx.live.session_id.as_str());
    let note = notes::save(
        file,
        NewNote {
            text: text.to_owned(),
            session,
            turn,
            suggested_by: None,
        },
        &super::secrets_of(&ctx.loaded),
        super::team::now(),
    )?;
    mirror(ctx, &note);
    let place = match note.turn {
        Some(t) if here => format!("turn {t} of this chat"),
        Some(t) => format!("turn {t} of a past chat"),
        None => "no turn yet, so it points at no chat".into(),
    };
    let off = if ctx.knowledge.is_none() {
        " (the knowledge core is off: it is in the notes file only)"
    } else {
        ""
    };
    Ok(
        Reply::plain(format!("saved note {} from {place}{off}", note.id))
            .with_data(serde_json::to_value(&note).unwrap_or_default()),
    )
}

/// The note's row in the project store; a card it links is labelled from the team store.
pub(super) fn mirror(ctx: &CommandCtx, note: &Note) {
    let Some(kc) = &ctx.knowledge else {
        return;
    };
    let team = ctx.team.as_ref().map(|t| t.store());
    let label = |card: &str| {
        team.as_ref()
            .and_then(|t| t.node(card).ok().flatten())
            .map_or_else(|| card.to_owned(), |n| n.label)
    };
    let batch = notes::mirror(
        std::slice::from_ref(note),
        &super::secrets_of(&ctx.loaded),
        &label,
    );
    if let Err(e) = kc.store().apply(batch, super::team::now()) {
        tracing::warn!(error = %e, "note not mirrored into the knowledge store");
    }
}

fn list(ctx: &CommandCtx, file: &std::path::Path) -> Result<Reply, String> {
    let all = notes::read(file);
    let mut lines: Vec<String> = all.iter().rev().map(line).collect();
    if lines.is_empty() {
        lines.push("no notes in this project · /note <text> keeps one from this chat".into());
    }
    // §7.2: what the model named in this chat and nobody kept, said quietly; nothing is staged.
    let waiting = suggestions(ctx, &all);
    if !waiting.is_empty() {
        lines.push(format!(
            "{} {} to keep from this chat: /note keep {}",
            waiting.len(),
            if waiting.len() == 1 {
                "suggestion"
            } else {
                "suggestions"
            },
            waiting.join(" | ")
        ));
    }
    Ok(Reply::plain(lines.join("\n")).with_data(serde_json::json!({
        "notes": all,
        "suggestions": waiting,
    })))
}

fn line(n: &Note) -> String {
    let from = match (&n.session, n.turn) {
        (Some(s), Some(t)) => format!("chat {} turn {t}", visible(&s[..s.len().min(12)])),
        _ => "no chat".into(),
    };
    let by = if n.suggested_by.is_some() {
        " · suggested by the model, kept by you"
    } else {
        ""
    };
    let card = n
        .card
        .as_deref()
        .map(|c| format!(" · card {}", visible(c)))
        .unwrap_or_default();
    let text: String = n.text.chars().take(80).collect();
    format!(
        "{}  {}  ({from}{by}{card})",
        n.id,
        visible(&text.replace('\n', " "))
    )
}

fn show(file: &std::path::Path, id: &str) -> Result<Reply, String> {
    let all = notes::read(file);
    let n = notes::find(&all, id)?;
    let mut out = vec![format!("note {}", n.id), String::new(), visible(&n.text)];
    out.push(String::new());
    out.push(line(n));
    Ok(Reply::plain(out.join("\n")).with_data(serde_json::to_value(n).unwrap_or_default()))
}

/// The model-named nodes of this chat (decisions, problems, facts) that no note keeps: their keys.
fn suggestions(ctx: &CommandCtx, all: &[Note]) -> Vec<String> {
    let Some(kc) = &ctx.knowledge else {
        return Vec::new();
    };
    let store = kc.store();
    let Ok(Some(session)) = store.node(&format!("ses:{}", ctx.live.session_id)) else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    let turns = hae_team::kanban::neighbours(&**store, &session, Relation::Contains, true)
        .unwrap_or_default();
    for (_, turn) in turns.iter().filter(|(_, n)| n.kind == NodeKind::Turn) {
        for (_, named) in hae_team::kanban::neighbours(&**store, turn, Relation::Supports, false)
            .unwrap_or_default()
        {
            let kept = all
                .iter()
                .any(|n| n.suggested_by.is_some() && n.text == keep_text(&named));
            if keepable(&named) && !kept && !keys.contains(&named.key) {
                keys.push(named.key);
            }
        }
    }
    keys
}

fn keepable(n: &hae_knowledge::Node) -> bool {
    n.origin == Origin::Model && n.expired_at.is_none() && KEEPABLE.contains(&n.kind)
}

fn keep_text(n: &hae_knowledge::Node) -> String {
    if n.text.trim().is_empty() {
        n.label.clone()
    } else {
        n.text.clone()
    }
}

/// The turn a model-named node cites: its evidence, else its first `supports` edge to a turn.
fn cited_turn(store: &dyn Store, n: &hae_knowledge::Node) -> Option<(String, u32)> {
    if let (Some(s), Some(t)) = (&n.evidence.session, n.evidence.turn) {
        return Some((s.clone(), t));
    }
    hae_team::kanban::neighbours(store, n, Relation::Supports, true)
        .ok()?
        .into_iter()
        .find_map(|(_, t)| {
            let (s, n) = t.key.strip_prefix("turn:")?.rsplit_once('/')?;
            Some((s.to_owned(), n.parse().ok()?))
        })
}

fn keep_hash(key: &str, text: &str, cited: Option<&(String, u32)>) -> String {
    let mut h = Sha256::new();
    for part in [
        key,
        text,
        &cited.map(|(s, t)| format!("{s}/{t}")).unwrap_or_default(),
    ] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    format!("{:x}", h.finalize())[..12].to_owned()
}

/// `[A27]` Keep: the first call shows the model's text and the turn it cites; the second, with
/// the hash of what was shown, saves it. The text is a model's and may repeat a tool's output,
/// so nothing is saved that the person did not see.
fn keep(ctx: &CommandCtx, file: &std::path::Path, rest: &str) -> Result<Reply, String> {
    let (key, hash) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let kc = ctx.knowledge.as_deref().ok_or(super::KNOWLEDGE_OFF)?;
    let store = kc.store();
    let node = store
        .node(key)
        .map_err(|e| e.to_string())?
        .filter(keepable)
        .ok_or_else(|| {
            format!(
                "{} is not a decision, problem or fact the model named here",
                visible(key)
            )
        })?;
    let text = keep_text(&node);
    let cited = cited_turn(&**store, &node);
    let want = keep_hash(&node.key, &text, cited.as_ref());
    let hash = hash.trim();
    if hash.is_empty() {
        let place = match &cited {
            Some((s, t)) if *s == ctx.live.session_id => format!("turn {t} of this chat"),
            Some((s, t)) => format!("turn {t} of chat {}", visible(s)),
            None => "no turn".into(),
        };
        let shown = [
            format!(
                "the model named this {} (from {place}):",
                node.kind.as_str()
            ),
            String::new(),
            visible(&text),
            String::new(),
            "It is the model's text and may repeat what a tool printed: read it first.".into(),
            format!("to keep it as your note: /note keep {} {want}", node.key),
        ];
        return Ok(Reply::plain(shown.join("\n")).with_data(serde_json::json!({
            "key": node.key, "text": text, "hash": want,
            "session": cited.as_ref().map(|c| &c.0), "turn": cited.as_ref().map(|c| c.1),
        })));
    }
    if hash != want {
        return Err(
            "what the model named changed since it was shown; run /note keep <key> again".into(),
        );
    }
    let note = notes::save(
        file,
        NewNote {
            text,
            session: cited.as_ref().map(|c| c.0.clone()),
            turn: cited.as_ref().map(|c| c.1),
            suggested_by: Some("model".into()),
        },
        &super::secrets_of(&ctx.loaded),
        super::team::now(),
    )?;
    mirror(ctx, &note);
    Ok(Reply::plain(format!(
        "kept note {} (suggested by the model, kept by you)",
        note.id
    ))
    .with_data(serde_json::to_value(&note).unwrap_or_default()))
}
