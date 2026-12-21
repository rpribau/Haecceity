//! `/team`: the team's status and the person's controls (docs/design/KNOWLEDGE-CORE-2.md §10.1):
//! `sync`, `publish [--view]`, `withdraw <packet>`, `show <id>`, `mute|unmute|allow <id>`,
//! `distrust|trust <account>`, `triage [--evaluate]`; `--json` puts the view in `data` (the
//! shapes of `hae_team::views`). Every text from the team passes `visible`.

use hae_knowledge::{Batch, Evidence, NewEdge, NewNode, NodeKind, Origin, Relation, Trust};
use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};
use hae_protocol::visible;
use hae_team::views::{DirectiveState, TeamStatus, Triage};
use hae_team::{CardLine, CardLineKind, Role, Verb};

use super::{Builtin, CommandCtx, Reply};
use crate::team::{TEAM_OFF, TeamCore};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "team",
        summary: "your team: status, sync, publish this session's work record, directives, triage",
        args: "[sync | publish [--view] | withdraw <packet> | show <id> | mute|unmute|allow <id> | distrust|trust <account> | triage [--evaluate] | triage confirm <repo> <branch|-> <card> | triage none <repo> <branch|->] [--json]",
        group: Group::Context,
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /team [sync | publish [--view] | withdraw <packet> | show <id> | mute|unmute|allow <id> | distrust|trust <account> | triage [--evaluate] | triage confirm <repo key> <branch|-> <card key> | triage none <repo key> <branch|->] [--json]";

/// The team, or the line that says there is none.
pub(super) fn core(ctx: &CommandCtx) -> Result<&TeamCore, String> {
    ctx.team.as_deref().ok_or_else(|| TEAM_OFF.to_owned())
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let words: Vec<&str> = args.split_whitespace().filter(|w| *w != "--json").collect();
    match words.as_slice() {
        [] => Ok(status(team)),
        ["sync"] => Ok(Reply::plain("syncing the team…").then(Op::TeamSync {})),
        ["publish"] | ["publish", "--view"] => {
            let session = team
                .pending_session(&ctx.live.session_id)
                .unwrap_or_else(|| ctx.live.session_id.clone());
            if words.len() == 2 {
                let packet = team.build(&session).map_err(|e| e.to_string())?;
                let data = serde_json::to_value(&packet).unwrap_or_default();
                // shortcut: the JSON is the view until TK2's `packet::view` lands, then that text.
                let text = match hae_team::packet::view(&packet) {
                    t if t.is_empty() => serde_json::to_string_pretty(&packet).unwrap_or_default(),
                    t => t,
                };
                return Ok(Reply::plain(visible(&text)).with_data(data));
            }
            // shortcut: git runs on the command's thread (seconds at most); a background job with
            // a reply event when the protocol has one.
            team.publish_now(&session).map(Reply::plain)
        }
        ["withdraw", packet] => team
            .run_verb(&Verb::Withdraw {
                packet: (*packet).to_owned(),
            })
            .map(|done| Reply::plain(format!("withdrawn {packet}: {done}"))),
        ["show", id] => show(team, id),
        [
            verb @ ("mute" | "unmute" | "allow" | "distrust" | "trust"),
            value,
        ] => team.set_local(verb, value).map(Reply::plain),
        ["triage"] | ["triage", "--evaluate"] => triage(team, words.len() == 2),
        ["triage", "confirm", repo, branch, card] => act(team, repo, branch, Some(card)),
        ["triage", "none", repo, branch] => act(team, repo, branch, None),
        _ => Err(USAGE.into()),
    }
}

fn status(team: &TeamCore) -> Reply {
    let s = team.status();
    let data = serde_json::to_value(&s).unwrap_or_default();
    Reply::plain(status_text(&s)).with_data(data)
}

fn status_text(s: &TeamStatus) -> String {
    let mut out = Vec::new();
    if let Some(t) = &s.team {
        let name = if t.name.is_empty() {
            t.key.as_str()
        } else {
            t.name.as_str()
        };
        out.push(format!(
            "team {} ({})",
            visible(name),
            visible(&t.repository)
        ));
    }
    out.push(format!(
        "you: {} · {}",
        s.account
            .as_deref()
            .map_or_else(|| "not joined (hae team join)".into(), visible),
        role(s.role)
    ));
    let publish = match s.publish.as_str() {
        "auto" => {
            "publish: AUTO (every session's work record is published without asking)".to_owned()
        }
        p => format!("publish: {p}"),
    };
    out.push(format!("{publish} · level: {}", s.level));
    out.push(match (s.last_sync, s.syncing, s.offline) {
        (_, true, _) => "syncing…".to_owned(),
        (Some(at), _, offline) => format!(
            "last sync: {}{}",
            crate::run::date(at),
            if offline { " (offline since)" } else { "" }
        ),
        (None, _, true) => "never synced (offline)".to_owned(),
        (None, _, false) => "never synced".to_owned(),
    });
    out.push(format!(
        "packets published: {} · outbox: {}",
        s.packets_published, s.outbox
    ));
    if s.merged {
        out.push(hae_team::views::MERGED_NOTE.to_owned());
    }
    for p in &s.pending_publish {
        out.push(format!(
            "pending publish: {} ({} files, {} commits{}) · /team publish [--view]",
            visible(&p.title),
            p.files,
            p.commits,
            p.card
                .as_deref()
                .map(|c| format!(", {}", visible(c)))
                .unwrap_or_default()
        ));
    }
    for w in &s.withheld {
        out.push(format!(
            "withheld: {} ({}, {})",
            w.reason,
            visible(&w.login),
            visible(&w.file)
        ));
    }
    for d in &s.directives {
        let state = match d.state {
            DirectiveState::New => "new",
            DirectiveState::Live => "live",
            DirectiveState::Muted => "muted",
            DirectiveState::Expired => "expired",
            DirectiveState::Held => "held: suspicious text, /team allow to accept",
        };
        out.push(format!(
            "directive [{state}{}] {} · {}",
            if d.applies { ", applies" } else { "" },
            visible(&d.title),
            d.key
        ));
    }
    for u in &s.unplanned {
        out.push(format!(
            "unplanned sessions in {}: {}",
            visible(&u.repository),
            u.sessions
        ));
    }
    if let Some(e) = &s.evaluation {
        out.push(evaluation_line(e));
    }
    out.join("\n")
}

pub(super) fn role(role: Role) -> &'static str {
    match role {
        Role::Lead => "lead",
        Role::Member => "member",
        Role::Reader => "reader",
        Role::None => "not on the roster",
    }
}

fn evaluation_line(e: &hae_team::Evaluation) -> String {
    format!(
        "proposer accuracy: top-1 {:.0}% · top-3 {:.0}% over {} links{}",
        e.top1 * 100.0,
        e.top3 * 100.0,
        e.links,
        if e.dropped {
            " · WARNING: dropped more than 15 points"
        } else {
            ""
        }
    )
}

fn show(team: &TeamCore, id: &str) -> Result<Reply, String> {
    let key = if id.starts_with("directive:") {
        id.to_owned()
    } else {
        format!("directive:{id}")
    };
    let node = team
        .store()
        .node(&key)
        .map_err(|e| e.to_string())?
        .filter(|n| n.live())
        .ok_or_else(|| format!("no directive {key}"))?;
    Ok(Reply::plain(format!(
        "{}\n{} · {}\n\n{}",
        visible(&node.label),
        visible(node.author.as_deref().unwrap_or("")),
        node.extra
            .get("valid_from")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        visible(&node.text)
    )))
}

fn triage(team: &TeamCore, evaluate: bool) -> Result<Reply, String> {
    let store = team.store();
    let own = match team.role() {
        Role::Lead => None,
        _ => Some(team.me().map(|m| m.account).unwrap_or_default()),
    };
    let mut t: Triage =
        hae_team::proposer::triage(&*store, own.as_deref(), now()).map_err(|e| e.to_string())?;
    // A lead's triage also lists the concept proposals waiting for `/ontology accept|reject`.
    if own.is_none() {
        t.concept_proposals = super::ontology::proposals(team)
            .into_iter()
            .map(Into::into)
            .collect();
    }
    t.evaluation = if evaluate {
        let e = hae_team::proposer::evaluate(&*store, now()).map_err(|e| e.to_string())?;
        Some(team.record_evaluation(e))
    } else {
        team.last_evaluation()
    };
    let mut out = Vec::new();
    for g in &t.groups {
        out.push(format!(
            "{}{} · {} session{}",
            visible(&g.repository),
            g.branch
                .as_deref()
                .map(|b| format!(" @ {}", visible(b)))
                .unwrap_or_default(),
            g.sessions.len(),
            if g.sessions.len() == 1 { "" } else { "s" }
        ));
        for p in &g.proposals {
            out.push(format!(
                "  maybe {} {} ({:.0}%): {}",
                visible(&p.card),
                visible(&p.title),
                p.share * 100.0,
                p.reasons
                    .iter()
                    .map(|r| visible(r))
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
    }
    if t.groups.is_empty() {
        out.push("nothing to triage".to_owned());
    }
    for topic in t.topics.iter().take(10) {
        out.push(format!(
            "topic {} · {} sessions",
            visible(&topic.label),
            topic.sessions
        ));
    }
    if let Some(e) = &t.evaluation {
        out.push(evaluation_line(e));
    }
    let mut data = serde_json::to_value(&t).unwrap_or_default();
    // Coordinator's TK4/TK5 decision: each row says whether this person may act on it (a lead on
    // every group, a member on their own sessions; the member's view holds only those).
    let may_act = matches!(team.role(), Role::Lead | Role::Member);
    if let Some(groups) = data.get_mut("groups").and_then(|g| g.as_array_mut()) {
        for g in groups {
            g["may_act"] = may_act.into();
        }
    }
    Ok(Reply::plain(out.join("\n")).with_data(data))
}

/// `/team triage confirm <repo> <branch|-> <card>` and `/team triage none <repo> <branch|->`
/// (§6.3; coordinator's TK4/TK5 decision): the sessions of that group with no structural or
/// confirmed link, a lead's all of them, a member's own only. Each becomes a signed line of the
/// person's `cards.<key8>.jsonl` (a lead confirming a branch: one line for the branch) and, at
/// once in this person's team store, a confirmed `links` edge (the proposer stops for them; a
/// proposed restatement never lowers it, §3.4) or the session's `extra.no_card`.
fn act(team: &TeamCore, repo: &str, branch: &str, card: Option<&str>) -> Result<Reply, String> {
    let branch = (branch != "-").then_some(branch);
    let me = team.me().ok_or("not joined to the team (hae team join)")?;
    let role = team.role();
    if !matches!(role, Role::Lead | Role::Member) {
        return Err(format!(
            "a {} confirms nothing: only members and leads triage",
            super::team::role(role)
        ));
    }
    let store = team.store();
    let card = match card {
        Some(c) => {
            let node = store
                .node(c)
                .map_err(|e| e.to_string())?
                .filter(|n| n.live());
            if node.is_none_or(|n| n.kind != NodeKind::Card) {
                return Err(format!("no card {c} in the team store"));
            }
            Some(c)
        }
        None => None,
    };
    // Every session of the group (all authors), from the lead's view of the team.
    let all = hae_team::proposer::triage(&*store, None, now()).map_err(|e| e.to_string())?;
    let group = all
        .groups
        .into_iter()
        .find(|g| g.repository == repo && g.branch.as_deref() == branch)
        .ok_or_else(|| {
            format!(
                "no proposals to triage for {repo} {}",
                branch.unwrap_or("-")
            )
        })?;
    let lead = role == Role::Lead;
    let sessions: Vec<_> = group
        .sessions
        .iter()
        .filter(|s| lead || s.author == me.account)
        .collect();
    if sessions.is_empty() {
        return Err(
            "a member triages only their own sessions; this group has none of yours".into(),
        );
    }
    let now = now();
    let line = |session: Option<String>, branch: Option<String>| CardLine {
        v: hae_team::FILE_VERSION,
        at: now,
        kind: if card.is_some() {
            CardLineKind::Link
        } else {
            CardLineKind::NoCard
        },
        card: card.unwrap_or_default().to_owned(),
        session,
        branch,
        lane: None,
        by: me.account.clone(),
    };
    let lines: Vec<CardLine> = match branch {
        Some(b) if lead => vec![line(
            None,
            Some(format!("{}@{b}", repo.trim_start_matches("repo:"))),
        )],
        _ => sessions
            .iter()
            .map(|s| line(Some(s.key.trim_start_matches("ses:").to_owned()), None))
            .collect(),
    };
    let mut done = Vec::new();
    for l in lines {
        done.push(team.run_verb(&Verb::Card(l))?);
    }
    let mut batch = Batch::default();
    for s in &sessions {
        match card {
            Some(c) => batch.edges.push(NewEdge {
                src_key: s.key.clone(),
                dst_key: c.to_owned(),
                relation: Relation::Links,
                origin: Origin::User,
                source: "triage".into(),
                confidence: 1.0,
                evidence: Evidence {
                    session: Some("triage".into()),
                    ..Evidence::default()
                },
                valid_from: now,
                trust: Trust::Confirmed,
                author: Some(me.account.clone()),
                packet: None,
                extra: serde_json::json!({"by": "person"}),
            }),
            None => {
                if let Some(n) = store.node(&s.key).map_err(|e| e.to_string())? {
                    let mut extra = n.extra.clone();
                    if !extra.is_object() {
                        extra = serde_json::json!({});
                    }
                    extra["no_card"] = true.into();
                    batch.nodes.push(NewNode {
                        key: n.key,
                        kind: n.kind,
                        label: n.label,
                        text: n.text,
                        origin: n.origin,
                        source: n.source,
                        confidence: n.confidence,
                        evidence: n.evidence,
                        valid_from: n.valid_from,
                        extra,
                        trust: n.trust,
                        author: n.author,
                        packet: n.packet,
                    });
                }
            }
        }
    }
    store.apply(batch, now).map_err(|e| e.to_string())?;
    let what = card.map_or_else(|| "no card".to_owned(), |c| format!("confirmed {c}"));
    Ok(Reply::plain(format!(
        "{what} for {} session{} of {repo} {} ({})",
        sessions.len(),
        if sessions.len() == 1 { "" } else { "s" },
        branch.unwrap_or("-"),
        done.join(", ")
    )))
}
