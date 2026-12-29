//! TD3, the asks (docs/design/TUI-DESIGN.md §4.5-4.10): permission, question and plan as forms
//! on the grid at the live end. The engine's labels stand at the margin; every value the model or
//! a project chose stands behind the gutter on every drawn line (`chrome::quoted`, T45-023); what
//! runs is drawn whole (T44-001) and scrolls in place with `lines 1-5 of 10`, and the choice waits
//! for its last line (T30-003, T35-001). The choices row is where the keys go; the selected choice
//! starts on the safe answer. Notes: docs/design/notes/TD3.md.

use hae_protocol::{PermissionMode, PermissionRequest, keys};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::app::{
    AppState, DialogView, is_attach, is_plan, is_question, is_server_prompt, is_snippet,
    question_options,
};
use crate::chrome::{self, Grid, L, MARGIN, lead, lr, pad, quoted, row, styled};
use crate::render::{diff_visible, trust_lines, visible};
use crate::theme::{self, Role};

/// The `ask_user` tool's caps, applied again on display (V0.2.1-ASK-USER §5).
const QUESTION_MAX: usize = 500;
const OPTION_MAX: usize = 80;
/// A window on a tall ask shows at least this many of its lines, or the ask says the terminal is
/// too small and nothing can be approved (T31-005).
const MIN_WINDOW: usize = 3;
const ARROWS: theme::Glyph = theme::Glyph("↑↓", "up/down");

/// What a choice does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Once,
    Always,
    Reject,
    Feedback,
    Mode(PermissionMode),
}

impl Act {
    /// Approves something: waits for the end to be shown and the keyboard to be quiet.
    pub(crate) fn approves(self) -> bool {
        matches!(self, Act::Once | Act::Always | Act::Mode(_))
    }
}

/// One choice of an ask: its key, its words, what it does.
#[derive(Clone, Debug)]
pub(crate) struct Choice {
    pub key: &'static str,
    pub word: String,
    pub act: Act,
}

/// Who holds the keys while an ask waits (§4.5) and which choice is selected. Every ask comes to
/// the front with the keys left in the composer, empty or not, and the selection on the safe
/// answer: only Tab gives the ask its keys, so no text a person types answers one (T103-001).
#[derive(Clone, Debug)]
pub(crate) struct AskFocus {
    pub id: String,
    pub keys: bool,
    pub sel: usize,
}

/// A form: the fixed lines above, the quoted region that may scroll, the fixed lines below.
struct Form {
    head: Vec<L>,
    region: Vec<L>,
    tail: Vec<L>,
}

/// The words of a permission ask: the verb in the label column and the four choices.
struct Words {
    verb: String,
    once: &'static str,
    always: &'static str,
    reject: &'static str,
    why: &'static str,
    /// What an `always` of `*` would allow, in the engine's words.
    any: String,
}

fn words(request: &PermissionRequest) -> Words {
    let w = |verb: &str, once, always, reject, why, any: &str| Words {
        verb: verb.to_owned(),
        once,
        always,
        reject,
        why,
        any: any.to_owned(),
    };
    let p = request.permission.as_str();
    if trust_lines(request).is_some() {
        return w(
            "trust",
            "allow once",
            "always",
            "don't allow",
            "don't, say why",
            "this item",
        );
    }
    if request.metadata.get("mcp").is_some() {
        return w(
            "mcp",
            "call once",
            "always this tool",
            "don't call",
            "don't, say why",
            "this tool of this server",
        );
    }
    match p {
        keys::BASH => w(
            "run",
            "run once",
            "always",
            "don't run",
            "don't run, say why",
            "any command",
        ),
        keys::EDIT | "write" | "apply_patch" => w(
            if p == keys::EDIT { "edit" } else { "write" },
            "apply once",
            "always edits",
            "don't apply",
            "don't, say why",
            "edits to any file",
        ),
        keys::WEB_SEARCH => w(
            "web",
            "search once",
            "always search",
            "don't search",
            "don't, say why",
            "any search",
        ),
        keys::WEBFETCH => w(
            "web",
            "fetch once",
            "always fetch",
            "don't fetch",
            "don't, say why",
            "any fetch",
        ),
        keys::SKILL => w(
            "skill",
            "load once",
            "always",
            "don't load",
            "don't, say why",
            "any skill",
        ),
        other => {
            let name = visible(other);
            Words {
                verb: chrome::cut(&name, chrome::LABEL),
                once: "allow once",
                always: "always",
                reject: "don't allow",
                why: "don't, say why",
                any: format!("any {name}"),
            }
        }
    }
}

/// Text the model or a project chose, escaped line by line: a newline stays a line (behind the
/// gutter), an indentation of up to 16 spaces stays as it is, every other hidden character is
/// shown (T45-013); a deeper indentation is shown as its count, so padding cannot push the rest
/// of a line out of sight.
pub(crate) fn lines_visible(text: &str) -> String {
    let line = |l: &str| {
        let body = l.trim_start_matches(' ');
        match l.len() - body.len() {
            n @ 1..=16 => format!("{}{}", " ".repeat(n), visible(body)),
            _ => visible(l),
        }
    };
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// Quoted text wrapped exactly and drawn in ink: a command or arguments, where a line starting
/// with `+` or `-` is not a diff's line (§3.2: green and red only in a diff).
fn code(g: Grid, label: &str, text: &str) -> Vec<L> {
    let mut out = quote(g, label, text, true);
    for line in &mut out {
        let gutter = theme::glyph(theme::GUTTER);
        if line.spans.iter().any(|s| s.content == gutter)
            && let Some(last) = line.spans.last_mut()
        {
            last.style = theme::style(Role::Ink);
        }
    }
    out
}

/// [`quoted`], without the empty label's own line on a narrow grid.
fn quote(g: Grid, label: &str, text: &str, exact: bool) -> Vec<L> {
    let mut out = quoted(g, None, label, text, exact);
    if g.narrow && label.is_empty() && !out.is_empty() {
        out.remove(0);
    }
    out
}

/// A line a screen reader hears, wrapped to the width and never cut.
fn spoken_wrap(g: Grid, text: &str) -> Vec<String> {
    chrome::wrap(text, g.w.saturating_sub(MARGIN).max(1))
}

/// Text of theirs between the harness's quotes: no character of it ends them (T82-007, T87-010).
fn unquoted(text: &str) -> String {
    one_quote(&visible(text).replace(quote_like, "'"))
}

/// For a screen reader: the command or the file an ask is about, when it can stand whole and exact
/// between quotes in the question's own line; anything else stays in the form above it.
fn spoken_object(request: &PermissionRequest) -> Option<String> {
    let meta = |k: &str| request.metadata.get(k).and_then(|v| v.as_str());
    if !theme::reader() || trust_lines(request).is_some() || request.metadata.get("mcp").is_some() {
        return None;
    }
    let text = if request.permission == keys::BASH {
        meta("command").map_or_else(|| request.patterns.join("\n"), str::to_owned)
    } else {
        meta("filepath")?.to_owned()
    };
    let exact = text.len() <= 200
        && !text.is_empty()
        && text == text.trim()
        && !text.contains("  ")
        && unquoted(&text) == text;
    exact.then_some(text)
}

/// `text` cut to `max` characters; `Some` with the shown text when it was cut.
fn capped(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        (text.to_owned(), false)
    } else {
        (text.chars().take(max).collect(), true)
    }
}

/// The diff's lines without its file header: the lines before the first `@@` (T50-001).
fn diff_body(diff: &str) -> Vec<&str> {
    let mut in_hunk = !diff.lines().any(|l| l.starts_with("@@")); // no hunk marker: no header
    (diff.lines())
        .filter(|l| {
            in_hunk |= l.starts_with("@@");
            in_hunk
                || !(l.starts_with("---")
                    || l.starts_with("+++")
                    || l.starts_with("Index:")
                    || l.starts_with("===="))
        })
        .collect()
}

/// `+8 −2` of a diff.
fn counts(diff: &str) -> String {
    let (mut add, mut del) = (0, 0);
    for l in diff_body(diff) {
        if l.starts_with('+') {
            add += 1;
        } else if l.starts_with('-') {
            del += 1;
        }
    }
    format!("+{add} {}{del}", theme::glyph(theme::MINUS))
}

/// The harness's own sentence at the value column, wrapped at words.
fn told(g: Grid, label: &str, text: &str) -> Vec<L> {
    let indent = if g.narrow { MARGIN + 4 } else { g.vcol() };
    let avail = g.w.saturating_sub(indent + MARGIN).max(1);
    let mut lines = chrome::wrap(text, avail).into_iter();
    let first = match (g.narrow, label.is_empty()) {
        // the label stands on its own line, or there is none
        (true, true) => String::new(),
        (true, false) => String::new(),
        _ => lines.next().unwrap_or_default(),
    };
    let mut out = if g.narrow && label.is_empty() {
        Vec::new()
    } else {
        field(g, label, &first, Role::Ink)
    };
    out.extend(lines.map(|l| Line::from(vec![pad(indent), styled(l, Role::Ink)])));
    out
}

/// What the person attached is a folder outside the project: its files would be listed.
fn lists(request: &PermissionRequest) -> bool {
    request.permission == keys::EXTERNAL_DIRECTORY
        && (request.metadata.get("filepath").and_then(|p| p.as_str()))
            .is_some_and(|p| p.ends_with('/') || std::path::Path::new(p).is_dir())
}

/// An engine field: label at the margin, the engine's words from the value column.
fn field(g: Grid, label: &str, text: &str, role: Role) -> Vec<L> {
    row(g, None, label, vec![styled(text, role)], Vec::new())
}

impl AppState {
    /// The choices of the front ask, in order (§4.5, §4.10). A question has none: its digits and
    /// keys are on its key row.
    pub(crate) fn choices(&self, request: &PermissionRequest) -> Vec<Choice> {
        let c = |key, word: &str, act| Choice {
            key,
            word: word.to_owned(),
            act,
        };
        if is_question(request) {
            return Vec::new();
        }
        if is_plan(request) {
            let mut out = vec![
                c(
                    "m",
                    "start, asking before edits and commands",
                    Act::Mode(PermissionMode::Manual),
                ),
                c(
                    "e",
                    "start, accepting edits, asking for commands",
                    Act::Mode(PermissionMode::AcceptEdits),
                ),
                c(
                    "a",
                    "start in auto: no asks, the guards stay",
                    Act::Mode(PermissionMode::Auto),
                ),
            ];
            if self.yolo {
                out.push(c(
                    "y",
                    "start in yolo: no asks at all",
                    Act::Mode(PermissionMode::Yolo),
                ));
            }
            out.push(c("r", "keep planning", Act::Reject));
            out.push(c(
                "f",
                "keep planning, and say what to change",
                Act::Feedback,
            ));
            return out;
        }
        // AT6: a snippet is saved or not, a person's own reference read or not: never always.
        if is_snippet(request) {
            return if request.metadata.get("old_text").is_some() {
                vec![
                    c("s", "replace it", Act::Once),
                    c("n", "keep the old one", Act::Reject),
                ]
            } else {
                vec![
                    c("s", "save it", Act::Once),
                    c("n", "don't save", Act::Reject),
                ]
            };
        }
        if is_server_prompt(request) {
            return vec![c("s", "send", Act::Once), c("c", "cancel", Act::Reject)];
        }
        if is_attach(request) {
            let verb = if lists(request) { "list" } else { "read" };
            return vec![
                c("o", &format!("{verb} once"), Act::Once),
                c("r", &format!("don't {verb}"), Act::Reject),
            ];
        }
        let w = words(request);
        let mut out = vec![c("o", w.once, Act::Once)];
        if !request.always.is_empty() {
            out.push(c("a", w.always, Act::Always));
        }
        out.push(c("r", w.reject, Act::Reject));
        out.push(c("f", w.why, Act::Feedback));
        out
    }

    /// Where the selection starts: on "don't" for a permission, so a stray Enter refuses; on
    /// `m` for a plan (§4.10: start, still asking before every edit and command).
    pub(crate) fn safe_choice(&self, request: &PermissionRequest) -> usize {
        self.choices(request)
            .iter()
            .position(|c| c.act == Act::Reject || matches!(c.act, Act::Mode(_)))
            .unwrap_or(0)
    }

    /// The selected choice of the front ask, as last settled.
    pub(crate) fn selected(&self) -> Option<Choice> {
        let request = self.front_request()?;
        let focus = self.ask_focus.as_ref().filter(|f| f.id == request.id)?;
        self.choices(request).get(focus.sel).cloned()
    }

    /// The ask holds the keys: one is open and Tab gave them to it.
    pub(crate) fn ask_has_keys(&self) -> bool {
        let Some(request) = self.front_request() else {
            return false;
        };
        (self.ask_focus.as_ref()).is_some_and(|f| f.id == request.id && f.keys)
    }

    /// Focus (the composer's) and selection for an ask that just came to the front; nothing for
    /// one that already had them, so typing, a paste or an emptied composer never moves the keys.
    pub(crate) fn settle_focus(&mut self) {
        let Some(request) = self.front_request() else {
            self.ask_focus = None;
            return;
        };
        if self.ask_focus.as_ref().is_some_and(|f| f.id == request.id) {
            return;
        }
        self.ask_focus = Some(AskFocus {
            id: request.id.clone(),
            keys: false,
            sel: self.safe_choice(request),
        });
    }

    /// Move the selection by `step` among the choices drawn now: the approving ones only once
    /// the ask's end has been shown.
    pub(crate) fn move_choice(&mut self, step: isize) {
        let Some(request) = self.front_request() else {
            return;
        };
        let shown = self.dialog_end_shown();
        let choices = self.choices(request);
        let Some(f) = self.ask_focus.as_mut() else {
            return;
        };
        let mut i = f.sel as isize;
        loop {
            i += step;
            if i < 0 || i >= choices.len() as isize {
                return;
            }
            if shown || !choices[i as usize].act.approves() {
                f.sel = i as usize;
                return;
            }
        }
    }

    /// The form of an ask: what it is, what runs or is sent, what `always` would allow.
    fn form(&self, request: &PermissionRequest, g: Grid) -> Form {
        let wait = || styled("waits for you", Role::Attn);
        let more = self.open_requests();
        let of = |spans: &mut Vec<Span<'static>>| {
            if more > 1 {
                let dot = theme::glyph(theme::SEP);
                spans.push(styled(format!(" {dot} 1 of {more}"), Role::Quiet));
            }
        };
        let mark = || Some(styled(theme::glyph(theme::WAIT), Role::Attn));
        // §10.2: the line `Question: …` under the form says this, but not how many wait
        let state = |verb: &str, value: Vec<Span<'static>>, only: bool| {
            if theme::reader() && more == 1 && !only {
                Vec::new()
            } else {
                row(g, mark(), verb, value, Vec::new())
            }
        };
        let mut head = vec![Line::default()];
        let mut region = Vec::new();
        let mut tail = Vec::new();
        let meta = &request.metadata;
        let text = |k: &str| meta.get(k).and_then(|v| v.as_str());

        if is_plan(request) {
            let plan = text("plan").unwrap_or_default();
            let n = plan.lines().count();
            let unit = if n == 1 { "line" } else { "lines" };
            let dot = theme::glyph(theme::SEP);
            let mut value = vec![
                styled("ready", Role::Attn),
                styled(
                    format!(
                        " {dot} the plan above, {n} {unit} {dot} nothing changed while planning"
                    ),
                    Role::Quiet,
                ),
            ];
            of(&mut value);
            head.extend(state("plan", value, false));
            if !theme::reader() {
                region = self.plan_rows(request, g);
            }
            return Form { head, region, tail };
        }

        if is_question(request) {
            let mut value = vec![styled("a question for you", Role::Attn)];
            of(&mut value);
            head.extend(state("ask", value, false));
            if theme::reader() {
                return Form { head, region, tail };
            }
            let (question, cut) = capped(text("question").unwrap_or_default(), QUESTION_MAX);
            region.extend(quote(g, "", &visible(&question), false));
            if cut {
                region.extend(field(
                    g,
                    "cut",
                    &format!(
                        "the question is longer; its first {QUESTION_MAX} characters are shown"
                    ),
                    Role::Attn,
                ));
            }
            let options = question_options(request);
            for (i, option) in options.iter().enumerate() {
                let (shown, cut) = capped(option, OPTION_MAX);
                region.extend(quoted(
                    g,
                    None,
                    &(i + 1).to_string(),
                    &visible(&shown),
                    false,
                ));
                if cut {
                    region.extend(field(
                        g,
                        "cut",
                        &format!("the first {OPTION_MAX} characters; choosing sends it whole"),
                        Role::Attn,
                    ));
                }
            }
            if !options.is_empty() {
                tail.extend(field(g, "or", "write your own answer", Role::Ink));
            }
            return Form { head, region, tail };
        }

        if is_snippet(request) {
            let old = text("old_text");
            let mut value = vec![wait()];
            of(&mut value);
            let verb = if old.is_some() { "replace" } else { "snippet" };
            head.extend(row(g, mark(), verb, value, Vec::new()));
            let name = text("name").unwrap_or_default();
            head.extend(code(g, "name", &format!("/{}", visible(name))));
            let does = text("description").unwrap_or_default();
            let was = text("old_description").unwrap_or(does);
            if does != was {
                head.extend(quoted(g, None, "was", &visible(was), false));
            }
            if !does.is_empty() && (old.is_none() || does != was) {
                head.extend(quoted(g, None, "does", &visible(does), false));
            }
            if let Some(old) = old {
                region.extend(quoted(g, None, "now", &lines_visible(old), false));
            }
            let label = if old.is_some() { "new" } else { "text" };
            let new = text("text").unwrap_or_default();
            region.extend(quoted(g, None, label, &lines_visible(new), false));
            // the engine's sentence (`because`), its name only when it is one
            let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            let by = if plain {
                format!("/{name}")
            } else {
                "its name".to_owned()
            };
            let what = format!(
                "The agent wrote this. When you send it with {by}, the agent follows it as if you had typed it."
            );
            tail.extend(told(g, "", &what));
            tail.push(Line::default());
            return Form { head, region, tail };
        }

        if is_server_prompt(request) {
            let mut value = vec![styled("this as your message?", Role::Attn)];
            of(&mut value);
            head.extend(row(g, mark(), "send", value, Vec::new()));
            // the config's name, checked by the engine; anything else is not the engine's to say
            let server = text("server").unwrap_or_default();
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            let who = match server {
                "" => "The server".to_owned(),
                s if s.chars().all(plain) => format!("The server {s}"),
                _ => "The server".to_owned(),
            };
            let what =
                format!("{who} wrote it, not you. The agent follows it as if you had typed it.");
            head.extend(told(g, "", &what));
            let sent = text("text").unwrap_or_default();
            region.extend(quoted(g, None, "text", &lines_visible(sent), false));
            tail.push(Line::default());
            return Form { head, region, tail };
        }

        if is_attach(request) {
            let list = lists(request);
            let mut value = vec![wait()];
            of(&mut value);
            let verb = if list { "list" } else { "read" };
            head.extend(row(g, mark(), verb, value, Vec::new()));
            let paths = match text("filepath") {
                Some(path) => vec![path],
                None => request.patterns.iter().map(String::as_str).collect(),
            };
            let shown: Vec<String> = (paths.iter())
                .map(|p| visible(&crate::attach::home_short(p)))
                .collect();
            region.extend(code(g, "path", &shown.join("\n")));
            let outside = request.permission == keys::EXTERNAL_DIRECTORY;
            let why = if list {
                "outside the project; you attached it. The agent would get a list of its files"
            } else if outside {
                "outside the project; you attached it. What it says would go to the model and stay in this session"
            } else if paths.iter().any(|p| hae_config::guarded_read(p)) {
                "usually holds secrets; what it says would go to the model and stay in this session"
            } else {
                "you attached it; what it says would go to the model and stay in this session"
            };
            tail.extend(told(g, "why", why));
            tail.push(Line::default());
            return Form { head, region, tail };
        }

        let w = words(request);
        let mut value = vec![wait()];
        let web = matches!(
            request.permission.as_str(),
            keys::WEB_SEARCH | keys::WEBFETCH
        );
        if web {
            let what = if request.permission == keys::WEB_SEARCH {
                "a search"
            } else {
                "a request"
            };
            value[0] = styled(
                format!("waits for you: {what} leaves this machine"),
                Role::Attn,
            );
        }
        if let Some(diff) = text("diff") {
            let dot = theme::glyph(theme::SEP);
            value.push(styled(format!(" {dot} {}", counts(diff)), Role::Quiet));
        }
        of(&mut value);
        head.extend(state(&w.verb, value, web));
        // SUBAGENTS §7.2, S9 (SA7a W8): an ask from a subagent names it; the label is model
        // text, quoted, cut at 60
        let child = self.child_of(request);
        if let Some((agent, label)) = &child {
            let dot = theme::glyph(theme::SEP);
            // a quote of theirs would end the harness's quotes early (T82-007, T87-010)
            let unquoted = |s: &str| one_quote(&visible(s).replace(quote_like, "'"));
            let label = chrome::cut(&unquoted(label), 60);
            let value = vec![
                styled("subagent ", Role::Ink),
                styled(
                    chrome::cut(&unquoted(agent), chrome::LABEL - 1),
                    Role::Strong,
                ),
                styled(format!(" {dot} \"{label}\""), Role::Ink),
            ];
            head.extend(row(g, None, "from", value, Vec::new()));
        }
        // a subagent's "always" is its own, empty, and ends with it (§6.4, S5; SA7a W10)
        let scope = if child.is_some() {
            "until this subagent ends"
        } else {
            "for this chat"
        };

        let trust = trust_lines(request);
        if let Some(items) = &trust {
            // A project item: everything about it is the project's text, so all of it is quoted.
            region.extend(code(g, "item", &items.join("\n")));
            region.extend(code(
                g,
                "runs",
                &lines_visible(&request.patterns.join("\n")),
            ));
        } else {
            let spoken = spoken_object(request);
            if let Some(path) = text("filepath").filter(|p| spoken.as_deref() != Some(*p)) {
                head.extend(code(g, "file", &visible(path)));
            }
            if let Some(mcp) = meta.get("mcp") {
                let get = |k: &str| mcp.get(k).and_then(|v| v.as_str()).unwrap_or_default();
                head.extend(code(g, "server", &visible(get("server"))));
                head.extend(code(g, "tool", &visible(get("tool"))));
            }
            let mut what = false;
            if request.permission == keys::BASH && spoken.is_some() {
                what = true;
            } else if let Some(command) = text("command") {
                region.extend(code(g, "runs", &lines_visible(command)));
                what = true;
            } else if request.permission == keys::BASH {
                region.extend(code(
                    g,
                    "runs",
                    &lines_visible(&request.patterns.join("\n")),
                ));
                what = true;
            }
            if let Some(diff) = text("diff") {
                let body: Vec<String> = diff_body(diff).into_iter().map(diff_visible).collect();
                region.extend(quoted(g, None, "diff", &body.join("\n"), true));
                what = true;
            }
            if let Some(args) = meta.get("arguments").filter(|a| !a.is_null()) {
                let pretty = serde_json::to_string_pretty(args).unwrap_or_default();
                region.extend(code(g, "args", &lines_visible(&pretty)));
                what = true;
            }
            if let Some(query) = text("query") {
                region.extend(quoted(g, None, "query", &visible(query), false));
                what = true;
            }
            if let Some(url) = text("url") {
                region.extend(code(g, "url", &visible(url)));
                what = true;
            }
            // A command that runs a file of an approved installed skill (TR4 §4.7), or a skill
            // not the person's own: which skill, its file, the file's first lines.
            for script in meta
                .get("skill_scripts")
                .and_then(|s| s.as_array())
                .into_iter()
                .flatten()
            {
                let get = |k: &str| script.get(k).and_then(|v| v.as_str()).unwrap_or_default();
                region.extend(code(g, "skill", &visible(get("skill"))));
                region.extend(code(g, "file", &visible(get("file"))));
                let head_lines: Vec<String> = (script.get("head").and_then(|h| h.as_array()))
                    .into_iter()
                    .flatten()
                    .map(|l| visible(l.as_str().unwrap_or_default()))
                    .collect();
                if !head_lines.is_empty() {
                    region.extend(code(g, "begins", &head_lines.join("\n")));
                }
                what = true;
            }
            // T54-016: a command that runs a file this session wrote with no ask says so.
            if let Some(written) = text("written") {
                region.extend(code(g, "note", &lines_visible(written)));
            }
            // T54-022: an ask says why it is asked, in the engine's words.
            if let Some(because) = text("because") {
                region.extend(code(g, "because", &lines_visible(because)));
            }
            if !what {
                region.extend(code(g, "for", &lines_visible(&request.patterns.join("\n"))));
            }
            // T70-003: what the child is told, not only the label the model wrote for it.
            if request.permission == keys::TASK
                && let Some(brief) = text("brief")
            {
                region.extend(quoted(g, None, "brief", &visible(brief), false));
                if let Some(more) = meta.get("brief_more").and_then(|m| m.as_u64()) {
                    let cut = format!("cut here: {more} more characters not shown");
                    region.extend(field(g, "", &cut, Role::Attn));
                }
            }
            if request.permission == keys::BASH
                && let Some(why) = text("description").filter(|d| !d.trim().is_empty())
            {
                tail.extend(quoted(g, None, "why", &visible(why), false));
            }
            // WE12 (WEB-ENGINE.md §1.5): the hosts a search's plan contacts, the engine's values.
            if request.permission == keys::WEB_SEARCH
                && let Some(hosts) = meta.get("hosts").and_then(|h| h.as_array())
                && !hosts.is_empty()
            {
                let hosts: Vec<String> = hosts
                    .iter()
                    .filter_map(|h| h.as_str())
                    .map(visible)
                    .collect();
                tail.extend(field(g, "contacts", &hosts.join(", "), Role::Ink));
            }
            if request.permission == keys::WEB_SEARCH {
                tail.extend(field(g, "sends", "the query; no file, no key", Role::Ink));
            }
        }
        if !request.always.is_empty() {
            if request.always.iter().all(|p| p == "*") {
                let any = format!("would allow {} {scope}", w.any);
                tail.extend(field(g, "always", &any, Role::Ink));
            } else {
                // The rule is derived from the model's call: quoted, never on the choices row.
                let what = format!("would allow, {scope}:");
                tail.extend(field(g, "always", &what, Role::Ink));
                tail.extend(code(g, "", &lines_visible(&request.always.join("\n"))));
            }
        }
        Form { head, region, tail }
    }

    /// The plan's choices as a vertical list (§4.10): the key in the label column, the lit cell
    /// on the selected row while the ask has the keys; the approving rows quiet until they act.
    fn plan_rows(&self, request: &PermissionRequest, g: Grid) -> Vec<L> {
        let focus = self.ask_has_keys() && self.feedback.is_none();
        let sel = self
            .ask_focus
            .as_ref()
            .filter(|f| f.id == request.id)
            .map(|f| f.sel);
        let live = self.approve_live();
        let kw = if g.narrow { 3 } else { chrome::LABEL };
        let mut out = Vec::new();
        for (i, c) in self.choices(request).iter().enumerate() {
            let selected = sel == Some(i);
            let right = if selected && focus && !g.narrow {
                vec![styled("enter", Role::Quiet)]
            } else {
                Vec::new()
            };
            let role = match () {
                _ if c.act.approves() && !live => Role::Quiet,
                _ if selected => Role::Strong,
                _ => Role::Ink,
            };
            let room =
                g.w.saturating_sub(2 * MARGIN + 2 + kw + if right.is_empty() { 0 } else { 6 })
                    .max(1);
            for (j, l) in chrome::wrap(&c.word, room).into_iter().enumerate() {
                let mut spans = if j == 0 {
                    lead(selected && focus)
                } else {
                    vec![pad(MARGIN)]
                };
                spans.push(pad(2));
                let key = if j == 0 { c.key } else { "" };
                spans.push(styled(chrome::pad_to(key, kw), Role::Strong));
                spans.push(styled(l, role));
                out.push(lr(
                    spans,
                    if j == 0 { right.clone() } else { Vec::new() },
                    g.w,
                ));
            }
        }
        out
    }

    /// The row where the ask's keys go (§4.5): its choices, the selected one reversed, the lit
    /// cell when the ask has the keys; `tab` at the right when the composer has them; why the
    /// approving keys do not act yet. The feedback editor takes its place while open.
    pub(crate) fn keys_row(&self, request: &PermissionRequest, g: Grid) -> Vec<L> {
        let focus = self.ask_has_keys();
        if theme::reader() {
            // the empty composer says it itself
            if !focus && self.input.is_empty() {
                return Vec::new();
            }
            let text = self.spoken_keys(request, self.dialog_end_shown());
            return (spoken_wrap(g, &text).into_iter().enumerate())
                .map(|(i, l)| {
                    let mut spans = lead(focus && i == 0);
                    spans.push(styled(l, Role::Ink));
                    Line::from(spans)
                })
                .collect();
        }
        if let Some(fb) = &self.feedback {
            let label = if is_plan(request) {
                "what to change: "
            } else if is_question(request) {
                "your answer: "
            } else {
                "why not: "
            };
            let mut left = lead(focus);
            left.push(styled(label, Role::Quiet));
            left.push(styled(fb.clone(), Role::Ink));
            let dot = theme::glyph(theme::SEP);
            let right = vec![styled(format!("enter sends {dot} esc back"), Role::Quiet)];
            return vec![lr(left, right, g.w)];
        }
        let shown = self.dialog_end_shown();
        let live = self.approve_live();
        let e = theme::glyph(theme::ELLIPSIS);
        let note = if shown && !live {
            Some(if self.keys_restarted_wait() {
                format!("release the keys{e}")
            } else {
                format!("wait{e}")
            })
        } else {
            None
        };
        let mut items: Vec<(String, String, bool, Role)> = Vec::new();
        let sel = self
            .ask_focus
            .as_ref()
            .filter(|f| f.id == request.id)
            .map(|f| f.sel);
        if is_plan(request) {
            let dot = theme::glyph(theme::SEP);
            let arrows = theme::glyph(ARROWS);
            let hint = format!("{arrows} choose {dot} enter starts {dot} f say what to change");
            items.push((String::new(), hint, false, Role::Quiet));
        } else if is_question(request) {
            let n = question_options(request).len();
            let role = if live || !shown {
                Role::Ink
            } else {
                Role::Quiet
            };
            match n {
                0 => {}
                1 => items.push(("1".into(), "choose".into(), false, role)),
                n => items.push((format!("1-{n}"), "choose".into(), false, role)),
            }
            items.push(("w".into(), "write an answer".into(), false, Role::Ink));
            items.push(("r".into(), "skip, end the turn".into(), false, Role::Ink));
        } else {
            for (i, c) in self.choices(request).into_iter().enumerate() {
                // The approving choices appear once the whole ask has been on screen.
                if c.act.approves() && !shown {
                    continue;
                }
                let role = if c.act.approves() && !live {
                    Role::Quiet
                } else {
                    Role::Ink
                };
                items.push((c.key.into(), c.word, sel == Some(i), role));
            }
        }
        let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
        let mut cur = lead(focus && !is_plan(request));
        let mut used = false;
        for (k, word, selected, role) in items {
            let item_w = k.width() + usize::from(!k.is_empty()) + word.width();
            if used && chrome::width(&cur) + 3 + item_w > g.w.saturating_sub(MARGIN) {
                rows.push(std::mem::replace(&mut cur, lead(false)));
                used = false;
            }
            if used {
                cur.push(pad(3));
            }
            used = true;
            let (kr, wr) = if selected {
                (Role::Sel, Role::Sel)
            } else if role == Role::Quiet {
                (Role::Quiet, Role::Quiet)
            } else {
                (Role::Strong, role)
            };
            if !k.is_empty() {
                cur.push(styled(k, kr));
                cur.push(styled(" ", wr));
            }
            cur.push(styled(chrome::cut(&word, g.inner()), wr));
        }
        // Without the keys, how to reach the ask is what the row says; with them, why it waits.
        let right: Vec<Span<'static>> = match (note, focus) {
            (_, false) => vec![styled("tab", Role::Strong), styled(" to answer", Role::Ink)],
            (Some(n), true) => vec![styled(n, Role::Attn)],
            (None, true) => Vec::new(),
        };
        rows.push(cur);
        let last = rows.pop().unwrap_or_default();
        let mut out: Vec<L> = rows.into_iter().map(Line::from).collect();
        if right.is_empty() || chrome::width(&last) + chrome::width(&right) + MARGIN < g.w {
            out.push(lr(last, right, g.w));
        } else {
            out.push(Line::from(last));
            out.push(lr(vec![pad(MARGIN)], right, g.w));
        }
        out
    }

    /// The most rows the key row can take for this ask at this width (its note included), so
    /// the composer's place can be sized before the frame decides what is live.
    pub(crate) fn keys_row_height(&self, request: &PermissionRequest, g: Grid) -> usize {
        if theme::reader() {
            let rows = |shown| spoken_wrap(g, &self.spoken_keys(request, shown)).len();
            return rows(true).max(rows(false));
        }
        // Measured with every choice drawn and the longest note: never shorter than a frame.
        let items: Vec<String> = if is_plan(request) || self.feedback.is_some() {
            return 1;
        } else if is_question(request) {
            vec![
                "1-4 choose".into(),
                "w write an answer".into(),
                "r skip, end the turn".into(),
            ]
        } else {
            self.choices(request)
                .iter()
                .map(|c| format!("{} {}", c.key, chrome::cut(&c.word, g.inner())))
                .collect()
        };
        let mut rows = 1;
        let mut used = MARGIN;
        let mut first = true;
        for it in items {
            let w = it.width();
            if !first && used + 3 + w > g.w.saturating_sub(MARGIN) {
                rows += 1;
                used = MARGIN;
                first = true;
            }
            used += if first { w } else { 3 + w };
            first = false;
        }
        if used + "release the keys…".width() + 2 * MARGIN >= g.w {
            rows += 1;
        }
        rows
    }

    /// The ask's lines at the live end and its key row. `max` is the room above the gap row;
    /// `in_composer`: the key row stands in the composer's place (the ask has the keys and the
    /// composer is empty), else under the form. Records what this frame shows (`DialogView`): a
    /// tall form scrolls in place, and the choice waits until its last line has been drawn.
    pub(crate) fn ask_lines(
        &mut self,
        request: &PermissionRequest,
        g: Grid,
        max: usize,
        in_composer: bool,
    ) -> (Vec<L>, Vec<L>) {
        let now = (self.clock)();
        let previous = self.dialog_view.take().filter(|v| v.id == request.id);
        if previous.is_none() {
            self.dialog_scroll = 0;
        }
        let wait = previous
            .as_ref()
            .map_or_else(|| self.must_wait(), |v| v.wait);
        let keys_h = if in_composer {
            0
        } else {
            self.keys_row_height(request, g)
        };
        let room = max.saturating_sub(keys_h);
        let Form {
            mut head,
            region,
            mut tail,
        } = self.form(request, g);
        let reader = theme::reader();
        if reader {
            head.retain(|l| l.width() > 0);
            tail.retain(|l| l.width() > 0);
            tail.extend(
                (spoken_wrap(g, &self.spoken_question(request)).into_iter())
                    .map(|l| Line::from(styled(l, Role::Ink))),
            );
        }
        let (lines, window, at_end) = self.fit(g, head, region, tail, room);
        let too_small = window == 0 && !at_end;
        let seen = at_end || (!too_small && previous.as_ref().is_some_and(|v| v.seen));
        // The wait runs from the first frame of an unbroken run that drew the end (T35-001).
        let since = at_end.then(|| previous.as_ref().and_then(|v| v.since).unwrap_or(now));
        self.dialog_view = Some(DialogView {
            id: request.id.clone(),
            room: window,
            seen,
            since,
            wait,
        });
        // Redrawn on the next tick so the key row changes when the keys go live.
        self.dirty |= at_end && !self.approve_live() && !reader;
        // The plan's rows are drawn with what this frame made live.
        let lines = if reader {
            crate::transcript::linear(lines)
        } else if is_plan(request) && !too_small {
            let Form { head, region, tail } = self.form(request, g);
            self.fit(g, head, region, tail, room).0
        } else {
            lines
        };
        let keys = self.keys_row(request, g);
        if in_composer {
            (lines, keys)
        } else {
            ([lines, keys].concat(), Vec::new())
        }
    }

    /// §10.2: the ask as one line: what it asks, then every choice with its key. What is too long or too
    /// odd to stand between quotes is above it, behind the gutter.
    fn spoken_question(&self, request: &PermissionRequest) -> String {
        let text = |k: &str| request.metadata.get(k).and_then(|v| v.as_str());
        let object = spoken_object(request);
        let does = words(request);
        let does = does.once.strip_suffix(" once").unwrap_or(does.once);
        let what = if is_plan(request) {
            "start the plan above?".to_owned()
        } else if is_question(request) {
            let (question, cut) = capped(text("question").unwrap_or_default(), QUESTION_MAX);
            let more = if cut { " (it is longer)" } else { "" };
            format!("\"{}\"{more}", unquoted(&question))
        } else if is_snippet(request) && text("old_text").is_some() {
            "replace the snippet above?".to_owned()
        } else if is_snippet(request) {
            "save the snippet above?".to_owned()
        } else if is_server_prompt(request) {
            "send the text above as your message?".to_owned()
        } else if is_attach(request) {
            let verb = if lists(request) { "list" } else { "read" };
            format!("{verb} the path above?")
        } else if let Some(object) = object {
            let does = if request.permission == keys::BASH {
                does.to_owned()
            } else {
                visible(&request.permission)
            };
            format!("{does} \"{object}\"?")
        } else {
            format!("{does} what is shown above?")
        };
        let choices = self.spoken_choices(request);
        let sep = if choices.iter().any(|(_, w)| w.contains(',')) {
            "; "
        } else {
            ", "
        };
        let choices: Vec<String> = choices.iter().map(|(k, w)| format!("{k} {w}")).collect();
        format!("Question: {what} Choices: {}.", choices.join(sep))
    }

    /// The choices in words, each with the key that takes it: a digit where digits answer.
    fn spoken_choices(&self, request: &PermissionRequest) -> Vec<(String, String)> {
        let own = |k: &str, w: &str| (k.to_owned(), w.to_owned());
        if is_question(request) {
            let options = question_options(request);
            let mut out: Vec<(String, String)> = (options.iter().enumerate())
                .map(|(i, o)| {
                    let (shown, cut) = capped(o, OPTION_MAX);
                    let more = if cut { " (it is longer)" } else { "" };
                    (
                        (i + 1).to_string(),
                        format!("\"{}\"{more}", unquoted(&shown)),
                    )
                })
                .collect();
            out.push(own("w", "write your own answer"));
            out.push(own("r", "skip and end the turn"));
            return out;
        }
        let digits = !(is_plan(request)
            || is_snippet(request)
            || is_server_prompt(request)
            || is_attach(request));
        (self.choices(request).into_iter())
            .filter_map(|c| {
                Some(match c.act {
                    Act::Once if digits => own("1", "once"),
                    Act::Always if digits => own("2", "always"),
                    Act::Reject if digits => own("3", "no"),
                    Act::Feedback if digits => return None,
                    _ => own(c.key, &c.word),
                })
            })
            .collect()
    }

    /// The line that stands still while an ask waits: which keys answer it, and what has to come
    /// first (Tab, the rest of a tall ask).
    pub(crate) fn spoken_keys(&self, request: &PermissionRequest, shown: bool) -> String {
        if let Some(fb) = &self.feedback {
            let label = if is_plan(request) {
                "What to change"
            } else if is_question(request) {
                "Your answer"
            } else {
                "Why not"
            };
            return format!("{label}, Enter sends, Escape goes back: {fb}");
        }
        let choices = self.spoken_choices(request);
        let mut keys: Vec<&str> = choices.iter().map(|(k, _)| k.as_str()).collect();
        let last = keys.pop().unwrap_or_default();
        let keys = format!("{} or {last}", keys.join(", "));
        if !self.ask_has_keys() {
            return if self.input.is_empty() {
                format!("Waiting for your answer: press Tab, then {keys}.")
            } else {
                format!("To answer, press Tab, then {keys}.")
            };
        }
        if !shown {
            return format!("Page Down reads on. After the last line: {keys}.");
        }
        let mut out = format!("Waiting for your answer: {keys}.");
        // Enter takes the choice the arrows moved to: said unless it refuses
        if let Some(c) = self.selected().filter(|c| c.act != Act::Reject) {
            out += &format!(" Enter: {}.", c.word);
        }
        out
    }

    /// The form in `room` rows: whole when it fits; else its quoted region in a window with the
    /// engine's `lines a-b of n` under it (the whole form in the window when even the fixed
    /// lines do not leave room); else one line saying the terminal is too small. Returns the
    /// lines, the window's height (0 when not windowed) and whether the last line is drawn.
    fn fit(
        &mut self,
        g: Grid,
        head: Vec<L>,
        region: Vec<L>,
        tail: Vec<L>,
        room: usize,
    ) -> (Vec<L>, usize, bool) {
        if g.w > 0 && head.len() + region.len() + tail.len() <= room {
            return ([head, region, tail].concat(), 0, true);
        }
        let n_all = head.len() + region.len() + tail.len();
        // the taller of the two markers, with the widest numbers
        let marker_h = (self.marker(g, n_all, n_all - 1, n_all).len())
            .max(self.marker(g, n_all, n_all, n_all).len());
        let (pre, body, post) = if room >= head.len() + tail.len() + marker_h + MIN_WINDOW {
            (head, region, tail)
        } else {
            (Vec::new(), [head, region, tail].concat(), Vec::new())
        };
        let window = room.saturating_sub(pre.len() + post.len() + marker_h);
        if g.w == 0 || window < MIN_WINDOW {
            let text = "the terminal is too small to show this ask; enlarge it to decide";
            let lines = chrome::wrap(text, g.inner().max(1))
                .into_iter()
                .map(|l| Line::from(vec![pad(MARGIN), styled(l, Role::Attn)]))
                .take(room.max(1))
                .collect();
            return (lines, 0, false);
        }
        let n = body.len();
        let top = self.dialog_scroll.min(n - window);
        self.dialog_scroll = top;
        let below = n - (top + window);
        let mut out = pre;
        out.extend(body.into_iter().skip(top).take(window));
        out.extend(self.marker(g, top + 1, top + window, n));
        out.extend(post);
        (out, window, below == 0)
    }

    /// The engine's line under a window: which lines are shown and what the choice waits for.
    fn marker(&self, g: Grid, a: usize, b: usize, n: usize) -> Vec<L> {
        let dot = theme::glyph(theme::SEP);
        let (text, role) = if b < n {
            let what = match self.front_request() {
                Some(r) if is_snippet(r) => "saving",
                Some(r) if is_server_prompt(r) => "sending",
                _ => "the choice",
            };
            (
                format!("lines {a}-{b} of {n} {dot} pgdn scrolls; {what} waits for the last line"),
                Role::Attn,
            )
        } else {
            (
                format!("lines {a}-{b} of {n} {dot} pgup scrolls back"),
                Role::Quiet,
            )
        };
        let indent = if g.narrow { MARGIN + 4 } else { g.vcol() };
        chrome::wrap(&text, g.w.saturating_sub(indent + MARGIN).max(1))
            .into_iter()
            .map(|l| Line::from(vec![pad(indent), styled(l, role)]))
            .collect()
    }
}

/// T90-007: a look-alike of `'` (`confusables.txt`: the apostrophe, the modifier letters prime,
/// apostrophe and acute accent, the acute and grave accents, the saltillo).
fn single_quote_like(c: char) -> bool {
    matches!(
        c,
        '\'' | '`' | '\u{b4}' | '\u{2b9}' | '\u{2bc}' | '\u{2ca}' | '\u{a78c}'
    )
}

/// T90-007: two or more look-alikes of `'` in a row read as `"`: each run becomes one `'` (also a
/// run [`quote_like`]'s replacement made).
pub(crate) fn one_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0;
    for c in text.chars() {
        if single_quote_like(c) {
            run += 1;
            if run == 1 {
                out.push(c);
            } else if run == 2 {
                out.pop();
                out.push('\'');
            }
        } else {
            run = 0;
            out.push(c);
        }
    }
    out
}

/// T87-010: a character drawn as a double quote, or close enough to read as one: Unicode's opening
/// and closing quotation marks (`Pi`, `Pf`), the low and reversed ones, primes, ditto marks,
/// gershayim, the double acute, modifier letters and combining marks of that shape, ornament and
/// CJK quotes, fullwidth quotes. The page's `childLabel` replaces the same.
// shortcut: a list of shapes, not of what a font draws; a font that draws another character as
// `"` is not covered (the label also has its own style in the page).
pub(crate) fn quote_like(c: char) -> bool {
    matches!(c,
        '"' | '\u{a8}' | '\u{ab}' | '\u{bb}' | '\u{2ba}' | '\u{2dd}' | '\u{2ee}'
        | '\u{2f5}'..='\u{2f6}' | '\u{30b}' | '\u{30e}' | '\u{5f2}'..='\u{5f4}' | '\u{1cd3}'
        | '\u{2018}'..='\u{201f}' | '\u{2032}'..='\u{2037}' | '\u{2039}'..='\u{203a}'
        | '\u{2057}' | '\u{275b}'..='\u{2760}' | '\u{2e02}'..='\u{2e05}'
        | '\u{2e09}'..='\u{2e0a}' | '\u{2e0c}'..='\u{2e0d}' | '\u{2e1c}'..='\u{2e1d}'
        | '\u{2e20}'..='\u{2e21}' | '\u{2e42}' | '\u{3003}' | '\u{301d}'..='\u{301f}'
        | '\u{ff02}' | '\u{ff07}' | '\u{1f676}'..='\u{1f678}')
}
