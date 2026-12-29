//! The engine's part of going back in a chat (docs/design/REWIND.md §5.5, §6): the order of the
//! steps, `/redo`, and what a chat needs when it is opened after a crash. The synced save of the
//! cut session is the point of no return (`[R4]`): before it the chat is whole and nothing of it is
//! touched; every step after it takes away "everything from the cut on" and gives the same twice.

use hae_protocol::{Attached, Draft, RewindWhat, WentBack};

use super::*;
use crate::chat_prov::Journal;
use crate::checkpoints::{Redo, RedoState, Told, hash_message};
use crate::commands::rewind::{self as words, Ask, Back};
use crate::commands::{retry, task};
use crate::rewind::files::{self, Files, Place};
use crate::rewind::{self, Facts};

/// What an engine knows of going back in its chat.
#[derive(Default)]
pub(super) struct Going {
    /// A going-back to before this turn stopped before the chat was cut: the chat takes no message
    /// until the person chooses, since the next turn would drop the only copy of what it replaced.
    held: Option<(u32, RewindWhat)>,
    /// `/redo` of this turn stopped half-way: only `/redo` finishes it.
    redo_held: Option<u32>,
    /// The person was told that another window went back in this chat.
    told: bool,
    /// A message ended Redo.
    settled: bool,
    /// `/retry` took the last answer: how the turn starts again.
    again: Option<Starter>,
}

impl Going {
    /// `/retry` took the last answer: a turn follows its reply.
    pub(super) fn asks_again(&self) -> bool {
        self.again.is_some()
    }
}

/// What `/retry` does next.
enum Asked {
    Go(Starter),
    /// Asks the person first: the sentence and the reply's `ask`.
    First(String, serde_json::Value),
}

/// What a command gives the turn it starts, found again for `/retry` (D12).
#[derive(Default)]
struct Starter {
    agent: Option<String>,
    model: Option<String>,
    /// The config command, for the owner of `model`.
    command: Option<String>,
    /// The subagent and the brief of a `/task` or `@agent` turn.
    task: Option<(String, String)>,
}

/// Pictures the messages name.
fn pictures(messages: &[Message], new: &[Attached]) -> HashSet<String> {
    let of = |a: &[Attached]| -> Vec<String> {
        (a.iter().filter_map(|a| a.picture.as_ref()))
            .map(|p| p.sha256.clone())
            .collect()
    };
    let mut named: HashSet<String> = of(new).into_iter().collect();
    for message in messages {
        match message {
            Message::User { attachments, .. } => named.extend(of(attachments)),
            Message::Tool { metadata, .. } => {
                named.extend(metadata["image"]["sha256"].as_str().map(str::to_owned));
            }
            _ => {}
        }
    }
    named
}

impl Engine {
    /// One of the four commands that go back, on the engine's thread. `[R11]` The gate first: a job
    /// of the engine does not pass through `commands::answer`.
    pub(super) async fn going_back(
        &mut self,
        name: &'static str,
        args: &str,
        cancel: &CancellationToken,
    ) -> (AgentEvent, Vec<Op>) {
        let Some(ctx) = self.commands.as_ref().map(|c| lock(c).clone()) else {
            return refusal(name, "no person drives this engine".into());
        };
        if let Some(refused) = crate::commands::refused(name, args, ctx.config_write) {
            return refused;
        }
        let mut starter = None;
        let answer = match words::parse(name, args) {
            Err(usage) => return crate::commands::event(name.to_owned(), Err(usage)),
            Ok(Ask::List) => self.list(),
            // `/rewind <n>` finishes the one that stopped, in the form it had.
            Ok(Ask::Plan(n))
                if self.going.held.is_some_and(|(held, _)| held == n) && !json(args) =>
            {
                let back = Back {
                    turn: Some(n),
                    is: None,
                    what: self.going.held.map_or(RewindWhat::All, |(_, what)| what),
                    force: None,
                    again: false,
                };
                self.go_back(back, cancel).await
            }
            Ok(Ask::Plan(n)) => self.plan(n),
            Ok(Ask::Back(back)) => self.go_back(back, cancel).await,
            Ok(Ask::Redo) => self.come_back(cancel).await,
            Ok(Ask::Again { yes }) => match self.may_ask_again(yes).await {
                Ok(Asked::Go(found)) => {
                    starter = Some(found);
                    let back = Back {
                        turn: None,
                        is: None,
                        what: RewindWhat::All,
                        force: None,
                        again: true,
                    };
                    self.go_back(back, cancel).await
                }
                Ok(Asked::First(text, ask)) => Ok((text, serde_json::json!({ "ask": ask }))),
                Err(why) => Err(why),
            },
        };
        if answer.is_ok() {
            self.going.again = starter;
        }
        match answer {
            Ok((mut text, data)) => {
                if json(args) {
                    text = serde_json::to_string_pretty(&data).unwrap_or(text);
                }
                let reply = crate::commands::Reply::plain(text).with_data(data);
                crate::commands::event(name.to_owned(), Ok(reply))
            }
            Err(sentence) => refusal(name, sentence),
        }
    }

    /// What `/retry` needs before anything is changed: what started the turn, and the person's word
    /// when the turn did what asking again may do again (D11).
    async fn may_ask_again(&self, yes: bool) -> Result<Asked, String> {
        if let Some(why) = self.takes_no_message() {
            return Err(why);
        }
        let (n, message) = self.turn_at(None)?;
        let starter = self.starter(message).await?;
        if !yes {
            let names = self.secret_names();
            let facts = self.facts(&names)?;
            let plan = facts
                .plan(message, Files::default(), None)
                .filter(|p| p.turn.n == n)
                .ok_or(words::OLD_LIST)?;
            if let Some((text, ask)) = retry::ask(&plan) {
                return Ok(Asked::First(text, ask));
            }
        }
        Ok(Asked::Go(starter))
    }

    /// The command that started the turn at `message`, by its name as it is now. Its template is
    /// not made again: the stored message is what runs.
    async fn starter(&self, message: usize) -> Result<Starter, String> {
        let Some(Message::User { content, typed, .. }) = self.session.messages.get(message) else {
            return Ok(Starter::default());
        };
        // A `/task` turn of before 0.3.2 has only its text.
        let of = || {
            let (agent, brief) = hae_protocol::text::person_task(content)?;
            Some(format!("/task @{agent} {brief}"))
        };
        let Some(typed) = typed.clone().or_else(of) else {
            return Ok(Starter::default());
        };
        let Some(line) = typed.strip_prefix('/') else {
            let Some((agent, brief)) = task::at_agent(&typed) else {
                return Ok(Starter::default());
            };
            return self.task_again(agent.to_owned(), brief);
        };
        let (name, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if let Some(command) = self.config.command.get(name) {
            if command.snippet {
                return Ok(Starter::default());
            }
            // Its agent and its model are the item's too: pending, it runs nothing.
            if self.project_commands.contains(name)
                && let Some(candidate) = command_candidate(&self.trust_ctx, name, command)
                && self.trust_state.check(&candidate).await != Status::Approved
            {
                return Err(format!(
                    "/retry: /{} needs approval: open /trust",
                    hae_protocol::visible(name)
                ));
            }
            return Ok(Starter {
                agent: (command.agent.clone()).filter(|a| self.agents.contains_key(a)),
                model: command.model.clone(),
                command: Some(name.to_owned()),
                task: None,
            });
        }
        if name == task::NAME {
            return match task::parse(args) {
                task::Pick::Named(agent, brief) => self.task_again(agent, brief),
                task::Pick::Default(brief) => {
                    self.task_again(crate::agent::EXPLORE_AGENT.to_owned(), brief)
                }
                task::Pick::List => Ok(Starter::default()),
            };
        }
        let hidden = match name {
            "learn" => Some("learn"),
            name => crate::commands::prompt_agent(name),
        };
        if let Some(agent) = hidden.filter(|a| self.agents.contains_key(*a)) {
            // As the two commands refuse themselves: they write a file.
            if matches!(name, "learn" | "init") && *lock(&self.mode) == PermissionMode::Plan {
                return Err(format!(
                    "/retry: /{name} started this turn; leave plan mode first (shift+tab)"
                ));
            }
            return Ok(Starter {
                agent: Some(agent.to_owned()),
                ..Starter::default()
            });
        }
        // A skill has no agent and no model of its own; `/skill <name>` names it too.
        let skill = match name {
            "skill" => args.split_whitespace().next().unwrap_or(name),
            name => name,
        };
        let wanted = hae_protocol::commands::normalize(skill.trim_start_matches('/'));
        let known = (self.skills.iter()).chain(self.installed.iter().map(|i| &i.skill));
        match (known.into_iter()).any(|s| hae_protocol::commands::normalize(&s.name) == wanted) {
            true => Ok(Starter::default()),
            false => Err(retry::gone(name)),
        }
    }

    fn task_again(&self, agent: String, brief: String) -> Result<Starter, String> {
        let named = crate::task::person_agents(&self.agents, self.agent());
        match self.task_refused(&agent, &named) {
            Some(why) => Err(format!("/retry: {why}")),
            None => Ok(Starter {
                task: Some((agent, brief)),
                ..Starter::default()
            }),
        }
    }

    /// The turn `/retry` took the answer of runs again, from its stored message, whose references
    /// are not read again and which asks nothing twice (D12).
    pub(super) async fn ask_again(&mut self, cancel: &CancellationToken) {
        let Some(starter) = self.going.again.take() else {
            return;
        };
        let Some(message @ Message::User { .. }) = self.session.messages.pop() else {
            return;
        };
        if let Message::User { content, typed, .. } = &message {
            // Only what is known to be typed names a host the person means: the text of an older
            // chat may be a template's.
            if let (Some(web), Some(typed)) = (&self.web, typed) {
                web.web.note_typed(&self.session.id, typed);
            }
            let prompt =
                (typed.as_deref()).unwrap_or_else(|| crate::knowledge::raw_prompt(content));
            self.typed = Some(prompt.to_owned());
        }
        self.turn_command = starter.command;
        self.person_task = starter.task;
        self.turn_from(First::Stored(message), starter.agent, starter.model, cancel)
            .await;
        self.person_task = None;
    }

    /// The reminder the next message brings, by what the person went back over since the last one
    /// and can still redo; a branch keeps its own.
    fn tell_model(&self) -> std::io::Result<()> {
        let id = &self.session.id;
        let branched = (self.checkpoints.take_note(id))
            .is_some_and(|note| note.starts_with(rewind::BRANCHED))
            .then(|| rewind::BRANCHED.to_owned());
        let redos = self.checkpoints.redos(id)?;
        let done = (redos.iter().map(|(_, r)| r)).filter(|r| r.state == RedoState::Done);
        let notes: Vec<String> = branched.into_iter().chain(rewind::note(done)).collect();
        match notes.is_empty() {
            true => Ok(()),
            false => self.checkpoints.set_note(id, &notes.join("\n")),
        }
    }

    fn data_dir(&self) -> Option<&Path> {
        self.store.dir.parent()
    }

    /// The file of the chat's trace; it may be there with `verify.trace` off, from before.
    fn trace_file(&self) -> Option<PathBuf> {
        let name = format!("{}.jsonl", self.session.id);
        Some(self.data_dir()?.join("traces").join(name))
    }

    fn records(&self) -> Vec<TraceRecord> {
        (self.trace_file()).map_or_else(Vec::new, |f| crate::knowledge::read_trace(&f))
    }

    fn chat_journal(&self) -> Option<Journal> {
        Journal::of(self.data_dir()?, &self.session.id)
    }

    fn place(&self) -> Place {
        Place {
            checkpoints: self.checkpoints.clone(),
            session: self.session.id.clone(),
            root: self.project_root.clone(),
            permissions: self.permissions.clone(),
            trust: self.trust_state.clone(),
        }
    }

    fn facts<'a>(&'a self, names: &'a [String]) -> Result<Facts<'a>, String> {
        let id = &self.session.id;
        let read = |e: std::io::Error| format!("This chat's checkpoints cannot be read: {e}");
        Ok(Facts {
            session: &self.session,
            lines: self.checkpoints.lines(id).map_err(read)?,
            redos: self.checkpoints.redos(id).map_err(read)?,
            store_bytes: self.checkpoints.stored(id).map_err(read)?,
            trace: self.records(),
            journal: self
                .chat_journal()
                .map_or_else(Vec::new, |j| j.lines_from(0)),
            secrets: &self.secrets,
            secret_names: names,
        })
    }

    fn list(&self) -> Result<(String, serde_json::Value), String> {
        let names = self.secret_names();
        let list = self.facts(&names)?.list();
        if list.turns.is_empty() && list.redo.is_none() && list.interrupted.is_none() {
            return Err(crate::commands::NO_TURN_YET.into());
        }
        Ok((words::list_text(&list), serde_json::json!(list)))
    }

    /// The index of the first message of the chat's `n`-th turn (`None`: its last), and `n`.
    fn turn_at(&self, n: Option<u32>) -> Result<(u32, usize), String> {
        let starts = crate::knowledge::turn_starts(&self.session);
        if starts.is_empty() {
            return Err(crate::commands::NO_TURN_YET.into());
        }
        let n = n.unwrap_or(starts.len() as u32);
        match (n as usize).checked_sub(1).and_then(|i| starts.get(i)) {
            Some(&message) => Ok((n, message)),
            None => Err(words::no_such_turn(starts.len(), n)),
        }
    }

    fn plan(&self, n: u32) -> Result<(String, serde_json::Value), String> {
        let (_, message) = self.turn_at(Some(n))?;
        let names = self.secret_names();
        let facts = self.facts(&names)?;
        let files = self.files(&facts, message);
        let record = (self.team.as_ref()).and_then(|t| t.record_state(&self.session.id));
        let plan = facts.plan(message, files, record).ok_or(words::OLD_LIST)?;
        let first = self.session.went_back == 0;
        Ok((words::plan_text(&plan, first), serde_json::json!(plan)))
    }

    fn files(&self, facts: &Facts<'_>, message: usize) -> Files {
        let lines: Vec<_> = (facts.lines.iter())
            .filter(|l| l.message as usize >= message)
            .cloned()
            .collect();
        files::plan(&self.place(), &lines, &facts.unkept(message))
    }

    /// Another engine went back in this chat since this one loaded it (D22).
    pub(super) fn taken_back_elsewhere(&self) -> bool {
        self.parent_call.is_none()
            && (self.checkpoints.went_back(&self.session.id))
                .is_some_and(|count| count > self.session.went_back)
    }

    /// The chat may not be saved: another window went back in it. Said once.
    pub(super) async fn not_ours(&mut self) -> bool {
        if !self.taken_back_elsewhere() {
            return false;
        }
        if !std::mem::replace(&mut self.going.told, true) {
            self.error(words::ELSEWHERE).await;
        }
        true
    }

    /// Why the chat takes no message now. In a chat taken back in another window a turn would end
    /// that window's Redo and be lost itself.
    pub(super) fn takes_no_message(&self) -> Option<String> {
        if self.taken_back_elsewhere() {
            return Some(words::ELSEWHERE.into());
        }
        (self.going.redo_held.map(words::redo_held))
            .or_else(|| self.going.held.map(|(turn, _)| words::held(turn)))
            .or_else(|| self.stopped_elsewhere())
    }

    /// T134-003: the record on the disk, for a window that had the chat open when another's
    /// going-back or `/redo` stopped. That one raised no count, so this window is not stale.
    fn stopped_elsewhere(&self) -> Option<String> {
        let (_, redo) = self.checkpoints.redos(&self.session.id).ok()?.pop()?;
        match redo.state {
            RedoState::Started => Some(words::held(redo.turn)),
            RedoState::Redoing => Some(words::redo_held(redo.turn)),
            RedoState::Done => None,
        }
    }

    /// Whether a message was refused, which is said as the turn's end.
    pub(super) async fn message_refused(&mut self) -> bool {
        let Some(message) = self.takes_no_message() else {
            return false;
        };
        self.going.told |= self.taken_back_elsewhere();
        self.refuse_command(message.clone(), TurnEnd::Failed { message })
            .await;
        true
    }

    /// `[R7]` What the last turn still stores is stored. Err when the person did not wait.
    async fn quiet(&mut self, cancel: &CancellationToken) -> Result<(), String> {
        let (kc, turn) = (self.kc.clone(), self.team_turn.take());
        let settled = async {
            if let Some(kc) = kc {
                kc.settled().await;
            }
            if let Some(turn) = turn {
                let _ = turn.await;
            }
        };
        (cancel.run_until_cancelled(settled).await)
            .ok_or_else(|| "Interrupted: nothing was changed.".to_owned())
    }

    async fn go_back(
        &mut self,
        back: Back,
        cancel: &CancellationToken,
    ) -> Result<(String, serde_json::Value), String> {
        if self.taken_back_elsewhere() {
            return Err(words::ELSEWHERE.into());
        }
        if let Some(turn) = self.going.redo_held {
            return Err(words::redo_held(turn));
        }
        // The turn's first message, which `/retry` keeps.
        let (n, start) = self.turn_at(back.turn)?;
        let cut = start + usize::from(back.again);
        if let Some((held, _)) =
            (self.going.held).filter(|(held, _)| *held != n || back.turn.is_none())
        {
            return Err(words::held(held));
        }
        if (back.is.as_deref()).is_some_and(|is| is != rewind::check(&self.session, start)) {
            return Err(words::OLD_LIST.into());
        }
        let id = self.session.id.clone();
        // While it lives, this chat's work record is not published.
        let _record = self.team.as_ref().map(|t| t.going_back(&id));
        self.quiet(cancel).await?;

        // The plan again: one that was shown a minute ago is not trusted.
        let names = self.secret_names();
        let facts = self.facts(&names)?;
        let chat = back.what != RewindWhat::Files;
        let plan = match back.what {
            RewindWhat::Chat => Files::default(),
            _ => self.files(&facts, start),
        };
        if (back.force.as_ref()).is_some_and(|hash| plan.force.is_empty() || *hash != plan.force) {
            return Err(words::OLD_PLAN.into());
        }
        let stopped = (facts.redos.iter())
            .find(|(_, r)| r.state == RedoState::Started)
            .cloned();
        if stopped.is_none() && facts.redos.len() >= crate::checkpoints::MAX_REDO {
            return Err(words::TWENTY.into());
        }
        let number = (stopped.as_ref().map(|(k, _)| *k))
            .unwrap_or_else(|| facts.redos.last().map_or(1, |(k, _)| k + 1));
        let turns = crate::knowledge::turn_starts(&self.session).len() as u32 - n + 1;
        let session = &self.session;
        let journal: Vec<_> = (facts.journal.iter())
            .skip_while(|l| {
                !matches!(l, hae_knowledge::journal::Line::Turn { message, .. }
                    if *message as usize >= start)
            })
            .cloned()
            .collect();
        let mut redo = Redo {
            state: RedoState::Started,
            what: back.what,
            turn: n,
            turns: if chat { turns } else { 0 },
            cut: cut as u32,
            last: (session.messages[..cut].last()).map(hash_message),
            messages: Vec::new(),
            summaries: Vec::new(),
            summary_index: None,
            todos: Vec::new(),
            journal: Vec::new(),
            lines: (facts.lines.iter())
                .filter(|l| l.message as usize >= start)
                .cloned()
                .collect(),
            notes: Vec::new(),
            // Of one that stopped half-way: what it wrote is known by them only.
            files: stopped.map_or_else(Vec::new, |(_, r)| r.files),
            again: back.again,
            told: Told::default(),
        };
        if chat {
            redo.messages = session.messages[cut..].to_vec();
            redo.summaries = session.summaries.clone();
            redo.summary_index = session.summary_index;
            redo.todos = session.todos.clone();
            redo.journal = journal;
            redo.notes = self.notes_of(&self.numbers(&redo, &facts.trace));
        }
        let first = chat && session.went_back == 0;
        if let Some(plan) = facts.plan(start, Files::default(), None) {
            redo.told = Told {
                not_back: back.what == RewindWhat::Chat
                    && !(redo.lines.is_empty() && facts.unkept(start).is_empty()),
                commands: plan.commands_count > 0 || plan.children > 0,
                outside: !plan.outside.is_empty(),
                ..Told::default()
            };
        }

        // Step 0: 0.3.1 never opens a chat that is half cut (D23).
        if first {
            self.session.went_back = 1;
            if let Err(e) = self.store.save_synced(&self.session) {
                self.session.went_back = 0;
                return Err(format!("Nothing was changed: {e}"));
            }
        }
        // Step 1.
        let place = self.place();
        let left = files::keep(&place, &mut redo, &plan, back.force.is_some());
        let paths = left.iter().map(|(path, _)| path.as_str());
        self.tell_left(&mut redo.told, paths, 0);
        if let Err(e) = self.checkpoints.set_redo(&id, number, &redo) {
            // What of it was written goes; a record that stopped before is kept.
            if first {
                let _ = self.checkpoints.remove_redo(&id, number);
            }
            return Err(self.unmarked(first, format!("this chat's checkpoints: {e}")));
        }
        // Step 2.
        let mut files = files::Outcome::default();
        if back.what != RewindWhat::Chat {
            let (checkpoints, of) = (self.checkpoints.clone(), id.clone());
            let mut record = redo;
            (redo, files) = tokio::task::spawn_blocking(move || {
                let save = move |r: &Redo| checkpoints.set_redo(&of, number, r);
                let outcome = files::put_back(&place, &mut record, left, &save);
                (record, outcome)
            })
            .await
            .map_err(|e| {
                self.going.held = Some((n, back.what));
                format!("{e}\n{}", words::held(n))
            })?;
        }
        let paths = files.left.iter().map(|f| f.path.as_str());
        self.tell_left(&mut redo.told, paths, files.more);
        // Step 3, the point of no return.
        let editor = (self.session.messages.get(start)).and_then(rewind::draft);
        if chat {
            let mut session = self.session.clone();
            rewind::cut(&mut session, cut);
            if let Err(e) = self.keep_session(session) {
                if redo.files.iter().any(|f| f.done || f.writing) {
                    self.going.held = Some((n, back.what));
                    return Err(format!("{e}\n{}", words::held(n)));
                }
                let _ = self.checkpoints.remove_redo(&id, number);
                self.going.held = None;
                return Err(self.unmarked(first, e));
            }
        }
        self.going.held = None;
        // Steps 4 to 8.
        self.after_the_cut(number, &mut redo, &files, false).await;
        let went = WentBack {
            redone: false,
            turn: n,
            what: back.what,
            turns: redo.turns,
            back: files.back,
            left: files.left,
            more: files.more,
            // The turn that starts now ends Redo.
            redo: !back.again,
            editor: editor.filter(|_| chat && !back.again),
            again: back.again,
        };
        let text = words::done(&went, first);
        Ok(self.show(went, text).await)
    }

    /// A going-back refused before anything was written: step 0's mark is taken back too, so
    /// 0.3.1 still opens the chat (`first`: this one set it). The reply.
    fn unmarked(&mut self, first: bool, why: String) -> String {
        if first {
            self.session.went_back = 0;
            if let Err(e) = self.store.save_synced(&self.session) {
                self.session.went_back = 1;
                return format!(
                    "{why}\nNo file and no message was changed, but Haecceity 0.3.1 and older can \
                     no longer open this chat: {e}"
                );
            }
        }
        format!("Nothing was changed: {why}")
    }

    /// Saves `session`, the chat cut or whole again, synced, with its count one higher, and goes on
    /// in it. On an error nothing changed.
    fn keep_session(&mut self, mut session: Session) -> Result<(), String> {
        session.went_back += 1;
        session.updated_at = now_secs();
        (self.store.save_synced(&session)).map_err(|e| format!("cannot save session: {e}"))?;
        self.session = session;
        self.count_kept();
        Ok(())
    }

    /// The chat's count for the other engines that have it open (D22).
    fn count_kept(&self) {
        let (id, count) = (&self.session.id, self.session.went_back);
        self.checkpoints.hold(id, count);
        if let Err(e) = self.checkpoints.set_went_back(id, count) {
            tracing::warn!(error = %e, "another window with this chat will not know it was taken back");
        }
    }

    /// The numbers the store and the notes give the turns of `redo`.
    fn numbers(&self, redo: &Redo, trace: &[TraceRecord]) -> Vec<u32> {
        if redo.again {
            let first = redo.from() as usize;
            return vec![rewind::number(first, redo.turn, &redo.journal, trace)];
        }
        let of = Session {
            messages: redo.messages.clone(),
            ..Session::default()
        };
        (crate::knowledge::turn_starts(&of).into_iter())
            .zip(redo.turn..)
            .map(|(i, place)| rewind::number(redo.cut as usize + i, place, &redo.journal, trace))
            .collect()
    }

    /// The files a going-back left, for the model: names only, nothing held in them.
    /// `more` are left and not among `paths`.
    fn tell_left<'a>(
        &self,
        told: &mut Told,
        paths: impl ExactSizeIterator<Item = &'a str>,
        more: u32,
    ) {
        told.left_count = paths.len() as u32 + more;
        told.left = (paths.take(rewind::MAX_ROWS))
            .map(|path| crate::permission::hide_held(path, &self.secrets))
            .collect();
    }

    fn notes_file(&self) -> Option<PathBuf> {
        Some(crate::notes::path(self.data_dir()?, &self.project_root))
    }

    /// The chat's notes on one of `turns`.
    fn notes_of(&self, turns: &[u32]) -> Vec<(String, u32)> {
        let Some(path) = self.notes_file() else {
            return Vec::new();
        };
        (crate::notes::read(&path).into_iter())
            .filter(|n| n.session.as_ref() == Some(&self.session.id))
            .filter_map(|n| Some((n.id, n.turn.filter(|t| turns.contains(t))?)))
            .collect()
    }

    /// Steps 4 to 8 (§5.5), also of a going-back that was cut short after its save. An error of one
    /// is said and does not stop the next: each store is right by itself. `again`: a crash cut them
    /// short, so any of them may be done.
    async fn after_the_cut(
        &mut self,
        number: u32,
        redo: &mut Redo,
        files: &files::Outcome,
        again: bool,
    ) {
        let id = self.session.id.clone();
        let trace = self.records();
        let turns = self.numbers(redo, &trace);
        let first = match redo.what {
            RewindWhat::Files => redo.turn,
            _ => turns.first().copied().unwrap_or(redo.turn),
        };
        let from = rewind::trace_from(
            &crate::trace::standing(trace.clone()),
            redo.from() as usize,
            first,
        );
        let mark = TraceRecord::Rewind {
            turn: from.saturating_sub(1),
            from,
            cut: redo.from(),
            what: redo.what,
            turns: redo.turns,
            back: files.back,
            left: files.left.len() as u32 + files.more,
            ts: now_secs(),
        };
        // A crash may have been after the record: then there is one for each going-back.
        let records = self.checkpoints.redos(&id).map_or(0, |r| r.len());
        self.mark_trace(mark, again && depth(&trace) >= records);

        if redo.what != RewindWhat::Files {
            let journal = self.chat_journal();
            let (cut, recorded) = (redo.from(), turns.clone());
            let failed: Arc<Mutex<Option<String>>> = Arc::default();
            let told = failed.clone();
            let take = move || {
                let mut turns = recorded;
                match journal.map(|j| j.take_from(cut)) {
                    Some(Ok(lines)) => turns.extend(lines.iter().filter_map(|l| match l {
                        hae_knowledge::journal::Line::Turn { turn, .. } => Some(*turn),
                        _ => None,
                    })),
                    Some(Err(e)) => *lock(&told) = Some(format!("the chat's journal: {e}")),
                    None => {}
                }
                turns.sort_unstable();
                turns.dedup();
                turns
            };
            let stored = match &self.kc {
                Some(kc) => kc.went_back(&id, cut, take).await,
                None => {
                    take();
                    Ok(())
                }
            };
            let unlinked = (self.notes_file()).map_or(Ok(Vec::new()), |p| {
                crate::notes::unlink_turns(&p, &id, &turns)
            });
            let journal = lock(&failed).take();
            for e in [stored.err(), journal, unlinked.err()]
                .into_iter()
                .flatten()
            {
                self.error(format!("Going back did not reach everything: {e}"))
                    .await;
            }
            if let Some(last) = self.last_number(&turns) {
                self.in_memory_ends_at(last);
            }
        }
        let kept = self.checkpoints.lines(&id).and_then(|lines| {
            let stay: Vec<_> = (lines.into_iter())
                .filter(|l| l.message < redo.from())
                .collect();
            self.checkpoints.set_lines(&id, &stay)
        });
        redo.state = RedoState::Done;
        let recorded = self.checkpoints.set_redo(&id, number, redo);
        if let Err(e) = kept.and(recorded).and_then(|()| self.tell_model()) {
            self.error(format!("This chat's checkpoints: {e}")).await;
        }
    }

    /// Appends `mark` to the chat's trace unless it is there, and opens the trace again, so its
    /// numbers and its digest follow it (§6.2).
    fn mark_trace(&mut self, mark: TraceRecord, marked: bool) {
        let open = (self.trace.clone()).filter(|t| !t.only_in_memory());
        if !marked {
            match (&open, self.trace_file()) {
                (Some(trace), _) => trace.append(&mark),
                // Turned off since: what the file holds is still read when the chat is read again.
                (None, Some(file)) if file.is_file() => {
                    Trace::new(file, trace_header(&self.config, &self.session)).append(&mark);
                }
                _ => {}
            }
        }
        if open.is_some() {
            self.trace = session_trace(&self.config, &self.store, &self.session, &self.checkpoints);
        }
    }

    /// The number of the chat's last turn, for a trace kept in memory: the journal's, else
    /// counted from the turns that left.
    fn last_number(&self, turns: &[u32]) -> Option<u32> {
        let trace = self.trace.as_ref().filter(|t| t.only_in_memory())?;
        let journal = self.chat_journal()?.lines_from(0);
        let last = journal.iter().rev().find_map(|l| match l {
            hae_knowledge::journal::Line::Turn { turn, .. } => Some(*turn),
            _ => None,
        });
        Some(last.unwrap_or_else(|| trace.turn().saturating_sub(turns.len() as u32)))
    }

    fn in_memory_ends_at(&self, last: u32) {
        if let Some(trace) = self.trace.as_ref().filter(|t| t.only_in_memory()) {
            trace.ends_at(last);
        }
    }

    /// `/redo`: the newest going-back is taken back, or the one that stopped half-way.
    async fn come_back(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(String, serde_json::Value), String> {
        if self.taken_back_elsewhere() {
            return Err(words::ELSEWHERE.into());
        }
        let id = self.session.id.clone();
        let nothing = match self.going.settled {
            true => words::REDO_OVER,
            false => words::NO_REDO,
        };
        let redos = (self.checkpoints.redos(&id))
            .map_err(|e| format!("This chat's checkpoints cannot be read: {e}"))?;
        let left = redos.len().saturating_sub(1);
        let (number, mut redo) = redos.into_iter().last().ok_or(nothing)?;
        let half_way = redo.state == RedoState::Started;
        let chat = !half_way && redo.what != RewindWhat::Files;
        // `[R5]` The chat on the disk is the one the record left.
        let ends = |s: &Session| (s.messages.len(), s.messages.last().map(hash_message));
        let now = ends(&self.session);
        let saved = self.store.load(&id).map_err(|e| e.to_string())?;
        if ends(&saved) != now || (chat && now != (redo.cut as usize, redo.last.clone())) {
            return Err(words::REDO_OVER.into());
        }
        let _record = self.team.as_ref().map(|t| t.going_back(&id));
        self.quiet(cancel).await?;

        // Before the first file: a crash from here on is finished when the chat is opened.
        if !half_way {
            redo.state = RedoState::Redoing;
            (self.checkpoints.set_redo(&id, number, &redo))
                .map_err(|e| format!("Nothing was changed: this chat's checkpoints: {e}"))?;
        }
        let turn = redo.turn;
        let (place, checkpoints, of) = (self.place(), self.checkpoints.clone(), id.clone());
        let mut record = redo;
        let files;
        (redo, files) = tokio::task::spawn_blocking(move || {
            let save = move |r: &Redo| checkpoints.set_redo(&of, number, r);
            let outcome = files::bring_back(&place, &mut record, &save);
            (record, outcome)
        })
        .await
        .map_err(|e| {
            if half_way {
                return e.to_string();
            }
            self.going.redo_held = Some(turn);
            format!("{e}\n{}", words::redo_held(turn))
        })?;
        if chat {
            let mut session = self.session.clone();
            session.messages.extend(redo.messages.iter().cloned());
            session.summaries.clone_from(&redo.summaries);
            session.summary_index = redo.summary_index;
            session.todos.clone_from(&redo.todos);
            rewind::changed(&mut session);
            if let Err(e) = self.keep_session(session) {
                // Nothing written yet: the record is as it was. Else the chat waits for /redo.
                if files.back == 0 && redo.files.iter().all(|f| !f.writing) {
                    redo.state = RedoState::Done;
                    if self.checkpoints.set_redo(&id, number, &redo).is_ok() {
                        return Err(e);
                    }
                }
                self.going.redo_held = Some(turn);
                return Err(format!("{e}\n{}", words::redo_held(turn)));
            }
        }
        self.going.redo_held = None;
        if half_way {
            self.going.held = None;
            // Nothing but files was touched, and the index still has their lines.
            if let Err(e) = self.checkpoints.remove_redo(&id, number) {
                self.error(format!("This chat's checkpoints: {e}")).await;
            }
        } else {
            self.after_the_redo(number, &redo, false).await;
        }
        let went = WentBack {
            redone: true,
            turn: redo.turn,
            what: if chat { redo.what } else { RewindWhat::Files },
            turns: if chat { redo.turns } else { 0 },
            back: files.back,
            left: files.left,
            more: files.more,
            redo: left > 0,
            editor: None::<Draft>,
            again: false,
        };
        let text = words::done(&went, false);
        Ok(self.show(went, text).await)
    }

    /// The stores after the turns of `redo` are in the chat's file again; twice gives the same.
    async fn after_the_redo(&mut self, number: u32, redo: &Redo, again: bool) {
        let id = self.session.id.clone();
        let trace = self.records();
        let turns = self.numbers(redo, &trace);
        let from = turns.first().copied().unwrap_or(redo.turn);
        let records = self.checkpoints.redos(&id).map_or(0, |r| r.len());
        let mark = TraceRecord::Redo {
            turn: from.saturating_sub(1),
            from,
            ts: now_secs(),
        };
        self.mark_trace(mark, again && depth(&trace) < records);
        let mut errors = Vec::new();
        if redo.what != RewindWhat::Files {
            if let Some(path) = self.notes_file() {
                errors.extend(crate::notes::link_turns(&path, &id, &redo.notes).err());
            }
            let (journal, lines) = (self.chat_journal(), redo.journal.clone());
            let put = move || {
                if let Some(journal) = journal {
                    journal.put_back(&lines);
                }
            };
            match &self.kc {
                Some(kc) => errors.extend(kc.brought_back(&id, put).await.err()),
                None => put(),
            }
            if let Some(last) = turns.last() {
                self.in_memory_ends_at(*last);
            }
        }
        let lines = self.checkpoints.lines(&id).and_then(|mut lines| {
            lines.retain(|l| l.message < redo.from());
            lines.extend(redo.lines.iter().cloned());
            self.checkpoints.set_lines(&id, &lines)
        });
        // The note first: a crash before the record is gone runs all of this again.
        let removed = (lines.and_then(|()| self.tell_model()))
            .and_then(|()| self.checkpoints.remove_redo(&id, number));
        errors.extend(
            removed
                .err()
                .map(|e| format!("this chat's checkpoints: {e}")),
        );
        for e in errors {
            self.error(format!("Redo did not reach everything: {e}"))
                .await;
        }
    }

    /// Step 9: every front end shows the chat as it now is.
    async fn show(&mut self, went: WentBack, text: String) -> (String, serde_json::Value) {
        self.saved_messages = self.session.messages.len();
        *lock(&self.todos) = self.session.todos.clone();
        self.told_plan
            .store(told_plan(&self.session), Ordering::SeqCst);
        self.planning.turn_started();
        *lock(&self.turn_record) = Default::default();
        self.emit(AgentEvent::SessionLoaded {
            session_id: self.session.id.clone(),
            title: self.session.title.clone(),
            messages: self.session.messages.clone(),
            went_back: Some(went.clone()),
        })
        .await;
        self.announce().await;
        self.emit(AgentEvent::TodosUpdated {
            todos: self.session.todos.clone(),
        })
        .await;
        self.emit(AgentEvent::UsageUpdated {
            usage: self.session.last_usage,
            context_window: self.limits(&self.effective_model()).0,
        })
        .await;
        (text, serde_json::json!({ "went_back": went }))
    }

    /// The chat was opened (a start, `/resume`): what a crash left of a going-back is finished when
    /// the chat was cut, and held for the person when it was not (`[R4]`).
    pub(super) async fn opened_after_going_back(&mut self) {
        self.going = Going::default();
        let id = self.session.id.clone();
        // It never goes down (D23), whichever of the two was written last.
        let count = self.checkpoints.went_back(&id).unwrap_or(0);
        if count < self.session.went_back {
            self.count_kept();
        }
        self.session.went_back = self.session.went_back.max(count);
        self.checkpoints.hold(&id, self.session.went_back);
        let finished = (self.checkpoints).finish(&id, &self.drop_what_left(&[]));
        if matches!(finished, Ok(true))
            && let Some(kc) = &self.kc
        {
            kc.scrub();
        }
        let redos = match finished.and_then(|_| self.checkpoints.redos(&id)) {
            Ok(redos) => redos,
            Err(e) => {
                self.error(format!("This chat's checkpoints cannot be read: {e}"))
                    .await;
                return;
            }
        };
        let Some((number, mut redo)) = redos.into_iter().last() else {
            return;
        };
        let cut = redo.cut as usize;
        let chat = redo.what != RewindWhat::Files;
        let messages = &self.session.messages;
        let same =
            messages.len() >= cut && messages[..cut].last().map(hash_message) == redo.last && chat;
        let whole = same && !redo.messages.is_empty() && messages[cut..] == redo.messages[..];
        let redone =
            same && !redo.messages.is_empty() && messages[cut..].starts_with(&redo.messages);
        match redo.state {
            RedoState::Started if same && messages.len() == cut => {
                let files = files::Outcome {
                    back: redo.files.iter().filter(|f| f.done).count() as u32,
                    ..Default::default()
                };
                self.after_the_cut(number, &mut redo, &files, true).await;
                self.error(words::finished(redo.turn, redo.again)).await;
            }
            RedoState::Started => {
                self.going.held = Some((redo.turn, redo.what));
                let mut said = words::held(redo.turn);
                if !redo.files.is_empty() {
                    let done = redo.files.iter().filter(|f| f.done).count();
                    let detail = words::half_way(redo.turn, done, redo.files.len());
                    said = format!("{said}\n{detail}");
                }
                self.error(said).await;
            }
            // `/redo` stopped after its save.
            RedoState::Done if whole => {
                self.after_the_redo(number, &redo, true).await;
                self.error(words::redo_finished(redo.turn)).await;
            }
            RedoState::Done => {}
            // `/redo` stopped after its save.
            RedoState::Redoing if redone => {
                self.after_the_redo(number, &redo, true).await;
                self.error(words::redo_finished(redo.turn)).await;
            }
            // Before it: the rest of it now, as the person asked.
            RedoState::Redoing => match self.come_back(&CancellationToken::new()).await {
                Ok(_) => self.error(words::redo_finished(redo.turn)).await,
                Err(why) => {
                    self.going.redo_held = Some(redo.turn);
                    let held = words::redo_held(redo.turn);
                    self.error(format!("{why}\n{held}")).await;
                }
            },
        }
    }

    /// The next turn starts, whose message has `new`: Redo is over, and what only the turns that
    /// left named goes for good (§6.8).
    pub(super) async fn settle_going_back(&mut self, new: &[Attached]) {
        let id = self.session.id.clone();
        if self.checkpoints.stale(&id) {
            return;
        }
        match (self.checkpoints).settle(&id, self.drop_what_left(new)) {
            Ok(false) => {}
            Ok(true) => {
                self.going.settled = true;
                if let Some(kc) = &self.kc {
                    kc.scrub();
                }
            }
            // Said where there is something to drop.
            Err(e) if self.session.went_back > 0 => {
                self.error(format!("What you went back over was not dropped: {e}"))
                    .await;
            }
            Err(e) => tracing::warn!(error = %e, "this chat's checkpoints cannot be read"),
        }
    }

    /// Removes the pictures that only dropped messages named, and the spill folders of their
    /// subagents, which a later `/knowledge forget` would not find (`[R9]`).
    fn drop_what_left(&self, new: &[Attached]) -> impl Fn(&[Redo]) + use<> {
        let kept = pictures(&self.session.messages, new);
        let blobs = crate::blobs::Blobs::beside(&self.store);
        let id = self.session.id.clone();
        let spill = self.spill_dir.parent().map(Path::to_path_buf);
        move |redos| {
            for redo in redos {
                for picture in pictures(&redo.messages, &[]).difference(&kept) {
                    if let Err(e) = blobs.remove(&id, picture) {
                        tracing::warn!(%picture, error = %e, "a picture that left the chat stays");
                    }
                }
                for line in &redo.journal {
                    if let hae_knowledge::journal::Line::Child { session, .. } = line
                        && crate::session::valid_id(session)
                        && *session != id
                        && let Some(spill) = &spill
                    {
                        let _ = std::fs::remove_dir_all(spill.join(session));
                    }
                }
            }
        }
    }
}

fn json(args: &str) -> bool {
    args.split_whitespace().any(|w| w == "--json")
}

/// A sentence of §9.4 as the reply of `/<name>`: nothing happened.
pub(super) fn refusal(name: &str, sentence: String) -> (AgentEvent, Vec<Op>) {
    let event = AgentEvent::CommandReply {
        name: name.to_owned(),
        format: hae_protocol::commands::ReplyFormat::Plain,
        data: serde_json::json!({ "refused": &sentence }),
        text: sentence,
        is_error: true,
    };
    (event, Vec::new())
}

/// How many goings-back the trace has since the last turn with a message that were not redone.
fn depth(trace: &[TraceRecord]) -> usize {
    trace.iter().fold(0, |depth, r| match r {
        TraceRecord::Turn {
            child: None,
            message: Some(_),
            ..
        } => 0,
        TraceRecord::Rewind { .. } => depth + 1,
        TraceRecord::Redo { .. } => depth.saturating_sub(1),
        _ => depth,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoModel;

    impl Provider for NoModel {
        fn stream_chat(
            &self,
            _: ChatRequest,
        ) -> BoxFuture<'_, Result<hae_provider::EventStream, ProviderError>> {
            unreachable!("no turn runs")
        }

        fn list_models(&self) -> BoxFuture<'_, Result<Vec<String>, ProviderError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    /// `[R11]` The engine's own job asks the gate, not only the router before it.
    async fn refused_by_the_job(person: bool, mode: PermissionMode, why: &str) {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore {
            dir: dir.path().join("sessions"),
        };
        let session = Session {
            id: "ses_1".into(),
            agent: "build".into(),
            messages: vec![Message::user("say 1")],
            ..Session::default()
        };
        store.save(&session).unwrap();
        let deps = EngineDeps {
            config: hae_config::LoadedConfig {
                project_root: dir.path().to_path_buf(),
                ..Default::default()
            },
            provider: Arc::new(NoModel),
            tools: ToolRegistry::with_builtins(),
            start_mcp: false,
            store: store.clone(),
            resume: Some("ses_1".into()),
            cwd: dir.path().to_path_buf(),
            spill_dir: dir.path().join("spill"),
            ledger: None,
            questions: false,
            trust_state_dir: None,
            commands: Vec::new(),
            trust_screen: person,
            config_write: person,
            config_reload: None,
            snippet_ask: false,
            uploads: Default::default(),
            web: None,
            knowledge: None,
            team: None,
        };
        let (events, mut said) = mpsc::channel(64);
        let mut engine = Engine::start(deps, mode, false, events).unwrap();
        for (name, args) in [
            ("undo", ""),
            ("redo", ""),
            ("retry", ""),
            ("rewind", ""),
            ("rewind", "1 --files"),
        ] {
            let op = Op::Command {
                name: name.into(),
                args: args.into(),
            };
            assert!(engine.handle(op, &CancellationToken::new()).await);
            let Ok(AgentEvent::CommandReply { text, is_error, .. }) = said.try_recv() else {
                panic!("/{name} was not answered");
            };
            assert!(is_error && text.contains(why), "/{name} {args}: {text}");
        }
        assert_eq!(store.load("ses_1").unwrap().messages, session.messages);
        assert!(!dir.path().join("checkpoints").exists());
    }

    #[tokio::test]
    async fn the_job_is_refused_for_a_headless_run_an_auto_slot_and_under_a_session() {
        for mode in [PermissionMode::Manual, PermissionMode::Auto] {
            refused_by_the_job(false, mode, "only a person can use it").await;
        }
        // The mark is this process's environment: the same test program, as a session's child.
        let name = "run::going_back::tests::the_job_under_the_mark";
        let run = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--ignored"])
            .env(hae_protocol::UNDER_SESSION, "1")
            .output()
            .await
            .unwrap();
        let out = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && out.contains("1 passed"), "{out}");
    }

    #[tokio::test]
    #[ignore = "run by the test above, with the mark set"]
    async fn the_job_under_the_mark() {
        if std::env::var_os(hae_protocol::UNDER_SESSION).is_some() {
            let why = "a Haecceity session started this engine";
            refused_by_the_job(true, PermissionMode::Manual, why).await;
        }
    }
}
