//! `/knowledge`: the project's knowledge map as text (docs/design/KNOWLEDGE-CORE.md §5.6, §9). No
//! argument prints the map as an indented tree with the counts (the TUI's entry point, F7); the
//! verbs open, find, trace and list what past sessions did; `status`, `reject` and `rebuild` manage
//! the store. Every label shown passes `visible`.

use hae_knowledge::map::Labelled;
use hae_knowledge::query::{counted, for_human, guard, label_folders};
use hae_knowledge::{Answer, MeView, NodeKind, NodeRef, Query, Relation, Scope};
use hae_protocol::Op;
use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::visible;
use serde_json::{Value, json};

use super::{Builtin, CommandCtx, KNOWLEDGE_OFF, Reply};
use crate::knowledge::{KnowledgeCore, TierState};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "knowledge",
        summary: "the project's knowledge map: open, more, show, find, path, recent, made, chats, forget, me, status, reject, rebuild, purge",
        args: "[open <name> | more <name> <relation> | show <name> | find [--all] <text> | path <a> -> <b> | recent <name> | made <name> | chats [--json] | forget <chat> [--notes] [--yes] | me | status | reject <id> | rebuild [--all] | purge]",
        group: Group::Memory,
        // Reads are answered at once; `rebuild` runs through its op, after a running turn.
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /knowledge [open [--team] <name> | more [--team] <name> <relation> [--in] [--kind <kind>] [--offset <n>] [--limit <n>] | show <name> | show turn:<chat>/<n> | find [--all] <text> | path <a> -> <b> | recent <name> | made <name> | chats [--json] | forget <chat> [--notes] [--yes] | me | status | reject <id> | rebuild [--all] | purge]";
const MORE_USAGE: &str = "usage: /knowledge more [--team] <name> <relation> [--in] [--kind <kind>] [--offset <n>] [--limit <n>]";

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    if ctx.loaded.no_project {
        return Err(format!("/knowledge: {}", super::NO_FOLDER));
    }
    let core = ctx.knowledge.as_deref().ok_or(KNOWLEDGE_OFF)?;
    let args = args.trim();
    let (verb, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
    let rest = rest.trim();
    // The team's pages say which store they read: both know a branch or a commit by one key.
    let (of_team, rest) = match rest.strip_prefix("--team ") {
        Some(name) if matches!(verb, "open" | "more") => (true, name.trim()),
        _ => (false, rest),
    };
    let query = match (verb, rest) {
        ("", _) => return overview(core),
        ("status", "") => return Ok(status(core, &ctx.live.session_id, tier_target(ctx))),
        ("me", "" | "--json") => return Ok(me(core, ctx.team.as_deref(), ctx.config_write)),
        ("rebuild", "") => return Ok(rebuild(false)),
        ("rebuild", "--all") => return Ok(rebuild(true)),
        ("reject", id) => return reject(core, id),
        ("purge", "") => return purge(core),
        // CH3 (CHATS-IN-ONTOLOGY.md §5): a turn in full, for the person (never the model's).
        ("show", name) if name.starts_with("turn:") => return show_turn(core, name),
        ("show", name) if !name.is_empty() => return show(core, name),
        ("made", name) if !name.is_empty() => return made(ctx, core, name),
        ("chats", "" | "--json") => return chats(core, ctx.team.as_deref(), ctx.config_write),
        // CH7 (§9.4): a person's act only (`acts_for_person` gates it before this runs).
        ("forget", rest) if !rest.is_empty() => return forget(ctx, core, rest),
        ("more", rest) => parse_more(rest).ok_or(MORE_USAGE)?,
        ("open", name) if !name.is_empty() => Query::Open {
            name: name.to_owned(),
            limit: None,
        },
        ("recent", name) if !name.is_empty() => Query::Recent {
            name: name.to_owned(),
            limit: None,
        },
        ("find", text) if !text.is_empty() => {
            // `--all`: every registered project's store (KNOWLEDGE-CORE-2.md §4, TK1).
            let (scope, text) = match text.strip_prefix("--all") {
                Some(rest) if rest.is_empty() || rest.starts_with(char::is_whitespace) => {
                    (Scope::All, rest.trim())
                }
                _ => (Scope::Project, text),
            };
            if text.is_empty() {
                return Err(USAGE.into());
            }
            Query::Find {
                text: text.to_owned(),
                kinds: Vec::new(),
                limit: None,
                scope,
            }
        }
        ("path", pair) => {
            let (from, to) = split_path(pair).ok_or("usage: /knowledge path <a> -> <b>")?;
            Query::Path { from, to }
        }
        _ => return Err(USAGE.into()),
    };
    // §4.3 (TK6): a repository or a card across this machine's projects, beside the store's
    // answer (the team store's, with a team).
    let (lines, data) = match &query {
        Query::Open { name, .. } if name.starts_with("repo:") => {
            let rows = core.on_repository(name);
            let lines: Vec<String> = rows
                .iter()
                .map(|r| format!("  {} ({})", visible(&r.name()), visible(&r.root)))
                .collect();
            let data = json!(
                rows.iter()
                    .map(|r| json!({"hash": r.hash, "name": r.name(), "root": r.root}))
                    .collect::<Vec<_>>()
            );
            (
                (!lines.is_empty()).then(|| format!("on this machine:\n{}", lines.join("\n"))),
                ("projects", data),
            )
        }
        Query::Recent { name, .. } if name.starts_with("card:") => {
            let found = core.card_sessions(name);
            let lines: Vec<String> = found
                .iter()
                .take(30)
                .map(|s| {
                    format!(
                        "  {} · {} · {} ({})",
                        crate::run::date(s.at),
                        visible(&s.project),
                        visible(&s.title),
                        s.trust
                    )
                })
                .collect();
            (
                (!lines.is_empty())
                    .then(|| format!("sessions in your projects:\n{}", lines.join("\n"))),
                ("sessions", serde_json::to_value(&found).unwrap_or_default()),
            )
        }
        _ => (None, ("", Value::Null)),
    };
    let read = core.read(&query, of_team);
    // A team-store answer's keys are not this store's: its members keep the answer's own origin.
    let from_team = read.as_ref().is_ok_and(|r| r.from_team);
    let store = (!from_team).then(|| core.store());
    match (read.map(|r| r.answer), lines) {
        // `for_human` escapes its own output (KC1); `visible` over it would escape twice.
        (Ok(answer), lines) => {
            // T61-001: the long form of a past chat is for a person; the model's `hae run` gets
            // the tool's capped, framed text, in the reply and its data alike.
            let framed = guard(&answer, ctx.config_write);
            let mut text = framed.clone().unwrap_or_else(|| for_human(&answer));
            let mut out = match &framed {
                Some(f) => json!({ "answer": null, "framed": f }),
                None => json!({ "answer": answer }),
            };
            // CH6 (CH3's deviation 5): whether a piece of this chat is shared with the team.
            if let (Answer::Opened(o), Some(team), Some(_)) = (&answer, ctx.team.as_deref(), store)
                && let Some(id) = o.node.key.strip_prefix("ses:")
            {
                let shared = crate::chat_forget::pieces_of(team, id);
                if !shared.is_empty() {
                    text = format!("{}\n{}", text.trim_end(), shared_line(shared.len()));
                }
                out["shared"] = json!(shared);
                // PG3: whether the chat's work record is with the team.
                if let Some(record) = team.record_of(id) {
                    out["record"] = json!(record);
                }
            }
            if framed.is_none()
                && let Some(page) = page_of(store.map(|s| &**s), &answer)
            {
                out["page"] = page;
            }
            if let Some(lines) = lines {
                text = format!("{}\n{lines}", text.trim_end());
                out[data.0] = data.1;
            }
            Ok(Reply::plain(text).with_data(out))
        }
        (Err(_), Some(lines)) => {
            let mut out = json!({ "answer": null });
            out[data.0] = data.1;
            Ok(Reply::plain(lines).with_data(out))
        }
        (Err(e), None) => Err(e),
    }
}

/// TD5: the answer as the TUI's map reads it, an additive `page` field beside `answer`: every
/// member with its `mark` (`fact`: read from the files, git or the session record; `person`: a
/// person said so; `model`: the model proposed it), its `detail` (a symbol's kind, else the node
/// kind), its evidence and whether it `leads` anywhere but back here. `open` and `more` give
/// `{node, groups}` (each group with its relation, direction, kind and total), `path` gives
/// `{steps, hops}`, `find` and an ambiguous name `{members}`. Labels are the store's, not escaped:
/// a reader cleans them (the text reply is unchanged).
fn page_of(store: Option<&dyn hae_knowledge::Store>, answer: &Answer) -> Option<Value> {
    let looked = |r: &NodeRef| store.and_then(|s| s.node(&r.key).ok().flatten());
    let member = |r: &NodeRef| {
        let node = looked(r);
        let (trust, author) = node
            .as_ref()
            .map_or((None, None), |n| (Some(n.trust), n.author.clone()));
        let detail = (node.as_ref())
            .and_then(|n| {
                n.extra
                    .get("symbol_kind")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| r.kind.as_str().to_owned());
        // T100-003, T100-004: where a card stands, and a link nobody confirmed.
        let detail = [
            Some(detail.as_str()),
            r.team.link.as_deref(),
            r.team.state.as_deref(),
        ];
        let detail = detail.into_iter().flatten().collect::<Vec<_>>().join(", ");
        // More than the one edge that brought the reader here.
        let leads = match (store, &node) {
            (Some(s), Some(n)) => s.edges_of(n.id).map(|e| e.len() > 1).unwrap_or(false),
            _ => true,
        };
        json!({
            "id": r.id,
            "key": r.key,
            "kind": r.kind,
            "label": r.display.as_deref().unwrap_or(&r.label),
            "mark": mark(r.origin, trust),
            "author": author,
            "detail": detail,
            "evidence": r.evidence,
            "leads": leads,
            "by": r.team.by,
            "why": r.why,
        })
    };
    let group = |g: &hae_knowledge::query::Group| {
        json!({
            "relation": g.relation,
            "outgoing": g.outgoing,
            "kind": g.kind,
            "total": g.total,
            "members": g.nodes.iter().map(member).collect::<Vec<_>>(),
        })
    };
    let node = |o: &hae_knowledge::Opened| {
        let n = &o.node;
        let mut v = member(&o.this());
        v["mark"] = json!(mark(n.origin, Some(n.trust)));
        v["author"] = json!(n.author);
        v["text"] = json!(n.text);
        v
    };
    Some(match answer {
        Answer::Opened(o) => json!({
            "node": node(o),
            "groups": o.groups.iter().map(group).collect::<Vec<_>>(),
        }),
        Answer::More(m) => json!({
            "node": member(&m.node),
            "groups": [group(&m.group)],
            "offset": m.offset,
        }),
        Answer::Path(p) => json!({
            "steps": std::iter::once(&p.from)
                .chain(p.hops.iter().map(|h| &h.0))
                .map(member)
                .collect::<Vec<_>>(),
            "hops": p.hops.iter().map(|(_, r, fwd)| json!({ "relation": r, "forward": fwd })).collect::<Vec<_>>(),
        }),
        Answer::Found(f) => json!({ "members": f.hits.iter().map(member).collect::<Vec<_>>() }),
        Answer::Ambiguous { candidates, .. } => {
            json!({ "members": candidates.iter().map(member).collect::<Vec<_>>() })
        }
        _ => return None,
    })
}

/// The origin mark of a row (design §4.17): what a model proposed, what a person said, or a fact.
fn mark(origin: hae_knowledge::Origin, trust: Option<hae_knowledge::Trust>) -> &'static str {
    use hae_knowledge::{Origin, Trust};
    match (origin, trust) {
        (Origin::Model, _) | (_, Some(Trust::Proposed)) => "model",
        (Origin::User, _) | (_, Some(Trust::Confirmed)) => "person",
        _ => "fact",
    }
}

/// `<name> <relation> [--in] [--kind <kind>] [--offset <n>] [--limit <n>]`: the flags anywhere
/// after the name, the relation the last other word (`calls`, `-calls->` or `<-calls-`, which is
/// `--in`), the name the words before it.
fn parse_more(rest: &str) -> Option<Query> {
    let mut words: Vec<&str> = Vec::new();
    let (mut outgoing, mut kind, mut offset, mut limit) = (true, None, 0, None);
    let mut it = rest.split_whitespace();
    while let Some(w) = it.next() {
        match w {
            "--in" => outgoing = false,
            "--out" => outgoing = true,
            "--kind" => kind = Some(NodeKind::parse(it.next()?)?),
            "--offset" => offset = it.next()?.parse().ok()?,
            "--limit" => limit = Some(it.next()?.parse().ok()?),
            w => words.push(w),
        }
    }
    let rel = words.pop()?;
    if rel.starts_with("<-") {
        outgoing = false;
    }
    let relation = Relation::parse(
        rel.trim_start_matches("<-")
            .trim_start_matches('-')
            .trim_end_matches("->")
            .trim_end_matches('-'),
    )?;
    (!words.is_empty()).then(|| Query::More {
        name: words.join(" "),
        relation,
        outgoing,
        kind,
        offset,
        limit,
    })
}

/// `/knowledge show <name>`: the lines the node's evidence names (`KnowledgeCore::show`).
fn show(core: &KnowledgeCore, name: &str) -> Result<Reply, String> {
    let open = Query::Open {
        name: name.to_owned(),
        limit: Some(1),
    };
    let node = match core.answer(&open)? {
        Answer::Opened(o) => o.node,
        Answer::Ambiguous { .. } => {
            return Err(format!(
                "/knowledge show: \"{}\" names several nodes; show one by its key",
                visible(name)
            ));
        }
        _ => return Err(format!("/knowledge show: not found: {}", visible(name))),
    };
    let Some(path) = node.evidence.path.as_deref() else {
        return Err(format!(
            "/knowledge show: {} {} has no lines in a file",
            node.kind.as_str(),
            visible(&node.label)
        ));
    };
    let shown = core
        .show(path, node.evidence.start, node.evidence.end)
        .map_err(|e| format!("/knowledge show: {}", visible(&e)))?;
    let mut text = vec![visible(&hae_knowledge::query::at(&node.evidence))];
    for (n, line) in &shown.lines {
        text.push(format!("{n:>5}  {}", crate::knowledge::show_line(line)));
    }
    if shown.truncated {
        text.push(format!(
            "… cut at {} lines",
            crate::knowledge::SHOW_MAX_LINES
        ));
    }
    let lines: Vec<_> = (shown.lines.iter())
        .map(|(n, t)| json!({ "n": n, "text": t }))
        .collect();
    Ok(Reply::plain(text.join("\n")).with_data(json!({ "show": {
        "key": node.key,
        "path": shown.path,
        "start": node.evidence.start,
        "end": node.evidence.end,
        "lines": lines,
        "truncated": shown.truncated,
    }})))
}

/// `/knowledge show turn:<id>/<n>` (§5): [`crate::chat_read::show_turn`].
fn show_turn(core: &KnowledgeCore, key: &str) -> Result<Reply, String> {
    // `[A13]`: never for a run a session started (`hae run "/knowledge show turn:…"` from a
    // model's `bash`): the turn in full is the person's, and only at their own surface.
    if std::env::var_os(hae_protocol::UNDER_SESSION).is_some() {
        return Err(
            "/knowledge show turn: a Haecceity session started this run; read a past turn in your own terminal".into(),
        );
    }
    let (data, sessions, root, secrets) = core.chat_context();
    let (Some(data), Some(sessions)) = (data, sessions) else {
        return Err("/knowledge show: this session has no session files to read".into());
    };
    let shown = crate::chat_read::show_turn(sessions, data, root, key, secrets)
        .map_err(|e| format!("/knowledge show: {e}"))?;
    Ok(Reply::plain(shown.text.clone()).with_data(json!({ "turn": shown })))
}

/// `/knowledge made <name>` (§4.3): which chats made a file, a symbol, a commit or a card.
fn made(ctx: &CommandCtx, core: &KnowledgeCore, name: &str) -> Result<Reply, String> {
    let answer = crate::chat_read::made_answer(core, name)?;
    if let Some(framed) = guard(&answer, ctx.config_write) {
        return Ok(
            Reply::plain(framed.clone()).with_data(json!({ "answer": null, "framed": framed }))
        );
    }
    Ok(Reply::plain(for_human(&answer)).with_data(json!({ "answer": answer })))
}

/// `/knowledge chats` (§5): this project's chats, newest first, with what each produced.
fn chats(
    core: &KnowledgeCore,
    team: Option<&crate::team::TeamCore>,
    person: bool,
) -> Result<Reply, String> {
    use hae_knowledge::words;
    if !core.config().chats.enabled {
        return Ok(Reply::plain(format!(
            "{}: {}",
            words::UNKNOWN,
            hae_knowledge::unknown::CHATS_OFF
        ))
        .with_data(json!({ "chats": [] })));
    }
    let mut rows = core.store().chats(CHATS_SHOWN).map_err(|e| e.to_string())?;
    hae_knowledge::query::guard_chats(&mut rows, person);
    if rows.is_empty() {
        return Ok(Reply::plain(format!(
            "no {} of this project on the map yet",
            words::CHATS
        ))
        .with_data(json!({ "chats": [] })));
    }
    let mut lines = vec![format!(
        "{} of this project, newest first ({})",
        words::CHATS,
        rows.len()
    )];
    let mut data = Vec::with_capacity(rows.len());
    for r in &rows {
        let id = r.session.key.strip_prefix("ses:").unwrap_or_default();
        let shared = team.map_or(0, |t| crate::chat_forget::pieces_of(t, id).len());
        let mut row = serde_json::to_value(r).unwrap_or_default();
        row["shared"] = json!(shared);
        data.push(row);
        let mut what = vec![counted(r.turns, "turn")];
        if r.files > 0 {
            what.push(counted(r.files, "file"));
        }
        for (n, word) in [
            (r.made, words::MADE),
            (r.carried, words::CARRIED),
            (r.probable, words::PROBABLE),
        ] {
            if n > 0 {
                what.push(format!("{n} {word}"));
            }
        }
        if r.notes > 0 {
            what.push(format!("{} {}", r.notes, words::NOTES));
        }
        for c in &r.cards {
            what.push(format!("card \"{}\"", visible(&c.label)));
        }
        if shared > 0 {
            what.push(SHARED.to_owned());
        }
        lines.push(format!(
            "  {}  \"{}\" ({}) · {}",
            visible(&r.day),
            visible(&r.session.label),
            visible(&r.session.key),
            what.join(" · ")
        ));
    }
    Ok(Reply::plain(lines.join("\n")).with_data(json!({ "chats": data })))
}

/// The mark of a chat a piece of which is shared with the team (`/knowledge chats`).
const SHARED: &str = "shared";

/// A chat's `open`: how many of its pieces are shared, and how one is taken back.
fn shared_line(n: usize) -> String {
    let what = if n == 1 {
        "1 piece".to_owned()
    } else {
        format!("{n} pieces")
    };
    format!("{SHARED} with the team: {what} of this chat (/team withdraw <id> takes one back)")
}

/// `/knowledge forget <chat> [--notes] [--yes]` (§9.4): without `--yes` the ask (what goes, what
/// is withdrawn, what cannot be reached); with it, [`crate::chat_forget::forget`].
fn forget(ctx: &CommandCtx, core: &KnowledgeCore, rest: &str) -> Result<Reply, String> {
    let mut name = None;
    let (mut notes, mut yes) = (false, false);
    for w in rest.split_whitespace() {
        match w {
            "--notes" => notes = true,
            "--yes" => yes = true,
            _ if name.is_none() => name = Some(w),
            _ => return Err(FORGET_USAGE.into()),
        }
    }
    let name = name.ok_or(FORGET_USAGE)?;
    let chat = crate::chat_forget::resolve(core, name, &ctx.live.session_id)
        .map_err(|e| format!("/knowledge forget: {e}"))?;
    let team = ctx.team.as_deref();
    if !yes {
        let (text, data) = crate::chat_forget::ask(core, team, &chat, notes);
        return Ok(Reply::plain(text).with_data(data));
    }
    let report = crate::chat_forget::forget(core, team, &ctx.forget, &chat, notes, now_secs());
    let text = crate::chat_forget::said(&chat, &report);
    Ok(Reply::plain(text).with_data(json!({ "forgot": report })))
}

const FORGET_USAGE: &str = "usage: /knowledge forget <chat> [--notes] [--yes]";

/// Chats `/knowledge chats` lists at most.
const CHATS_SHOWN: u32 = 200;

/// `a -> b` or `a to b`.
fn split_path(pair: &str) -> Option<(String, String)> {
    let (from, to) = pair.split_once("->").or_else(|| pair.split_once(" to "))?;
    let (from, to) = (from.trim(), to.trim());
    (!from.is_empty() && !to.is_empty()).then(|| (from.to_owned(), to.to_owned()))
}

fn rebuild(all: bool) -> Reply {
    Reply::plain(if all {
        "rebuilding… (model-made nodes dropped too)"
    } else {
        "rebuilding…"
    })
    .then(Op::KnowledgeRebuild { all })
}

fn reject(core: &KnowledgeCore, id: &str) -> Result<Reply, String> {
    let id: i64 = id
        .parse()
        .map_err(|_| "usage: /knowledge reject <id> (a node id from /knowledge open)")?;
    let store = core.store();
    let label = store
        .node_by_id(id)
        .map_err(|e| e.to_string())?
        .map(|n| n.label);
    if store.reject(id, now_secs()).map_err(|e| e.to_string())? {
        let label = label.unwrap_or_default();
        Ok(Reply::plain(format!("rejected {}", visible(&label)))
            .with_data(json!({ "rejected": id })))
    } else {
        Err(format!(
            "/knowledge reject: {id} is not a live model-made node"
        ))
    }
}

/// `/knowledge purge` (KRET, owner's decision 2026-12-19): delete every expired row now, before
/// the retention pass would at 90 days, in one transaction.
fn purge(core: &KnowledgeCore) -> Result<Reply, String> {
    let n = (core.store().purge_expired(u64::MAX, u64::MAX)).map_err(|e| e.to_string())?;
    Ok(Reply::plain(format!(
        "deleted {n} expired knowledge {}",
        if n == 1 { "entry" } else { "entries" }
    ))
    .with_data(json!({ "purged": n })))
}

/// The map as an indented tree with the store's counts (§9).
fn overview(core: &KnowledgeCore) -> Result<Reply, String> {
    let store = core.store();
    let stats = store.stats().map_err(|e| e.to_string())?;
    let facts = store.map_facts().map_err(|e| e.to_string())?;
    let mut lines = vec![format!(
        "knowledge map: {} nodes, {} edges, {} files, {} sessions{}",
        stats.nodes,
        stats.edges,
        stats.files,
        stats.sessions,
        if core.building() {
            " (building…)"
        } else {
            ""
        }
    )];
    let label = |l: &Labelled| visible(&l.label);
    let mut top: Vec<&Labelled> = Vec::new();
    if !facts.packages.is_empty() {
        lines.push("packages".into());
        for p in &facts.packages {
            lines.push(format!(
                "  {} ({} modules, {} symbols)",
                label(&p.item),
                p.modules,
                p.symbols
            ));
            top.push(&p.item);
        }
    }
    if !facts.doc_areas.is_empty() {
        lines.push("docs".into());
        for d in &facts.doc_areas {
            lines.push(format!("  {} ({} documents)", label(&d.item), d.documents));
            top.push(&d.item);
        }
    }
    if facts.sessions > 0 {
        let mut line = format!("conversations: {} sessions", facts.sessions);
        if let Some(at) = facts.last_session_at {
            line.push_str(&format!(", last {}", crate::run::date(at)));
        }
        if !facts.most_about.is_empty() {
            let about: Vec<String> = facts.most_about.iter().map(label).collect();
            line.push_str(&format!(", most about: {}", about.join(", ")));
        }
        lines.push(line);
    }
    if !facts.topics.is_empty() {
        lines.push("topics (model-named)".into());
        for t in &facts.topics {
            lines.push(format!("  {}", label(t)));
            top.push(t);
        }
    }
    if facts.decisions > 0 {
        lines.push(format!(
            "decisions (model-named): {} (/knowledge find decision)",
            facts.decisions
        ));
    }
    if facts.examples > 0 {
        lines.push(format!(
            "fixtures and examples: {} packages and document areas (/knowledge open examples:.)",
            facts.examples
        ));
    }
    if !facts.has_concepts() {
        lines.push(if core.building() {
            "the first build is running; the map reaches the model from the next session".into()
        } else {
            "nothing to map yet: no package, docs folder or topic was found".into()
        });
    } else if !core.offered() {
        lines.push("the map reaches the model from the next session".into());
    }
    lines.push("open one: /knowledge open <name>".into());
    // KRET: deleted 90 days after they expired, or now on request.
    let expired = store.expired_before(u64::MAX).map_err(|e| e.to_string())?;
    if expired > 0 {
        lines.push(format!(
            "{expired} expired entries, deleted {} days after they expired: /knowledge purge deletes them now",
            hae_knowledge::EXPIRED_KEEP_DAYS
        ));
    }
    let keys = top.into_iter().map(|l| l.key.clone());
    let roots = ["examples:.", "history:.", "conv:."].map(str::to_owned);
    let mut top: Vec<NodeRef> = (keys.chain(roots))
        .filter_map(|k| store.node(&k).ok().flatten().filter(|n| n.live()))
        .map(|n| NodeRef::of(&n, 0.0))
        .collect();
    label_folders(&mut top);
    let overview = store.overview().map_err(|e| e.to_string())?;
    Ok(Reply::plain(lines.join("\n")).with_data(json!({
        "map": stats,
        "top": top,
        "sizes": overview.sizes,
        "links": overview.links,
        "within": overview.within,
        "expired": expired,
    })))
}

/// `/knowledge me` (KNOWLEDGE-CORE-2.md §4.3, TK1): the person's projects, their repositories and
/// the links between projects, as text; the data is the `MeView` itself (`--json`).
fn me(core: &KnowledgeCore, team: Option<&crate::team::TeamCore>, person: bool) -> Reply {
    let mut view: MeView = core.me();
    // §4.3: the cards the person's published sessions link to, from the team store (TK6).
    if let Some((team, me)) = team.and_then(|t| Some((t, t.me()?))) {
        view.cards = hae_team::kanban::me_cards(
            &*team.store(),
            &me.account,
            team.config().stalled_days,
            now_secs(),
        )
        .unwrap_or_default();
    }
    if let Some(team) = team {
        crate::team_links::add_to_me(&*team.store(), &mut view);
    }
    let mut lines = me_lines(&view);
    if view.projects.len() < 2 {
        lines.push("one project so far: the others join as you open them".into());
    }
    lines.push("search them all: /knowledge find --all <words>".into());
    if let Some(framed) = hae_knowledge::query::guard_me(&view, &lines, person) {
        return Reply::plain(framed.clone()).with_data(json!({ "framed": framed }));
    }
    let data = serde_json::to_value(&view).unwrap_or_default();
    Reply::plain(lines.join("\n")).with_data(data)
}

/// `/knowledge me` and `hae knowledge me` as text: one entry per repository with its folders
/// under it (T101-003), then the folders without one, the links and the cards.
pub fn me_lines(view: &MeView) -> Vec<String> {
    let folder = |p: &hae_knowledge::MeProject| {
        let last = (p.last_session_at)
            .map_or_else(String::new, |at| format!(", last {}", crate::run::date(at)));
        let gone = match p.missing {
            true => " · folder gone (store kept)",
            false => "",
        };
        format!("{} ({} nodes{last}){gone}", visible(p.shown()), p.nodes)
    };
    let mut lines = vec![format!(
        "your projects: {} · repositories: {} · cards: {}",
        view.projects.len(),
        view.repositories.len(),
        view.cards.len()
    )];
    for r in &view.repositories {
        let mut line = format!("  {}", visible(&r.label));
        if !r.branches.is_empty() {
            let branches: Vec<String> = r.branches.iter().map(|b| visible(b)).collect();
            line.push_str(&format!(" (branches {})", branches.join(", ")));
        }
        lines.push(line);
        for hash in &r.projects {
            if let Some(p) = view.projects.iter().find(|p| p.hash == *hash) {
                lines.push(format!("  · {}", folder(p)));
            }
        }
    }
    for p in view.projects.iter().filter(|p| p.repository.is_none()) {
        lines.push(format!("  {}", folder(p)));
    }
    for l in hae_knowledge::query::me_link_lines(view) {
        lines.push(format!("  {l}"));
    }
    for c in &view.cards {
        lines.push(format!(
            "  card {} · {} · {} · {}",
            visible(&c.key),
            visible(&c.title),
            c.lane,
            counted(c.sessions, "session")
        ));
    }
    lines
}

/// Files, nodes, edges, sessions, model nodes, size, last build, budget, the tier (§5.6, F9, F14).
fn status(core: &KnowledgeCore, session: &str, (provider, model): (String, String)) -> Reply {
    let store = core.store();
    let stats = store.stats().unwrap_or_default();
    let (tokens, calls) = store.budget_used(session).unwrap_or_default();
    let (state, last, rejected) = core.tier_status(session);
    let path = store.path().map_or("in memory".to_owned(), |p| {
        visible(&p.display().to_string())
    });
    let built = stats
        .last_build_at
        .map_or("never".to_owned(), crate::run::date);
    let rows = core.registered();
    let projects = rows.len();
    let drops: Vec<(String, u64)> = (rows.iter())
        .filter_map(|r| Some((r.name(), r.pending_drop_at()?)))
        .collect();
    let orphans = core.orphans();
    let state_text = match state {
        TierState::On => "on",
        TierState::Off => "off",
        TierState::OverBudget => "over budget",
        TierState::Stopped => "stopped (3 failures)",
    };
    let lines = [
        format!("knowledge store: {path}"),
        format!(
            "  {} files · {} nodes · {} edges · {} sessions · {} model nodes",
            stats.files, stats.nodes, stats.edges, stats.sessions, stats.model_nodes
        ),
        format!(
            "  {} KiB on disk · last build {built}{}",
            stats.bytes_on_disk / 1024,
            if core.building() {
                " · building…"
            } else {
                ""
            }
        ),
        format!(
            "model tier: {state_text} · last: {} · rejected items: {rejected}",
            last.as_deref().map_or("none".to_owned(), visible)
        ),
        format!("  this session: {tokens} tokens in {calls} calls"),
        chats_line(core),
        match core.git_skipped() {
            Some(why) => visible(&why),
            None if core.reads_git() => "git history: read".to_owned(),
            None => "git history: off (web page: Settings › Knowledge and chats › Read the history of changes)".to_owned(),
        },
        format!("projects registered: {projects}"),
        match orphans.as_slice() {
            [] => "orphan stores: none".to_owned(),
            o => format!(
                "orphan stores (no live project; kept until you delete one with `hae \
                 knowledge forget <key>`): {}",
                (o.iter())
                    .map(|o| {
                        let what = o
                            .root
                            .as_deref()
                            .map(|r| {
                                std::path::Path::new(r)
                                    .file_name()
                                    .map_or(r.to_owned(), |n| n.to_string_lossy().into_owned())
                            })
                            .or_else(|| o.repository.clone())
                            .unwrap_or_else(|| "unknown project".into());
                        format!(
                            "{} ({}, {} KiB)",
                            o.hash,
                            visible(&what),
                            o.bytes.div_ceil(1024)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        },
        "deleting the store loses nothing you wrote: it is rebuilt from the project and your \
         sessions (model-made nodes are the model's)"
            .into(),
    ];
    Reply::plain(lines.join("\n")).with_data(json!({
        "stats": stats,
        "budget": { "tokens": tokens, "calls": calls },
        "git_skipped": core.git_skipped(),
        "registry": {
            "projects": projects,
            "pending_drops": drops.iter().map(|(n, at)| json!({ "name": n, "at": at })).collect::<Vec<_>>(),
            "orphans": orphans,
        },
        "tier": {
            "state": state.as_str(), "last": last, "rejected_items": rejected,
            "provider": provider, "model": model,
        },
    }))
}

/// §10.4 (CH2 left it to CH3): `chats: N (M in the long form, K waiting to be read)`.
fn chats_line(core: &KnowledgeCore) -> String {
    use hae_knowledge::words;
    if !core.config().chats.enabled {
        return format!(
            "{}: off (web page: Settings › Knowledge and chats › Chats on the map)",
            words::CHATS
        );
    }
    let (_, sessions, root, _) = core.chat_context();
    let Some(sessions) = sessions else {
        return format!("{}: no session files in this session", words::CHATS);
    };
    let (total, long, waiting) = crate::chat_read::chat_counts(&**core.store(), sessions, root);
    format!(
        "{}: {total} ({long} in the long form, {waiting} waiting to be read)",
        words::CHATS
    )
}

/// S1: `(provider, model)` the tier sends the turn text to: `knowledge.model.model`, else the
/// session's model.
fn tier_target(ctx: &CommandCtx) -> (String, String) {
    let c = &ctx.loaded.config;
    let session = super::config::model(ctx);
    c.parse_model_ref(c.knowledge.model.model.as_deref().unwrap_or(&session))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ctx, full, reply};
    use super::*;

    #[test]
    fn path_takes_an_arrow_or_to() {
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(split_path("a -> b c"), pair("a", "b c"));
        assert_eq!(split_path("run to Store::open"), pair("run", "Store::open"));
        assert_eq!(split_path("a ->"), None);
        assert_eq!(split_path("a b"), None);
    }

    #[test]
    fn without_a_core_every_verb_says_it_is_off() {
        let ctx = ctx();
        for line in ["/knowledge", "/knowledge status", "/knowledge rebuild"] {
            let (text, error) = reply(&ctx, line);
            assert!(error && text == KNOWLEDGE_OFF, "{line}: {text}");
        }
        // `rebuild` asks for the op only through a core; the op itself is the engine's.
        assert!(full(&ctx, "/knowledge rebuild").2.is_empty());
        assert!(matches!(
            rebuild(true).ops.as_slice(),
            [Op::KnowledgeRebuild { all: true }]
        ));
    }
}
