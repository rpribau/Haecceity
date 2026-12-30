//! A slot's snapshot state (WIRE-V1 §5, §5.1): folded from every notice the slot numbers, so a
//! client that gets [`State::snapshot`] and then the notices after its `seq` draws what a client
//! that saw every notice draws.

use std::collections::{BTreeMap, HashMap, VecDeque};

use hae_protocol::wire::{
    McpOffer, Moved, PromptEcho, SeqEvent, Settings, Snapshot, UsageSnapshot,
};
use hae_protocol::{
    AgentEvent, McpStatus, Message, PermissionMode, PermissionReply, PermissionRequest,
    QueueChange, Todo, TrustEntry, Verdict,
};

use crate::slots::Notice;

/// The session file as the host reads it at an idle point.
pub(crate) type Reload<'a> = &'a dyn Fn(&str) -> Option<hae_core::Session>;

#[derive(Debug)]
pub(crate) struct State {
    pub(crate) seq: u64,
    pub(crate) session_id: String,
    pub(crate) title: Option<String>,
    /// PG2: the title a person gave the chat since it was loaded (empty: none). The engine says nothing
    /// when it takes one, and while a turn runs it takes it only after, so its file is behind.
    pub(crate) renamed: Option<String>,
    pub(crate) settings: Option<Settings>,
    pub(crate) mode: PermissionMode,
    pub(crate) busy: bool,
    pub(crate) history: Vec<Message>,
    /// SIDEBAR.md §4: where the chat came from, as its file says.
    pub(crate) moved: Option<Moved>,
    pub(crate) turn: Vec<SeqEvent>,
    /// Open asks, oldest first.
    pub(crate) pending: Vec<PermissionRequest>,
    /// Asks answered or dropped: request id → the reply that won (`None`: the turn ended first).
    pub(crate) resolved: HashMap<String, Option<PermissionReply>>,
    pub(crate) trust: Vec<TrustEntry>,
    /// +1 per `TrustState`: a `trust/list` older than the current version shows a stale view.
    pub(crate) trust_version: u64,
    pub(crate) mcp: BTreeMap<String, McpStatus>,
    pub(crate) offers: BTreeMap<String, McpOffer>,
    pub(crate) todos: Vec<Todo>,
    pub(crate) usage: Option<UsageSnapshot>,
    pub(crate) verdict: Option<Verdict>,
    /// Prompts accepted since the last idle point: the running one (`started`) and the queued.
    pub(crate) prompts: Vec<(PromptEcho, bool)>,
    /// `seq` of the steers sent while a turn ran and not taken yet: the engine runs them before the
    /// queued prompts, in this turn (`Steered`) or as the next (`TurnStarted`).
    steers: VecDeque<u64>,
}

impl State {
    pub(crate) fn new(session_id: String, mode: PermissionMode, history: Vec<Message>) -> Self {
        Self {
            seq: 0,
            session_id,
            title: None,
            renamed: None,
            settings: None,
            mode,
            busy: false,
            history,
            moved: None,
            turn: Vec::new(),
            pending: Vec::new(),
            resolved: HashMap::new(),
            trust: Vec::new(),
            trust_version: 0,
            mcp: BTreeMap::new(),
            offers: BTreeMap::new(),
            todos: Vec::new(),
            usage: None,
            verdict: None,
            prompts: Vec::new(),
            steers: VecDeque::new(),
        }
    }

    /// Folds `notice` (numbered already) into the state.
    pub(crate) fn apply(&mut self, notice: &Notice, reload: Reload<'_>) {
        self.seq = notice.seq();
        let (seq, event) = match notice {
            Notice::Prompt {
                seq, text, steer, ..
            } => {
                if *steer && self.busy {
                    self.steers.push_back(*seq);
                }
                self.prompts.push((
                    PromptEcho {
                        seq: *seq,
                        text: text.clone(),
                    },
                    false,
                ));
                return;
            }
            Notice::QueueChanged {
                prompt,
                change,
                text,
                ..
            } => {
                match change {
                    QueueChange::Withdrawn => self.prompts.retain(|(p, _)| p.seq != *prompt),
                    QueueChange::Edited => {
                        let row = self.prompts.iter_mut().find(|(p, _)| p.seq == *prompt);
                        if let (Some((p, _)), Some(text)) = (row, text) {
                            p.text.clone_from(text);
                        }
                    }
                    QueueChange::Started => {}
                }
                return;
            }
            Notice::Event { seq, event } => (*seq, event),
        };
        match event {
            AgentEvent::SessionStarted {
                session_id,
                agent,
                model,
                thinking,
                reasoning_budget,
                ..
            } => {
                self.session_id.clone_from(session_id);
                self.settings = Some(Settings {
                    agent: agent.clone(),
                    model: model.clone(),
                    thinking: *thinking,
                    reasoning_budget: *reasoning_budget,
                });
            }
            AgentEvent::SettingsChanged {
                agent,
                model,
                thinking,
                reasoning_budget,
            } => {
                self.settings = Some(Settings {
                    agent: agent.clone(),
                    model: model.clone(),
                    thinking: *thinking,
                    reasoning_budget: *reasoning_budget,
                });
            }
            AgentEvent::ModeChanged { mode } => self.mode = *mode,
            AgentEvent::TurnStarted => {
                self.busy = true;
                self.start_prompt();
            }
            // The cut step's asks are gone with it; one of a subagent's too.
            AgentEvent::Steered { .. } => {
                self.drop_asks();
                self.start_prompt();
            }
            AgentEvent::PermissionRequested { request } => self.pending.push(request.clone()),
            AgentEvent::PermissionResolved { request_id, reply } => {
                self.pending.retain(|r| r.id != *request_id);
                self.resolved
                    .insert(request_id.clone(), Some(reply.clone()));
            }
            AgentEvent::Subagent { event, .. } => {
                // A child's ask is answered in this slot too (WIRE §5: any session_id).
                match event.as_ref() {
                    AgentEvent::PermissionRequested { request } => {
                        self.pending.push(request.clone())
                    }
                    AgentEvent::PermissionResolved { request_id, reply } => {
                        self.pending.retain(|r| r.id != *request_id);
                        self.resolved
                            .insert(request_id.clone(), Some(reply.clone()));
                    }
                    _ => {}
                }
            }
            AgentEvent::TrustState { items } => {
                self.trust.clone_from(items);
                self.trust_version += 1;
            }
            AgentEvent::McpStatusChanged { server, status } => {
                self.mcp.insert(server.clone(), status.clone());
            }
            AgentEvent::McpOffers {
                server,
                prompts,
                resources,
            } => {
                if prompts.is_empty() && *resources == 0 {
                    self.offers.remove(server);
                } else {
                    let offer = McpOffer {
                        prompts: prompts.clone(),
                        resources: *resources,
                    };
                    self.offers.insert(server.clone(), offer);
                }
            }
            AgentEvent::TodosUpdated { todos } => self.todos.clone_from(todos),
            AgentEvent::UsageUpdated {
                usage,
                context_window,
            } => {
                self.usage = Some(UsageSnapshot {
                    usage: *usage,
                    context_window: *context_window,
                });
            }
            AgentEvent::TurnVerdict { verdict } => self.verdict = Some(verdict.clone()),
            _ => {}
        }
        match event {
            AgentEvent::TurnFinished { .. } => {
                self.busy = false;
                self.drop_asks();
                self.prompts.retain(|(_, started)| !*started);
                self.idle(seq, reload);
            }
            AgentEvent::SessionLoaded {
                session_id,
                title,
                messages,
                ..
            } => {
                self.session_id.clone_from(session_id);
                self.title.clone_from(title);
                self.renamed = None;
                self.history.clone_from(messages);
                self.moved = reload(session_id).and_then(|s| s.moved);
                self.turn.clear();
                self.pending.clear();
                self.prompts.retain(|(_, started)| !*started);
                self.todos.clear();
                self.usage = None;
                self.verdict = None;
            }
            AgentEvent::CompactionFinished if !self.busy => self.idle(seq, reload),
            // Part of the open (or of a switch's idle point); `settings` carries it (WIRE §11.1:
            // the snapshot at seq 1 has an empty `turn`).
            AgentEvent::SessionStarted { .. } => {}
            _ => self.push_turn(seq, event),
        }
    }

    /// The prompt the engine takes now: the oldest steer it still holds, else the oldest queued.
    fn start_prompt(&mut self) {
        let steer = self.steers.pop_front();
        let next = |(p, started): &&mut (PromptEcho, bool)| match steer {
            Some(seq) => p.seq == seq,
            None => !*started,
        };
        if let Some((_, started)) = self.prompts.iter_mut().find(next) {
            *started = true;
        }
    }

    /// Every open ask ended with no answer.
    fn drop_asks(&mut self) {
        for request in self.pending.drain(..) {
            self.resolved.entry(request.id).or_insert(None);
        }
    }

    /// A person gave the chat this title.
    pub(crate) fn rename(&mut self, title: &str) {
        self.renamed = Some(title.trim().to_owned());
        self.title = self.title_over(None);
    }

    /// The title the chat has or will have, over the one in its file.
    pub(crate) fn title_over(&self, saved: Option<String>) -> Option<String> {
        match &self.renamed {
            Some(title) => (!title.is_empty()).then(|| title.clone()),
            None => saved,
        }
    }

    /// An idle point (WIRE §5.1): the session file becomes `history`, `turn` starts empty.
    fn idle(&mut self, _seq: u64, reload: Reload<'_>) {
        if let Some(saved) = reload(&self.session_id) {
            self.history = saved.messages;
            self.moved = saved.moved;
            self.title = self.title_over(saved.title);
        }
        self.turn.clear();
    }

    /// Appends to `turn`, merging a delta into the one before it (same kind, same child).
    fn push_turn(&mut self, seq: u64, event: &AgentEvent) {
        if let Some(last) = self.turn.last_mut()
            && merge(&mut last.event, event)
        {
            last.seq = seq;
            return;
        }
        self.turn.push(SeqEvent {
            seq,
            event: event.clone(),
        });
    }

    /// The snapshot of `slot`.
    pub(crate) fn snapshot(&self, slot: &str, auto: bool) -> Snapshot {
        Snapshot {
            seq: self.seq,
            slot: slot.to_owned(),
            session_id: self.session_id.clone(),
            title: self.title.clone(),
            protocol: hae_protocol::PROTOCOL_VERSION,
            settings: self.settings.clone().unwrap_or(Settings {
                agent: String::new(),
                model: String::new(),
                thinking: false,
                reasoning_budget: None,
            }),
            mode: self.mode,
            busy: self.busy,
            auto,
            history: self.history.clone(),
            turn: self.turn.clone(),
            pending: self.pending.clone(),
            trust: self.trust.clone(),
            mcp: self.mcp.clone(),
            todos: self.todos.clone(),
            usage: self.usage,
            verdict: self.verdict.clone(),
            prompts: self.prompts.iter().map(|(p, _)| p.clone()).collect(),
            offers: self.offers.clone(),
            // The person may have gone back to before the move: its line then ends the chat.
            moved: self.moved.clone().map(|m| Moved {
                after: m.after.min(self.history.len() as u32),
                ..m
            }),
        }
    }
}

/// `into` absorbs `next` when both are text deltas, both reasoning deltas, or both wrap one of
/// those for the same child (a batch has several under one call).
fn merge(into: &mut AgentEvent, next: &AgentEvent) -> bool {
    match (into, next) {
        (AgentEvent::TextDelta { text }, AgentEvent::TextDelta { text: more })
        | (AgentEvent::ReasoningDelta { text }, AgentEvent::ReasoningDelta { text: more }) => {
            text.push_str(more);
            true
        }
        (
            AgentEvent::Subagent {
                parent_call_id,
                session_id,
                event,
                ..
            },
            AgentEvent::Subagent {
                parent_call_id: next_parent,
                session_id: next_session,
                event: next_event,
                ..
            },
        ) if parent_call_id == next_parent && session_id == next_session => {
            merge(event, next_event)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(seq: u64, event: AgentEvent) -> Notice {
        Notice::Event { seq, event }
    }

    fn request(id: &str) -> PermissionRequest {
        PermissionRequest {
            id: id.into(),
            session_id: "s".into(),
            tool_call_id: None,
            permission: "bash".into(),
            patterns: vec!["ls".into()],
            always: vec![],
            metadata: serde_json::Value::Null,
            child: None,
        }
    }

    #[test]
    fn deltas_merge_pending_clears_and_idle_reloads() {
        let file = vec![Message::user("hi")];
        let reload = |_: &str| {
            Some(hae_core::Session {
                messages: file.clone(),
                title: Some("t".to_owned()),
                ..Default::default()
            })
        };
        let mut s = State::new("s".into(), PermissionMode::Manual, Vec::new());
        let text = |t: &str| AgentEvent::TextDelta { text: t.into() };
        s.apply(&ev(1, AgentEvent::TurnStarted), &reload);
        s.apply(&ev(2, text("a")), &reload);
        s.apply(&ev(3, text("b")), &reload);
        s.apply(
            &ev(
                4,
                AgentEvent::PermissionRequested {
                    request: request("p1"),
                },
            ),
            &reload,
        );
        assert_eq!(s.turn.len(), 3);
        assert_eq!(
            s.turn[1].seq, 3,
            "a merged event carries the seq of its last part"
        );
        assert!(matches!(&s.turn[1].event, AgentEvent::TextDelta { text } if text == "ab"));
        assert_eq!(s.pending.len(), 1);
        assert!(s.busy);
        s.apply(
            &ev(
                5,
                AgentEvent::TurnFinished {
                    reason: hae_protocol::TurnEnd::Completed,
                },
            ),
            &reload,
        );
        assert!(!s.busy && s.pending.is_empty() && s.turn.is_empty());
        assert_eq!(s.resolved.get("p1"), Some(&None));
        assert_eq!(s.history, file);
        assert_eq!(s.title.as_deref(), Some("t"));
        assert_eq!(s.snapshot("s1", false).seq, 5);
    }

    /// SUBAGENTS SA4 (§6.4): a batch has several children under one call.
    #[test]
    fn deltas_of_two_children_of_one_call_are_not_merged() {
        let reload = |_: &str| None;
        let mut s = State::new("s".into(), PermissionMode::Manual, Vec::new());
        let delta = |seq, session: &str, text: &str| {
            let event = Box::new(AgentEvent::TextDelta { text: text.into() });
            ev(
                seq,
                AgentEvent::Subagent {
                    parent_call_id: "t".into(),
                    session_id: session.into(),
                    agent: "explore".into(),
                    start: None,
                    event,
                },
            )
        };
        for (seq, session, text) in [(1, "a", "x"), (2, "a", "y"), (3, "b", "z"), (4, "a", "w")] {
            s.apply(&delta(seq, session, text), &reload);
        }
        let turn: Vec<(u64, &str, &str)> = (s.turn.iter())
            .map(|e| match &e.event {
                AgentEvent::Subagent {
                    session_id, event, ..
                } => match event.as_ref() {
                    AgentEvent::TextDelta { text } => (e.seq, session_id.as_str(), text.as_str()),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(turn, [(2, "a", "xy"), (3, "b", "z"), (4, "a", "w")]);
    }

    /// `[A16]`: the engine takes a steer before the queued prompts: `Steered` in this turn, or
    /// `TurnStarted` where it came too late.
    #[test]
    fn a_steer_starts_before_the_queued_prompts_and_closes_the_asks() {
        let reload = |_: &str| None;
        for steered in [true, false] {
            let mut s = State::new("s".into(), PermissionMode::Manual, Vec::new());
            let prompt = |seq, text: &str, steer| Notice::Prompt {
                seq,
                text: text.into(),
                queued: false,
                steer,
                attachments: Vec::new(),
            };
            let finished = AgentEvent::TurnFinished {
                reason: hae_protocol::TurnEnd::Completed,
            };
            let request = request("p1");
            s.apply(&prompt(1, "one", false), &reload);
            s.apply(&ev(2, AgentEvent::TurnStarted), &reload);
            s.apply(&ev(3, AgentEvent::PermissionRequested { request }), &reload);
            s.apply(&prompt(4, "queued", false), &reload);
            s.apply(&prompt(5, "steer", true), &reload);
            if steered {
                let event = AgentEvent::Steered {
                    text: "steer".into(),
                    cancelled: 1,
                };
                s.apply(&ev(6, event), &reload);
                assert!(s.busy && s.pending.is_empty());
                assert_eq!(s.resolved.get("p1"), Some(&None));
            } else {
                s.apply(&ev(6, finished.clone()), &reload);
                s.apply(&ev(7, AgentEvent::TurnStarted), &reload);
            }
            s.apply(&ev(8, finished), &reload);
            let left: Vec<&str> = s.prompts.iter().map(|(p, _)| p.text.as_str()).collect();
            assert_eq!(left, ["queued"], "steered: {steered}");
        }
    }

    /// 0.3.2 B0: a tab that attaches after the idle point still knows a server's prompts.
    #[test]
    fn a_late_tab_gets_what_each_server_offers_now() {
        let reload = |_: &str| None;
        let mut s = State::new("s".into(), PermissionMode::Manual, Vec::new());
        let offers = |names: &[&str], resources| AgentEvent::McpOffers {
            server: "linear".into(),
            prompts: (names.iter())
                .map(|n| hae_protocol::McpPrompt {
                    name: (*n).into(),
                    summary: String::new(),
                    args: Vec::new(),
                })
                .collect(),
            resources,
        };
        s.apply(&ev(1, offers(&["old", "triage"], 0)), &reload);
        s.apply(&ev(2, offers(&["triage"], 3)), &reload);
        let offer = &s.snapshot("s1", false).offers["linear"];
        assert_eq!((offer.prompts.len(), offer.resources), (1, 3));
        s.apply(&ev(3, offers(&[], 0)), &reload);
        assert!(s.snapshot("s1", false).offers.is_empty());
    }

    #[test]
    fn prompts_run_in_order_and_leave_at_the_idle_point() {
        let reload = |_: &str| None;
        let mut s = State::new("s".into(), PermissionMode::Manual, Vec::new());
        let prompt = |seq, text: &str| Notice::Prompt {
            seq,
            text: text.into(),
            queued: false,
            steer: false,
            attachments: Vec::new(),
        };
        s.apply(&prompt(1, "one"), &reload);
        s.apply(&ev(2, AgentEvent::TurnStarted), &reload);
        s.apply(&prompt(3, "two"), &reload);
        assert_eq!(
            s.prompts
                .iter()
                .map(|(p, started)| (p.text.as_str(), *started))
                .collect::<Vec<_>>(),
            [("one", true), ("two", false)]
        );
        s.apply(
            &ev(
                4,
                AgentEvent::TurnFinished {
                    reason: hae_protocol::TurnEnd::Completed,
                },
            ),
            &reload,
        );
        assert_eq!(
            s.snapshot("s1", false).prompts.len(),
            1,
            "the queued one stays"
        );
    }
}
