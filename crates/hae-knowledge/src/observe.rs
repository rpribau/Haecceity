//! Engine → store input (§2.3, §5.3). Owner: KC3. `Observation` is the contract (FROZEN SHAPE during
//! the wave); KC4 builds observations from `AgentEvent`, `Op::UserInput` and `TraceRecord`; KC3
//! writes [`observe`].

use crate::types::{Batch, Derive, Evidence, NewEdge, NewNode, NodeKind, Origin, Relation};
use hae_protocol::text::scrub;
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
}

/// Caps of §2.1 (characters).
pub const SESSION_LABEL_CHARS: usize = 100;
pub const TURN_LABEL_CHARS: usize = 120;
pub const TURN_TEXT_CHARS: usize = 300;
pub const CALL_LABEL_CHARS: usize = 120;
pub const CALL_TEXT_CHARS: usize = 256;
pub const VERDICT_TEXT_CHARS: usize = 300;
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
    let mut b = Batch::default();
    let clean = |text: &str, max: usize| cap(&scrub(text, secrets), max);
    let label = |text: &str, max: usize| cap(&one_line(&scrub(text, secrets)), max);
    // A session's label is cut on a word boundary (A-K7).
    let session_label =
        |text: &str| cap_words(&one_line(&scrub(text, secrets)), SESSION_LABEL_CHARS);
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
                clean(prompt, TURN_TEXT_CHARS),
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
                text: command
                    .as_deref()
                    .map_or_else(String::new, |c| clean(c, CALL_TEXT_CHARS)),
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
            // Prompt 300 + answer 300 (§2.1); the label stays the prompt's.
            let text = [
                clean(prompt, TURN_TEXT_CHARS),
                clean(answer, TURN_TEXT_CHARS),
            ]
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
        | Observation::TitleChanged { session, .. } => Some(session.clone()),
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
