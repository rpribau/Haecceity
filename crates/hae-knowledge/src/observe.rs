//! Engine → store input (§2.3, §5.3). Owner: KC3. `Observation` is the contract (FROZEN SHAPE during
//! the wave); KC4 builds observations from `AgentEvent`, `Op::UserInput` and `TraceRecord`; KC3
//! writes [`observe`].

use crate::types::{
    Batch, ChangeKind, Derive, Evidence, Hunk, NewEdge, NewNode, NodeKind, Origin, Relation,
};
use crate::types::{CHANGE_KEY, How};
use hae_protocol::text::{hide_credentials, scrub};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the engine tells the core, in the core's own words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "observation", rename_all = "snake_case")]
pub enum Observation {
    SessionStarted {
        session: String,
        title: Option<String>,
        project_root: String,
        at: u64,
    },
    /// `prompt` is the raw `Op::UserInput` text **before** `@file` expansion (F12).
    TurnStarted {
        session: String,
        turn: u32,
        prompt: String,
        at: u64,
    },
    /// One `TraceRecord::Call`. `paths` and `changed` hold only paths the walk would accept
    /// (`ExtractConfig::accepts`, F10); the others are in `refused`, kept on the `Call` node's
    /// `extra` only and never made into `File` nodes.
    Call {
        session: String,
        turn: u32,
        step: u32,
        seq: u32,
        tool: String,
        class: String,
        paths: Vec<String>,
        changed: Vec<String>,
        refused: Vec<String>,
        programs: Vec<String>,
        command: Option<String>,
        exit: String,
        is_error: bool,
        at: u64,
        child: Option<String>,
    },
    Verdict {
        session: String,
        turn: u32,
        class: String,
        summary: String,
        at: u64,
    },
    /// `prompt` is the turn's raw prompt again (as in `TurnStarted`): the store replaces a node
    /// by key, so the `Turn` restated with the answer must carry the prompt too (KC3 amendment,
    /// approved by the coordinator; KC4's construction site fills it at KC6).
    TurnFinished {
        session: String,
        turn: u32,
        end: String,
        answer: String,
        at: u64,
        #[serde(default)]
        prompt: String,
    },
    MemoryChanged {
        memory_md: String,
        user_md: String,
        at: u64,
    },
    TitleChanged {
        session: String,
        title: String,
    },
    // Chats in the ontology (CHATS-IN-ONTOLOGY.md §3, §7; CH1 fixed the shapes; the bodies are
    // CH2's and, for `Note`, CH4's: until then [`observe`] makes nothing of them).
    /// One change of one file by one call (§3.3): `path` project-relative and walk-accepted,
    /// at most 64 hunks, `blob` the file's git blob id at the end of the turn when known.
    Change {
        session: String,
        turn: u32,
        seq: u32,
        path: String,
        kind: ChangeKind,
        hunks: Vec<Hunk>,
        blob: Option<String>,
        /// CH2 (`[A7]`): the file's size when `blob` was taken; a file under
        /// [`crate::prov::SMALL_FILE_BYTES`] is `carried` on its own path only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u64>,
        at: u64,
    },
    /// The commits a turn made (§3.4 `head`, `[A6]`): at most 50 ids.
    Head {
        session: String,
        turn: u32,
        made: Vec<String>,
        at: u64,
    },
    /// A call of an MCP server's tool: the configured server name only.
    Used {
        session: String,
        turn: u32,
        seq: u32,
        server: String,
        at: u64,
    },
    /// A page a `webfetch` read: host and path only, each segment scrubbed (`[A9]`).
    Page {
        session: String,
        turn: u32,
        seq: u32,
        host: String,
        path: String,
        at: u64,
    },
    /// A subagent the `task` call ran: its session, agent and task (80 characters, scrubbed).
    Child {
        session: String,
        turn: u32,
        seq: u32,
        child: String,
        agent: String,
        task: String,
        at: u64,
    },
    /// A note of the notes file (§7.1): `mem:note/<id>`, `records` its turn when it has one.
    Note {
        id: String,
        text: String,
        session: Option<String>,
        turn: Option<u32>,
        suggested_by: Option<String>,
        card: Option<String>,
        at: u64,
    },
}

/// Caps of §2.1 (characters).
pub const SESSION_LABEL_CHARS: usize = 100;
pub const TURN_LABEL_CHARS: usize = 120;
pub const TURN_TEXT_CHARS: usize = 300;
/// A note (CHATS-IN-ONTOLOGY.md §7.1): its text, its label (characters), its key's prefix and
/// the `source` of its rows.
pub const NOTE_CHARS: usize = 600;
pub const NOTE_LABEL_CHARS: usize = 60;
pub const NOTE_PREFIX: &str = "mem:note/";
pub const NOTE_SOURCE: &str = "person";
pub const CALL_LABEL_CHARS: usize = 120;
pub const CALL_TEXT_CHARS: usize = 256;
pub const VERDICT_TEXT_CHARS: usize = 300;
/// CHATS-IN-ONTOLOGY.md §3.1, §9.6 (CH2).
pub const MCP_LABEL_CHARS: usize = 60;
pub const PAGE_LABEL_CHARS: usize = 120;
pub const CHILD_TASK_CHARS: usize = 80;
/// Hunks kept per change; `produced` edges per chat (`COMMITS_MAX`, §9.6).
pub const HUNKS_MAX: usize = 64;
pub const COMMITS_MAX: usize = 50;
/// The `source` of every node and edge `observe` makes.
pub const SOURCE: &str = "engine";

/// Pure: an observation becomes a batch (§2.3): text through `hae_protocol::text::scrub`
/// with `secrets` and capped; `Call` with touched paths also carries a `Derive::About` for its
/// turn. The batch is sorted (`Batch::sort`).
///
/// - `SessionStarted`: `conv:.`, `ses:<id>` (label: the title, else the id), `conv:. contains ses`.
/// - `TurnStarted`: `turn:<id>/<n>` (label: prompt 120, text: prompt 300), `ses contains turn`,
///   `conv:. contains ses`; on turn 1 also the `Session` node labelled with the first prompt (100).
/// - `Call`: `call:<id>/<n>/<seq>` (label: tool and first path, text: the redacted command 256,
///   `extra`: `call_class`, `exit_text`, `step`, `is_error`, `child`, `refused`), `turn contains
///   call`, a `File` node and `call touches file` per accepted path, `call ran` the script or
///   `dep:program:<name>`, and `Derive::About`. `refused` paths are only in `extra` (F10).
/// - `Verdict`: `verdict:<id>/<n>` (label: the class, text: the summary 300), `turn contains`.
/// - `TurnFinished`: the `Turn` node restated: label the prompt (120), text the prompt (300) and
///   the answer (300), `extra.end`.
/// - `TitleChanged`: the `Session` node relabelled.
/// - `MemoryChanged`: empty; the engine re-reads the memory files with `extract_memory` (KC2),
///   whose keys and expiry this function cannot reproduce from the texts alone.
pub fn observe(o: &Observation, secrets: &[String]) -> Batch {
    observe_with(o, secrets, TURN_TEXT_CHARS)
}

/// [`observe`] with a turn's text in the form of CHATS-IN-ONTOLOGY.md §9.6: `turn_chars` per
/// side (300 is the short form, 0.3.0's; `knowledge.chats.turn_chars` the long one). Said text
/// (a session's label, a turn's label and text, a child's task, a page's path) is scrubbed, then
/// its credential shapes are hidden (`hide_credentials`, new at write in CH2), then capped.
///
/// CH2's bodies: `Change` is the call's `touches` edge to the file per hunk (evidence `path`,
/// `start`, `end`; `extra` the [`crate::types::CHANGE_KEY`], the blob and the size when known)
/// and a `Derive::Change`; `Head` a `produced` edge per made commit (`extra.how` `made`) and a
/// stub `Commit` node the history restates; `Used` `call ran mcp:<server>`; `Page` `call touches
/// web:<host><path>`; `Child` the child's `Session` node and `call contains` it.
pub fn observe_with(o: &Observation, secrets: &[String], turn_chars: usize) -> Batch {
    let mut b = Batch::default();
    let clean = |text: &str, max: usize| cap(&scrub(text, secrets), max);
    let said = |text: &str, max: usize| cap(&hide_credentials(&scrub(text, secrets)), max);
    let label =
        |text: &str, max: usize| cap(&one_line(&hide_credentials(&scrub(text, secrets))), max);
    // A session's label is cut on a word boundary (A-K7).
    let session_label = |text: &str| {
        cap_words(
            &one_line(&hide_credentials(&scrub(text, secrets))),
            SESSION_LABEL_CHARS,
        )
    };
    match o {
        Observation::SessionStarted {
            session, title, at, ..
        } => {
            let title = title.as_deref().filter(|t| !t.trim().is_empty());
            b.nodes.push(conversations(*at));
            b.nodes.push(session_node(
                session,
                &session_label(title.unwrap_or(session)),
                *at,
            ));
            b.edges.push(edge(
                "conv:.",
                &format!("ses:{session}"),
                Relation::Contains,
                ev_session(session),
                *at,
            ));
        }
        Observation::TurnStarted {
            session,
            turn,
            prompt,
            at,
        } => {
            b.nodes.push(conversations(*at));
            if *turn == 1 {
                b.nodes
                    .push(session_node(session, &session_label(prompt), *at));
            }
            b.nodes.push(turn_node(
                session,
                *turn,
                &label(prompt, TURN_LABEL_CHARS),
                said(prompt, turn_chars),
                json!({}),
                *at,
            ));
            b.edges.push(edge(
                "conv:.",
                &format!("ses:{session}"),
                Relation::Contains,
                ev_session(session),
                *at,
            ));
            b.edges.push(edge(
                &format!("ses:{session}"),
                &format!("turn:{session}/{turn}"),
                Relation::Contains,
                ev_turn(session, *turn),
                *at,
            ));
        }
        Observation::Call {
            session,
            turn,
            step,
            seq,
            tool,
            class,
            paths,
            changed,
            refused,
            programs,
            command,
            exit,
            is_error,
            at,
            child,
        } => {
            let key = format!("call:{session}/{turn}/{seq}");
            let mut touched: Vec<String> = paths.iter().chain(changed).cloned().collect();
            touched.sort();
            touched.dedup();
            let first = paths.first().or(changed.first());
            let mut extra = json!({
                "call_class": class,
                "exit_text": exit,
                "step": step,
                "is_error": is_error,
            });
            if let Some(child) = child {
                extra["child"] = json!(child);
            }
            if !refused.is_empty() {
                // Kept as `scrub`bed text only, never as nodes (F10).
                let refused: Vec<String> = refused.iter().map(|p| scrub(p, secrets)).collect();
                extra["refused"] = json!(refused);
            }
            b.nodes.push(NewNode {
                key: key.clone(),
                kind: NodeKind::Call,
                label: label(
                    &first.map_or_else(|| tool.clone(), |p| format!("{tool} {p}")),
                    CALL_LABEL_CHARS,
                ),
                // CH2 (§9.1): a command can hold a token a person typed; hidden at write too.
                text: command
                    .as_deref()
                    .map_or_else(String::new, |c| said(c, CALL_TEXT_CHARS)),
                extra,
                ..det_node(NodeKind::Call, ev_turn(session, *turn), *at)
            });
            b.edges.push(edge(
                &format!("turn:{session}/{turn}"),
                &key,
                Relation::Contains,
                ev_turn(session, *turn),
                *at,
            ));
            for path in &touched {
                b.nodes.push(file_node(path, *at));
                b.edges.push(edge(
                    &key,
                    &format!("file:{path}"),
                    Relation::Touches,
                    ev_turn(session, *turn),
                    *at,
                ));
            }
            for program in programs {
                let script = touched
                    .iter()
                    .find(|p| p.rsplit('/').next() == Some(program.as_str()));
                let dst = match script {
                    Some(path) => format!("file:{path}"),
                    None if is_program_name(program) => {
                        let key = format!("dep:program:{program}");
                        b.nodes.push(NewNode {
                            key: key.clone(),
                            label: program.clone(),
                            extra: json!({"ecosystem": "program"}),
                            ..det_node(NodeKind::Dependency, Evidence::default(), *at)
                        });
                        key
                    }
                    None => continue,
                };
                b.edges.push(edge(
                    &key,
                    &dst,
                    Relation::Ran,
                    ev_turn(session, *turn),
                    *at,
                ));
            }
            if !touched.is_empty() {
                b.derive.push(Derive::About {
                    session: session.clone(),
                    turn: *turn,
                    paths: touched,
                });
            }
        }
        Observation::Verdict {
            session,
            turn,
            class,
            summary,
            at,
        } => {
            let key = format!("verdict:{session}/{turn}");
            b.nodes.push(NewNode {
                key: key.clone(),
                label: label(class, TURN_LABEL_CHARS),
                text: clean(summary, VERDICT_TEXT_CHARS),
                extra: json!({"class": class}),
                ..det_node(NodeKind::Verdict, ev_turn(session, *turn), *at)
            });
            b.edges.push(edge(
                &format!("turn:{session}/{turn}"),
                &key,
                Relation::Contains,
                ev_turn(session, *turn),
                *at,
            ));
        }
        Observation::TurnFinished {
            session,
            turn,
            end,
            answer,
            at,
            prompt,
        } => {
            // Prompt + answer, 300 each in the short form (§2.1); the label stays the prompt's.
            let text = [said(prompt, turn_chars), said(answer, turn_chars)]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            b.nodes.push(turn_node(
                session,
                *turn,
                &label(prompt, TURN_LABEL_CHARS),
                text,
                json!({"end": end}),
                *at,
            ));
        }
        Observation::MemoryChanged { .. } => {}
        Observation::Change {
            session,
            turn,
            seq,
            path,
            kind,
            hunks,
            blob,
            bytes,
            at,
        } => {
            let call = format!("call:{session}/{turn}/{seq}");
            let mut extra = json!({ CHANGE_KEY: kind.as_str() });
            if let Some(blob) = blob {
                extra[crate::prov::BLOB_KEY] = json!(blob);
            }
            if let Some(bytes) = bytes {
                extra[crate::prov::BYTES_KEY] = json!(bytes);
            }
            b.nodes.push(file_node(path, *at));
            let lines = |start: Option<u32>, end: Option<u32>| Evidence {
                path: Some(path.clone()),
                start,
                end,
                ..ev_turn(session, *turn)
            };
            let kept: Vec<&Hunk> = hunks.iter().take(HUNKS_MAX).collect();
            let evidence: Vec<Evidence> = match kept.is_empty() {
                true => vec![lines(None, None)],
                false => (kept.iter())
                    .map(|h| lines(Some(h.start), Some(h.end)))
                    .collect(),
            };
            for ev in evidence {
                let mut e = edge(&call, &format!("file:{path}"), Relation::Touches, ev, *at);
                e.extra = extra.clone();
                b.edges.push(e);
            }
            b.derive.push(Derive::Change {
                session: session.clone(),
                turn: *turn,
                seq: *seq,
                path: path.clone(),
                hunks: (kept.iter())
                    .filter(|h| h.lines > 0)
                    .map(|h| (h.start, h.end))
                    .collect(),
            });
        }
        Observation::Head {
            session,
            turn,
            made,
            at,
        } => {
            for sha in made.iter().filter(|s| is_sha(s)).take(COMMITS_MAX) {
                let key = format!("commit:{sha}");
                b.nodes.push(NewNode {
                    key: key.clone(),
                    label: sha.chars().take(12).collect(),
                    ..det_node(
                        NodeKind::Commit,
                        Evidence {
                            commit: Some(sha.clone()),
                            ..Evidence::default()
                        },
                        *at,
                    )
                });
                let mut e = edge(
                    &format!("ses:{session}"),
                    &key,
                    Relation::Produced,
                    ev_session(session),
                    *at,
                );
                e.extra = json!({"how": How::Made.as_str(), "turn": turn});
                e.trust = How::Made.trust();
                b.edges.push(e);
            }
        }
        Observation::Used {
            session,
            turn,
            seq,
            server,
            at,
        } => {
            let name = label(server, MCP_LABEL_CHARS);
            if !name.is_empty() {
                let key = format!("mcp:{name}");
                b.nodes.push(NewNode {
                    key: key.clone(),
                    label: name,
                    ..det_node(NodeKind::McpServer, Evidence::default(), *at)
                });
                b.edges.push(edge(
                    &format!("call:{session}/{turn}/{seq}"),
                    &key,
                    Relation::Ran,
                    ev_turn(session, *turn),
                    *at,
                ));
            }
        }
        Observation::Page {
            session,
            turn,
            seq,
            host,
            path,
            at,
        } => {
            let host = one_line(&hide_credentials(&scrub(host, secrets)));
            let path = hide_segments(path, secrets);
            if !host.is_empty() && !host.contains('/') {
                let key = format!("web:{host}{path}");
                b.nodes.push(NewNode {
                    key: key.clone(),
                    label: cap(&format!("{host}{path}"), PAGE_LABEL_CHARS),
                    ..det_node(NodeKind::WebPage, Evidence::default(), *at)
                });
                b.edges.push(edge(
                    &format!("call:{session}/{turn}/{seq}"),
                    &key,
                    Relation::Touches,
                    ev_turn(session, *turn),
                    *at,
                ));
            }
        }
        Observation::Child {
            session,
            turn,
            seq,
            child,
            agent,
            task,
            at,
        } => {
            let call = format!("call:{session}/{turn}/{seq}");
            let task = cap(&one_line(&said(task, usize::MAX)), CHILD_TASK_CHARS);
            let agent = label(agent, 40);
            let mut node = session_node(
                child,
                &cap(&format!("{agent}: {task}"), SESSION_LABEL_CHARS),
                *at,
            );
            node.extra = json!({"parent_call": call});
            b.nodes.push(node);
            b.edges.push(edge(
                &call,
                &format!("ses:{child}"),
                Relation::Contains,
                ev_turn(session, *turn),
                *at,
            ));
        }
        // CH4 (§7.1): the person's note, `confirmed`, `records` its turn, `links` its card. Its
        // text was scrubbed and hidden before the notes file was written; again here, since a
        // rebuild reads that file back.
        Observation::Note {
            id,
            text,
            session,
            turn,
            suggested_by,
            card,
            at,
        } => {
            let key = format!("{NOTE_PREFIX}{id}");
            let text = cap(&hide_credentials(&scrub(text, secrets)), NOTE_CHARS);
            let evidence = match (session, turn) {
                (Some(s), Some(t)) => ev_turn(s, *t),
                (Some(s), None) => ev_session(s),
                _ => Evidence::default(),
            };
            let mut extra = json!({"note": true});
            if let Some(by) = suggested_by {
                extra["suggested_by"] = json!(by);
            }
            let user = |mut e: NewEdge| {
                e.origin = Origin::User;
                e.source = NOTE_SOURCE.into();
                e.trust = crate::Trust::Confirmed;
                e
            };
            b.nodes.push(NewNode {
                key: key.clone(),
                label: cap(&one_line(&text), NOTE_LABEL_CHARS),
                text,
                origin: Origin::User,
                source: NOTE_SOURCE.into(),
                trust: crate::Trust::Confirmed,
                extra,
                ..det_node(NodeKind::MemoryEntry, evidence.clone(), *at)
            });
            if let (Some(s), Some(t)) = (session, turn) {
                let dst = format!("turn:{s}/{t}");
                b.edges.push(user(edge(
                    &key,
                    &dst,
                    Relation::Records,
                    evidence.clone(),
                    *at,
                )));
            }
            if let Some(card) = card {
                b.edges
                    .push(user(edge(&key, card, Relation::Links, evidence, *at)));
            }
        }
        Observation::TitleChanged { session, title } => {
            if !title.trim().is_empty() {
                b.nodes
                    .push(session_node(session, &session_label(title), 0));
            }
        }
    }
    // An empty batch stays empty (`Batch::is_empty`).
    b.session = match o {
        _ if b.is_empty() => None,
        Observation::SessionStarted { session, .. }
        | Observation::TurnStarted { session, .. }
        | Observation::Call { session, .. }
        | Observation::Verdict { session, .. }
        | Observation::TurnFinished { session, .. }
        | Observation::TitleChanged { session, .. }
        | Observation::Change { session, .. }
        | Observation::Head { session, .. }
        | Observation::Used { session, .. }
        | Observation::Page { session, .. }
        | Observation::Child { session, .. } => Some(session.clone()),
        Observation::Note { session, .. } => session.clone(),
        Observation::MemoryChanged { .. } => None,
    };
    dedup(&mut b);
    b.sort();
    b
}

/// [`cap`] on a word boundary: the words that fit in `max - 1` characters, then `…` (a single
/// word longer than that is cut inside).
pub(crate) fn cap_words(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    let next_is_space = text
        .chars()
        .nth(cut.chars().count())
        .is_some_and(char::is_whitespace);
    let words = match cut.rfind(char::is_whitespace) {
        _ if next_is_space => cut.trim_end(),
        Some(i) if i > 0 => cut[..i].trim_end(),
        _ => cut.as_str(),
    };
    format!("{words}…")
}

/// The first `max` characters of `text`, ending in `…` when cut.
pub(crate) fn cap(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Whitespace runs (newlines included) collapsed to one space, trimmed.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Nodes by key and edges by identity, first one kept (a call can name a path twice).
pub(crate) fn dedup(b: &mut Batch) {
    let mut keys = std::collections::HashSet::new();
    b.nodes.retain(|n| keys.insert(n.key.clone()));
    let mut ids = std::collections::HashSet::new();
    b.edges.retain(|e| {
        ids.insert((
            e.src_key.clone(),
            e.dst_key.clone(),
            e.relation,
            e.evidence.identity(),
        ))
    });
}

/// `[A9]` A page's path with each `/` segment scrubbed and its credential shapes hidden: a
/// segment that changes becomes `***` whole (a share link's or a signed path's token).
pub fn hide_segments(path: &str, secrets: &[String]) -> String {
    (path.split('/'))
        .map(|seg| {
            let clean = one_line(&hide_credentials(&scrub(seg, secrets)));
            if clean == seg {
                clean
            } else {
                "***".to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// A full commit id (40 or 64 hex).
fn is_sha(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// A program name worth a node: a plain word (no `<unparsed>`, no path, no shell syntax).
fn is_program_name(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 64
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))
}

fn det_node(kind: NodeKind, evidence: Evidence, at: u64) -> NewNode {
    NewNode {
        key: String::new(),
        kind,
        label: String::new(),
        text: String::new(),
        origin: Origin::Det,
        source: SOURCE.into(),
        confidence: 1.0,
        evidence,
        valid_from: at,
        extra: Value::Object(Default::default()),
        trust: crate::Trust::Structural,
        author: None,
        packet: None,
    }
}

fn conversations(at: u64) -> NewNode {
    NewNode {
        key: "conv:.".into(),
        label: "Conversations".into(),
        ..det_node(NodeKind::Conversations, Evidence::default(), at)
    }
}

fn session_node(session: &str, label: &str, at: u64) -> NewNode {
    NewNode {
        key: format!("ses:{session}"),
        label: label.to_owned(),
        ..det_node(NodeKind::Session, ev_session(session), at)
    }
}

fn turn_node(
    session: &str,
    turn: u32,
    label: &str,
    text: String,
    extra: Value,
    at: u64,
) -> NewNode {
    NewNode {
        key: format!("turn:{session}/{turn}"),
        label: label.to_owned(),
        text,
        extra,
        ..det_node(NodeKind::Turn, ev_turn(session, turn), at)
    }
}

/// A `File` node as the walk would make it (label: the file name, evidence: the path).
fn file_node(path: &str, at: u64) -> NewNode {
    NewNode {
        key: format!("file:{path}"),
        label: path.rsplit('/').next().unwrap_or(path).to_owned(),
        ..det_node(
            NodeKind::File,
            Evidence {
                path: Some(path.to_owned()),
                ..Evidence::default()
            },
            at,
        )
    }
}

fn edge(src: &str, dst: &str, relation: Relation, evidence: Evidence, at: u64) -> NewEdge {
    NewEdge {
        src_key: src.to_owned(),
        dst_key: dst.to_owned(),
        relation,
        origin: Origin::Det,
        source: SOURCE.into(),
        confidence: 1.0,
        evidence,
        valid_from: at,
        trust: crate::Trust::Structural,
        author: None,
        packet: None,
        extra: serde_json::json!({}),
    }
}

fn ev_session(session: &str) -> Evidence {
    Evidence {
        session: Some(session.to_owned()),
        ..Evidence::default()
    }
}

fn ev_turn(session: &str, turn: u32) -> Evidence {
    Evidence {
        turn: Some(turn),
        ..ev_session(session)
    }
}
