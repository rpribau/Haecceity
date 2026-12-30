//! AT6 (docs/design/ATTACH-STEER-IMAGES.md §5.2, §8.2, §9.5): what goes with the next message, the
//! `@` completion, the snippets and the steers of the terminal, drawn to the approved mock
//! (`docs/design/tui-mock/attach-*`). Notes: docs/design/notes/AT6.md.
//!
//! The screen opens no file: it looks at a path (`metadata`), and asks the engine (`/attach find`,
//! `/attach folder`, `/snippet`) for the rest, one question at a time, from the tick. Every name of
//! a file, a page or a snippet goes through `visible`.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};
use hae_protocol::text::visible_lines;
use hae_protocol::{AgentEvent, AttachKind, AttachRef, Attached, McpStatus, Op, Picture};
use ratatui::text::{Line, Span};
use ratatui_textarea::CursorMove;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::app::{APPROVE_WAIT, AppState, Block, new_input};
use crate::chrome::{self, Grid, L, LABEL, MARGIN, lead, lr, pad, pad_to, quoted, styled};
use crate::render::visible;
use crate::theme::{self, Glyph, Role};

/// What one message carries at most (`hae_core::attach`).
const MOST: usize = 10;
/// A text file gives the model its first 50 KB (the `read` tool's limit).
const TEXT_LIMIT: u64 = 50 * 1024;
/// A question the engine has not answered by now is given up, so the next one is asked.
const PATIENCE: Duration = Duration::from_secs(10);
/// The finder's first walk is still running: asked again after this.
const LOOKING: Duration = Duration::from_millis(200);
/// The map still reads the folder: asked again after this.
const READING: Duration = Duration::from_secs(1);
/// Lines of each text the replace question shows.
const REPLACE_LINES: usize = 6;
/// Pictures drawn under a folded group of reads.
const PICTURES: usize = 6;
const TIMES: Glyph = Glyph("×", "x");
/// The engine's answer to a steer where no person drives it (`hae_core::steer`).
pub(crate) const STEER_REFUSED: &str = "steer is a person's act: not taken here";
/// The result of a call the steer came before (`hae_core::steer`).
pub(crate) const NOT_RUN: &str = "Not run: the person redirected the turn.";

/// One thing that goes with the next message.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Thing {
    pub(crate) reference: AttachRef,
    pub(crate) kind: AttachKind,
    bytes: u64,
    /// The name of a server's resource, whose reference is no path (MP2).
    resource: Option<String>,
}

impl Thing {
    fn name(&self) -> &str {
        if let Some(name) = &self.resource {
            return name;
        }
        match &self.reference {
            AttachRef::Path { path } => path,
            AttachRef::Url { url } => url,
            AttachRef::Upload { id } => id,
        }
    }

    /// Its last name, or a page's host.
    fn short(&self) -> &str {
        let name = self.name();
        match self.kind {
            AttachKind::Url => host(name),
            _ if self.resource.is_some() => name,
            _ => {
                let trimmed = name.trim_end_matches('/');
                trimmed.rfind('/').map_or(name, |i| &name[i + 1..])
            }
        }
    }
}

/// A question to the engine, sent from the tick.
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    Find(String),
    /// `@<server>:<filter>` as typed.
    Resources(String),
    Folder(String),
    /// `/snippet <args>` and what its answer is for.
    Snippet(String, Want),
}

#[derive(Clone, Debug, PartialEq)]
enum Want {
    /// The person typed it: the answer is shown.
    Typed,
    /// `/snippet edit`: the text goes to the editor behind `/snippet save <name>`.
    Edit,
    /// Chosen in the palette: its text goes to the editor, which still holds this line.
    Fill(String),
    /// The text a `save` would replace: `(name, what was typed after the name)`.
    Compare(String, String),
}

/// `Replace /<name>?`: Enter replaces, Esc keeps.
struct Replace {
    name: String,
    /// What was typed after the name: options, then the text.
    rest: String,
    old: String,
    since: Instant,
}

/// The finder's last answer.
#[derive(Default)]
struct Found {
    text: String,
    rows: Vec<Row>,
    looking: bool,
    /// Why there is nothing to choose, of a server's resources.
    why: Option<String>,
}

#[derive(Clone)]
struct Row {
    path: String,
    fact: Fact,
    /// What a server's resource is attached as; `path` is its name.
    resource: Option<Thing>,
}

/// How many or how big, and a word on it; joined where it is drawn.
type Fact = (String, &'static str);

#[derive(Default)]
pub(crate) struct Attach {
    items: Vec<Thing>,
    /// `/attach` listed them: the line only counts.
    listed: bool,
    /// What the engine said of a folder, by its path as typed.
    facts: HashMap<String, Fact>,
    asks: VecDeque<Ask>,
    open: Option<(Ask, Instant)>,
    /// Folders the map still reads, and when to ask again.
    again: Vec<(String, Instant)>,
    found: Option<Found>,
    /// The text last asked for, and when it is asked again while the engine still looks.
    looked: Option<(String, Option<Instant>)>,
    selected: usize,
    /// Esc closed the completion of exactly this word.
    dismissed: Option<String>,
    /// The last frame drew the completion, so its keys act.
    pub(crate) drawn: bool,
    /// Steers sent and not applied yet, in order.
    pub(crate) steers: VecDeque<String>,
    replace: Option<Replace>,
    /// `/snippet delete <name>` as typed: Enter on the same line deletes.
    delete: Option<String>,
    /// A snippet's text was put in the editor and not sent yet.
    filled: bool,
    /// A message was sent whose references the engine reads before its turn starts.
    pub(crate) resolving: bool,
    /// The page it waits for.
    fetching: Option<String>,
}

/// A block of the transcript that is not a turn's text or work.
pub(crate) enum Panel {
    /// A command of the screen, as typed: a heading, no turn.
    Said(String),
    /// `/attach`: name and facts.
    List(Vec<(String, Fact)>),
    Refused {
        what: &'static str,
        said: &'static str,
        name: Option<String>,
        why: String,
    },
    Snippets(Vec<Value>),
    Snippet(Value),
    /// What the engine made of a message's attachments: rows right under the message.
    Sent(Vec<Attached>),
    Steered(String),
    /// A steer that came after its turn's end.
    NextMessage,
    /// CB2: what `/copy` did.
    Copied(String),
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

fn is_page(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && !text.contains(char::is_whitespace)
}

/// `412 B`, `116 KB`, `5.3 MB`.
fn size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..999_500 => format!("{} KB", (bytes + 500) / 1000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

fn files(n: u64) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

fn joined(parts: &[&str]) -> String {
    let parts: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    parts.join(&format!(" {} ", theme::glyph(theme::SEP)))
}

fn fact_words((n, words): &Fact) -> String {
    joined(&[n, words])
}

fn picture_fact(p: &Picture) -> String {
    let dims = match (p.width, p.height) {
        (0, _) | (_, 0) => String::new(),
        (w, h) => format!("{w}{}{h}", theme::glyph(TIMES)),
    };
    let bytes = if p.bytes > 0 {
        size(p.bytes)
    } else {
        String::new()
    };
    joined(&[&dims, &bytes])
}

/// A path under the person's home as `~/…`.
pub(crate) fn home_short(path: &str) -> String {
    let home = std::env::home_dir().filter(|h| h.parent().is_some());
    match home.and_then(|h| Some(Path::new(path).strip_prefix(h).ok()?.to_owned())) {
        Some(rest) if rest.as_os_str().is_empty() => "~/".to_owned(),
        // `strip_prefix` drops the slash that says folder
        Some(rest) => {
            let slash = if path.ends_with('/') { "/" } else { "" };
            format!("~/{}{slash}", rest.display())
        }
        None => path.to_owned(),
    }
}

/// The `@path` words of a message, as the engine reads them (`hae_core::command::file_refs`).
fn typed_refs(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .filter_map(|w| w.strip_prefix('@'))
        .map(end_of_word)
        .filter(|w| !w.is_empty())
}

fn end_of_word(word: &str) -> &str {
    word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\''])
}

/// A path as `@<path>` can say it whole.
fn fits_a_word(path: &str) -> bool {
    !path.contains(char::is_whitespace) && end_of_word(path) == path
}

/// A dragged file's path: quotes around it or backslashes in it are the terminal's.
fn unquoted(text: &str) -> String {
    for q in ['\'', '"'] {
        if let Some(inner) = text.strip_prefix(q).and_then(|t| t.strip_suffix(q)) {
            return inner.to_owned();
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

/// The text of `/snippet save <name> …` after its options (`hae_core`'s `commands/snippet.rs`).
fn save_text(mut rest: &str) -> &str {
    loop {
        rest = rest.trim_start();
        let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        rest = match word {
            "--" => return after.trim_start(),
            "--json" | "--replace" => after,
            "--description" if after.trim_start().starts_with('"') => {
                let after = after.trim_start();
                let mut value = serde_json::Deserializer::from_str(after).into_iter::<String>();
                match value.next() {
                    Some(Ok(_)) => &after[value.byte_offset()..],
                    _ => return "",
                }
            }
            "--description" => after.split_once('\n').map_or("", |(_, below)| below),
            _ => return rest,
        };
    }
}

impl AppState {
    fn cwd(&self) -> PathBuf {
        self.subagent_dir.clone().unwrap_or_else(|| ".".into())
    }

    /// What is at `path` as typed, by a look at the disk; `None`: nothing.
    fn look(&self, path: &str) -> Option<Thing> {
        let at = self.cwd().join(hae_config::expand_home(path));
        let meta = std::fs::metadata(at).ok()?;
        let ext = Path::new(path).extension().and_then(|e| e.to_str());
        let ext = ext.unwrap_or_default().to_ascii_lowercase();
        let (kind, slash) = match ext.as_str() {
            _ if meta.is_dir() => (AttachKind::Folder, !path.ends_with('/')),
            "png" | "jpg" | "jpeg" | "gif" | "webp" => (AttachKind::Image, false),
            _ => (AttachKind::File, false),
        };
        Some(Thing {
            reference: AttachRef::Path {
                path: format!("{path}{}", if slash { "/" } else { "" }),
            },
            kind,
            bytes: meta.len(),
            resource: None,
        })
    }

    /// What the `@path` words of the editor name, less what is listed already.
    fn typed_things(&self) -> Vec<Thing> {
        let text = self.input.lines().join("\n");
        // a word that starts a subagent is no file; `/` starts a command
        if !text.contains('@') || text.trim_start().starts_with('/') {
            return Vec::new();
        }
        let agent = self.at_subagent(&text).filter(|(_, _, file)| !file);
        let mut out: Vec<Thing> = Vec::new();
        for path in typed_refs(&text).take(2 * MOST) {
            if agent.is_some_and(|(name, ..)| name == path) {
                continue;
            }
            if let Some(thing) = self.look(path)
                && !out.contains(&thing)
                && !self.attach.items.contains(&thing)
            {
                out.push(thing);
            }
        }
        out
    }

    fn things(&self) -> Vec<Thing> {
        let mut out = self.attach.items.clone();
        out.extend(self.typed_things());
        out.truncate(MOST);
        out
    }

    /// Its facts, as far as a look and the engine's answers tell them.
    fn fact(&self, t: &Thing) -> Fact {
        match t.kind {
            AttachKind::Url => (String::new(), "read when you send"),
            _ if t.resource.is_some() && t.bytes == 0 => (String::new(), "read when you send"),
            AttachKind::Folder => (self.attach.facts.get(t.name()).cloned()).unwrap_or_default(),
            AttachKind::File if t.bytes > TEXT_LIMIT => (size(t.bytes), "the first 50 KB go"),
            _ => (size(t.bytes), ""),
        }
    }

    // ---- /attach ----

    pub(crate) fn attach_command(&mut self, args: &str) {
        let (word, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
        match word {
            "" => {
                let rows: Vec<(String, Fact)> = (self.things().iter())
                    .map(|t| (t.name().to_owned(), self.fact(t)))
                    .collect();
                self.attach.listed = !rows.is_empty();
                self.push(Block::Panel(Panel::Said("/attach".into())));
                self.push(Block::Panel(Panel::List(rows)));
            }
            "clear" if rest.is_empty() => {
                self.attach.items.clear();
                self.attach.listed = false;
            }
            "drop" if rest.trim().parse::<usize>().is_ok() => {
                let n = rest.trim().parse::<usize>().unwrap_or_default();
                if (1..=self.attach.items.len()).contains(&n) {
                    self.attach.items.remove(n - 1);
                    self.attach.listed = false;
                } else if (1..=self.things().len()).contains(&n) {
                    self.notice(
                        "That one is in your message: delete its @ word there.",
                        false,
                    );
                } else {
                    self.notice(
                        &format!("There is no number {n}: /attach lists them."),
                        false,
                    );
                }
            }
            _ => self.attach_add(args),
        }
    }

    fn attach_add(&mut self, typed: &str) {
        let thing = if is_page(typed) {
            Some(Thing {
                reference: AttachRef::Url { url: typed.into() },
                kind: AttachKind::Url,
                bytes: 0,
                resource: None,
            })
        } else {
            // as typed first: a name can hold a quote or a backslash
            self.look(typed).or_else(|| self.look(&unquoted(typed)))
        };
        let Some(thing) = thing else {
            return self.attach_refused(typed, "There is nothing here by that name.".into());
        };
        self.attach_thing(typed, thing);
    }

    fn attach_thing(&mut self, typed: &str, thing: Thing) {
        let now = self.things();
        if now.contains(&thing) {
            return;
        }
        if now.len() >= MOST {
            let why = "One message carries at most 10 things. Remove one to add another.";
            return self.attach_refused(typed, why.into());
        }
        if let AttachRef::Path { path } = &thing.reference {
            self.attach.asks.push_back(Ask::Folder(path.clone()));
        }
        self.attach.items.push(thing);
        self.attach.listed = false;
    }

    fn attach_refused(&mut self, typed: &str, why: String) {
        self.push(Block::Panel(Panel::Said(format!("/attach {typed}"))));
        self.push(Block::Panel(Panel::Refused {
            what: "attach",
            said: "not attached",
            name: Some(typed.to_owned()),
            why,
        }));
    }

    /// What goes with the message `text`; the list is empty after.
    pub(crate) fn take_refs(&mut self, text: &str) -> Vec<AttachRef> {
        let items = std::mem::take(&mut self.attach.items);
        let mut refs: Vec<AttachRef> = items.into_iter().map(|t| t.reference).collect();
        // the engine expands `~` in a listed reference, not in a typed one
        if !text.trim_start().starts_with('/') {
            for path in typed_refs(text).filter(|p| p.starts_with("~/")) {
                let found = self.look(path).map(|t| t.reference);
                refs.extend(found.filter(|r| !refs.contains(r)));
            }
        }
        refs.truncate(MOST);
        self.attach.listed = false;
        self.attach.filled = false;
        self.attach.replace = None;
        refs
    }

    // ---- going back (RW7) ----

    /// What a message carried, attached again with its text in the editor; the names of what
    /// cannot be. A file that `text` names with `@` is there already.
    pub(crate) fn attach_again(&mut self, text: &str, all: &[Attached]) -> Vec<String> {
        let typed: Vec<PathBuf> = typed_refs(text)
            .map(|p| self.cwd().join(hae_config::expand_home(p)))
            .collect();
        let mut lost = Vec::new();
        for a in all.iter().filter(|a| a.refused.is_none()) {
            let thing = match (&a.path, &a.url) {
                (Some(path), _) if typed.iter().any(|t| t == Path::new(path)) => continue,
                (Some(path), _) => {
                    let short = match Path::new(path).strip_prefix(self.cwd()) {
                        Ok(rest) if !rest.as_os_str().is_empty() => rest.display().to_string(),
                        _ => home_short(path),
                    };
                    self.look(&short)
                }
                // an address is shown without what it held back, and then it is no address
                (_, Some(url)) if !url.contains("***") => Some(Thing {
                    reference: AttachRef::Url { url: url.clone() },
                    kind: a.kind,
                    bytes: if a.kind == AttachKind::Url {
                        0
                    } else {
                        a.bytes
                    },
                    resource: (a.kind != AttachKind::Url).then(|| a.name.clone()),
                }),
                _ => None,
            };
            match thing {
                Some(thing) => self.attach_thing(&a.name, thing),
                None => lost.push(a.name.clone()),
            }
        }
        lost
    }

    pub(crate) fn attached_now(&self) -> Vec<Thing> {
        self.attach.items.clone()
    }

    pub(crate) fn detach_all(&mut self) {
        self.attach.items.clear();
        self.attach.listed = false;
    }

    // ---- the pasted path ----

    /// A paste that is one path of this machine becomes `@<path> `, or an item when `@` cannot say
    /// it. `false`: ordinary text.
    pub(crate) fn paste_path(&mut self, text: &str) -> bool {
        let text = text.trim();
        // a bare word can be a folder's name by accident: a path has a slash or a dot
        if text.contains('\n') || text.len() > 4096 || !text.contains(['/', '.']) {
            return false;
        }
        let before = self.before_cursor();
        let command = (self.input.lines().first()).is_some_and(|l| l.starts_with('/'));
        if command || !(before.is_empty() || before.ends_with(char::is_whitespace)) {
            return false;
        }
        let Some(path) = [text.to_owned(), unquoted(text)]
            .into_iter()
            .find(|p| self.look(p).is_some())
        else {
            return false;
        };
        let short = match Path::new(&path).strip_prefix(self.cwd()) {
            Ok(rest) if !rest.as_os_str().is_empty() => rest.display().to_string(),
            _ => home_short(&path),
        };
        let Some(thing) = self.look(&short) else {
            return false;
        };
        let name = thing.name().to_owned();
        if fits_a_word(&name) {
            self.input.insert_str(format!("@{name} "));
        } else {
            self.attach_add(&name);
        }
        true
    }

    // ---- steer ----

    /// Ctrl+S, Ctrl+Enter and `/steer`: `text` redirects the running turn; with none it is sent.
    pub(crate) fn steer(&mut self, text: String) -> Option<Op> {
        if !self.busy {
            return self.send(text);
        }
        let attachments = self.take_refs(&text);
        self.clear_input();
        self.attach.steers.push_back(text.clone());
        Some(Op::Steer { text, attachments })
    }

    /// The steer key: the editor's text; a command is a command.
    pub(crate) fn steer_key(&mut self) -> Option<Op> {
        let text = self.input.lines().join("\n").trim().to_owned();
        match text.as_str() {
            "" => None,
            t if t.starts_with('/') => self.submit(),
            _ => self.steer(text),
        }
    }

    // ---- the events ----

    /// The engine took the oldest steer: the cut step's asks are closed with it.
    pub(crate) fn steered(&mut self, text: &str) {
        self.attach.steers.pop_front();
        self.pending.clear();
        self.replied.clear();
        self.feedback = None;
        self.drop_compacting();
        self.push(Block::Panel(Panel::Steered(text.to_owned())));
    }

    /// A steer the ended turn did not take starts this one, before what is queued.
    pub(crate) fn steer_became_next(&mut self) -> bool {
        let Some(text) = self.attach.steers.pop_front() else {
            return false;
        };
        self.push(Block::Panel(Panel::NextMessage));
        self.push(Block::User(text));
        true
    }

    /// The engine takes no steer: the text is the person's again.
    pub(crate) fn steer_refused(&mut self) {
        if let Some(text) = self.attach.steers.pop_front() {
            // what was typed since stays, after it
            let since = self.input.lines().join("\n");
            self.input = new_input();
            self.input.insert_str(text);
            if !since.is_empty() {
                self.input.insert_str(format!("\n{since}"));
            }
        }
    }

    /// What became of a message's attachments: rows right under the message. A refusal was also
    /// said as an `Error` line, which goes.
    pub(crate) fn sent(&mut self, attachments: &[Attached]) {
        self.attach.fetching = None;
        for why in attachments.iter().filter_map(|a| a.refused.as_ref()) {
            let end = format!(" was not attached: {why}");
            let at = (self.entries.iter()).rposition(
                |e| matches!(&e.block, Block::Notice { text, error: true } if text.ends_with(&end)),
            );
            if let Some(at) = at {
                self.entries.remove(at);
            }
        }
        let at = (self.entries.iter())
            .rposition(|e| matches!(e.block, Block::User(_) | Block::Panel(Panel::Steered(_))));
        let block = Block::Panel(Panel::Sent(attachments.to_vec()));
        self.entries.insert(
            at.map_or(self.entries.len(), |at| at + 1),
            crate::app::Entry { block, cache: None },
        );
    }

    /// The answer to the open question about a server's resources. `false`: none is open.
    pub(crate) fn resources_reply(&mut self, data: &Value, is_error: bool) -> bool {
        let open = (self.attach.open).take_if(|(a, _)| matches!(a, Ask::Resources(_)));
        let Some((Ask::Resources(asked), _)) = open else {
            return false;
        };
        let server = asked.split(':').next().unwrap_or_default().to_owned();
        let looking = !is_error && data["state"] == "loading";
        if looking {
            self.attach.looked = Some((asked.clone(), Some((self.clock)() + LOOKING)));
        }
        let rows: Vec<Row> = (data["resources"].as_array().into_iter().flatten())
            .filter_map(|r| {
                let (name, uri) = (r["name"].as_str()?, r["uri"].as_str()?);
                let bytes = r["bytes"].as_u64().unwrap_or_default();
                let kind = match r["kind"].as_str() {
                    Some("image") => AttachKind::Image,
                    _ => AttachKind::File,
                };
                let said = if bytes > 0 {
                    size(bytes)
                } else {
                    String::new()
                };
                Some(Row {
                    path: name.to_owned(),
                    fact: (joined(&[uri, &said]), ""),
                    resource: Some(Thing {
                        reference: AttachRef::Url {
                            url: format!("mcp:{server}:{uri}"),
                        },
                        kind,
                        bytes,
                        resource: Some(name.to_owned()),
                    }),
                })
            })
            .collect();
        let shown = visible(&server);
        let why = match data["state"].as_str() {
            _ if !rows.is_empty() => None,
            Some("loading") => Some(format!(
                "Asking the server {shown} for its files{}",
                theme::glyph(theme::ELLIPSIS)
            )),
            Some("ready") if data["total"] == 0 => {
                Some(format!("The server {shown} has no files to give."))
            }
            Some("ready") => Some(format!("The server {shown} has none by that name.")),
            _ => Some(format!(
                "The server {shown} did not give its list. Type on to ask again."
            )),
        };
        self.attach.found = Some(Found {
            text: asked,
            rows,
            looking,
            why,
        });
        self.attach.selected = 0;
        true
    }

    /// The reply to the open question, or to a `/snippet` typed before it gave up.
    pub(crate) fn attach_reply(&mut self, name: &str, text: &str, is_error: bool, data: &Value) {
        let snippet = name == "snippet";
        let open = (self
            .attach
            .open
            .take_if(|(a, _)| matches!(a, Ask::Snippet(..)) == snippet))
        .map(|(a, _)| a);
        match open {
            Some(Ask::Find(asked)) => self.found(asked, data),
            Some(Ask::Folder(path)) => self.folder_said(path, data),
            // answered by `/mcp`
            Some(Ask::Resources(_)) => {}
            Some(Ask::Snippet(args, want)) => {
                self.snippet_said(&args, want, text, is_error, data);
            }
            None if snippet => self.snippet_said("", Want::Typed, text, is_error, data),
            None => {}
        }
    }

    fn folder_said(&mut self, path: String, data: &Value) {
        let item = (self.attach.items.iter()).position(|t| t.name() == path);
        if let Some(why) = data["refused"].as_str() {
            // a file of the project is none, and may go
            if why.ends_with(" is not a folder.") {
                return;
            }
            let Some(item) = item else { return };
            let kind = self.attach.items.remove(item).kind;
            let why = match kind {
                AttachKind::Folder => why.to_owned(),
                _ => why.replacen("this folder", "this file", 1),
            };
            return self.attach_refused(&path, why);
        }
        let state = data["state"].as_str().unwrap_or_default();
        if state == "reading" {
            let at = (self.clock)() + READING;
            self.attach.again.push((path.clone(), at));
        }
        let words = match state {
            "known" => "in the map",
            "reading" => "still being read",
            _ => "a list only",
        };
        let n = data["files"].as_u64().map(files).unwrap_or_default();
        self.attach.facts.insert(path, (n, words));
    }

    // ---- the tick ----

    /// The next question to the engine, one at a time.
    pub(crate) fn attach_due(&mut self, now: Instant) -> Option<Op> {
        if let Some((_, since)) = &self.attach.open {
            if now.saturating_duration_since(*since) < PATIENCE {
                return None;
            }
            self.attach.open = None;
        }
        let ask = self.next_ask(now)?;
        let (name, args) = match &ask {
            Ask::Find(text) => ("attach", format!("find {text} --json")),
            Ask::Resources(word) => ("mcp", format!("resources {}", word.replacen(':', " ", 1))),
            Ask::Folder(path) => ("attach", format!("folder {path} --json")),
            Ask::Snippet(args, _) => ("snippet", args.clone()),
        };
        self.attach.open = Some((ask, now));
        Some(Op::Command {
            name: name.into(),
            args,
        })
    }

    fn next_ask(&mut self, now: Instant) -> Option<Ask> {
        match self.at_word() {
            Some(word) => {
                let asked = (self.attach.looked.as_ref())
                    .is_some_and(|(text, again)| *text == word && again.is_none_or(|at| now < at));
                if !asked {
                    self.attach.looked = Some((word.clone(), None));
                    return Some(match self.at_server(&word) {
                        Some(_) => Ask::Resources(word),
                        None => Ask::Find(word),
                    });
                }
            }
            None => {
                self.attach.looked = None;
                self.attach.found = None;
            }
        }
        if let Some(ask) = self.attach.asks.pop_front() {
            return Some(ask);
        }
        if let Some(i) = (self.attach.again.iter()).position(|(_, at)| now >= *at) {
            return Some(Ask::Folder(self.attach.again.swap_remove(i).0));
        }
        let unknown = self
            .typed_things()
            .into_iter()
            .find(|t| t.kind == AttachKind::Folder && !self.attach.facts.contains_key(t.name()))?;
        let path = unknown.name().to_owned();
        // asked once: a folder that is refused says so when the message is sent
        self.attach.facts.insert(path.clone(), Fact::default());
        Some(Ask::Folder(path))
    }

    // ---- `@` completion ----

    fn before_cursor(&self) -> String {
        let at = self.input.cursor();
        let line = self.input.lines().get(at.0).map_or("", String::as_str);
        line.chars().take(at.1).collect()
    }

    /// The path being typed after `@` at the cursor, when it is to be completed: not a subagent's
    /// name, not what is there already, and not what Esc closed.
    fn at_word(&self) -> Option<String> {
        let line = self.before_cursor();
        let word = line.rsplit(char::is_whitespace).next()?.strip_prefix('@')?;
        let command = (self.input.lines().first()).is_some_and(|l| l.starts_with('/'));
        if word.is_empty()
            || command
            || self.front_request().is_some()
            || self.attach.dismissed.as_deref() == Some(word)
            || self.subagents.iter().any(|(n, _)| n == word)
            || self
                .look(word)
                .is_some_and(|t| t.name() == word && t.kind != AttachKind::Folder)
        {
            return None;
        }
        Some(word.to_owned())
    }

    /// The connected server and the filter of `<server>:<filter>`, typed after `@`.
    fn at_server<'w>(&self, word: &'w str) -> Option<(&'w str, &'w str)> {
        let (server, filter) = word.split_once(':')?;
        matches!(self.mcp.get(server), Some(McpStatus::Connected { .. }))
            .then_some((server, filter))
    }

    fn found(&mut self, text: String, data: &Value) {
        let looking = data["looking"].as_bool().unwrap_or(false);
        if looking {
            self.attach.looked = Some((text.clone(), Some((self.clock)() + LOOKING)));
        }
        // of the project, and `@` is of the working folder
        let up = (data["root"].as_str())
            .and_then(|root| Some(self.cwd().strip_prefix(root).ok()?.components().count()));
        let known = match data["known"].as_bool() {
            Some(true) => "in the map",
            _ => "",
        };
        let rows = (data["entries"].as_array().into_iter().flatten())
            .filter_map(|e| {
                let path = e["path"].as_str()?;
                let mut from = path.to_owned();
                if let (Some(n), Some(root)) = (up.filter(|n| *n > 0), data["root"].as_str()) {
                    let inside = Path::new(root).join(path);
                    from = match inside.strip_prefix(self.cwd()) {
                        Ok(rest) if !rest.as_os_str().is_empty() => {
                            let slash = if path.ends_with('/') { "/" } else { "" };
                            format!("{}{slash}", rest.display())
                        }
                        _ => format!("{}{path}", "../".repeat(n)),
                    };
                }
                let fact = if e["dir"] == true {
                    (files(e["files"].as_u64().unwrap_or(0)), known)
                } else {
                    (size(e["bytes"].as_u64().unwrap_or(0)), "")
                };
                Some(Row {
                    path: from,
                    fact,
                    resource: None,
                })
            })
            .collect();
        self.attach.found = Some(Found {
            text,
            rows,
            looking,
            why: None,
        });
        self.attach.selected = 0;
    }

    /// The rows for the word at the cursor: the finder's, and while its answer to a longer word is
    /// on the way, those that still hold it, so what is drawn is what a key takes.
    fn at_rows(&self) -> Vec<&Row> {
        let (Some(found), Some(word)) = (&self.attach.found, self.at_word()) else {
            return Vec::new();
        };
        if word == found.text {
            // the folder itself, once it is typed whole, offers nothing more
            return found.rows.iter().filter(|r| r.path != word).collect();
        }
        if let Some((server, filter)) = self.at_server(&word) {
            let same = (found.text.split_once(':')).is_some_and(|(was, _)| was == server);
            let filter = filter.to_lowercase();
            let holds = |text: &str| text.to_lowercase().contains(&filter);
            return (found.rows.iter())
                .filter(|r| same && (holds(&r.path) || holds(&r.fact.0)))
                .collect();
        }
        let word = word.to_lowercase();
        (found.rows.iter())
            .filter(|r| r.path.to_lowercase().contains(&word))
            .collect()
    }

    /// The completion over the composer, `None` when there is nothing to choose.
    pub(crate) fn at_lines(&self, width: u16, height: u16) -> Option<Vec<L>> {
        if width < 16 || height < 5 {
            return None;
        }
        let g = Grid::chat(width);
        let rows = self.at_rows();
        if rows.is_empty() {
            let why = (self.attach.found.as_ref())
                .filter(|f| Some(&f.text) == self.at_word().as_ref())
                .and_then(|f| f.why.clone());
            if let Some(why) = why {
                let why = chrome::cut(&why, g.inner());
                return Some(vec![Line::from(vec![
                    pad(MARGIN),
                    styled(why, Role::Quiet),
                ])]);
            }
            let looking = (self.attach.found.as_ref())
                .is_some_and(|f| f.looking && Some(&f.text) == self.at_word().as_ref());
            let words = format!("Looking{}", theme::glyph(theme::ELLIPSIS));
            return looking
                .then(|| vec![Line::from(vec![pad(MARGIN), styled(words, Role::Quiet)])]);
        }
        let dot = theme::glyph(theme::SEP);
        let keys = format!(
            "{} choose {dot} tab completes {dot} enter attaches {dot} esc closes",
            theme::glyph(crate::places::UP_DOWN)
        );
        let keys = crate::places::keys_row(g, &keys, "");
        let selected = self.attach.selected.min(rows.len() - 1);
        let room = (usize::from(height))
            .saturating_sub(2 + keys.len())
            .clamp(1, 8);
        let shown = crate::places::window(rows.len(), selected, room);
        let names: Vec<String> = rows
            .iter()
            .map(|r| match r.resource {
                Some(_) => visible(&r.path),
                None => format!("@{}", visible(&r.path)),
            })
            .collect();
        let widest = |i: &mut dyn Iterator<Item = usize>| i.max().unwrap_or(0);
        let facts: Vec<String> = rows.iter().map(|r| fact_words(&r.fact)).collect();
        let fact = widest(&mut shown.clone().map(|i| facts[i].width()));
        let name = widest(&mut shown.clone().map(|i| names[i].width()));
        let col = (name + 3).min(g.inner().saturating_sub(fact.min(g.inner() / 2)));
        let mut out = Vec::new();
        for i in shown {
            let mut spans = lead(i == selected);
            let cut = chrome::cut(&names[i], col.saturating_sub(1));
            spans.push(styled(pad_to(&cut, col), Role::Strong));
            let rest = g.inner().saturating_sub(col);
            spans.push(styled(chrome::cut(&facts[i], rest), Role::Quiet));
            out.push(Line::from(spans));
        }
        out.push(Line::default());
        out.extend(keys);
        Some(out)
    }

    /// A key for the completion the last frame drew. `false`: it is the editor's.
    pub(crate) fn at_key(&mut self, key: &KeyEvent) -> bool {
        if !self.attach.drawn || !key.modifiers.is_empty() {
            return false;
        }
        let rows = self.at_rows();
        let n = rows.len();
        if n == 0 {
            return false;
        }
        let selected = self.attach.selected.min(n - 1);
        let path = rows[selected].path.clone();
        let resource = rows[selected].resource.clone();
        match key.code {
            KeyCode::Up => self.attach.selected = (selected + n - 1) % n,
            KeyCode::Down => self.attach.selected = (selected + 1) % n,
            KeyCode::Esc => self.attach.dismissed = self.at_word(),
            KeyCode::Tab | KeyCode::Enter if resource.is_some() => {
                self.at_delete();
                if let Some(thing) = resource {
                    self.attach_thing(&path, thing);
                }
            }
            KeyCode::Tab => self.at_take(&path, false),
            KeyCode::Enter => self.at_take(&path, true),
            _ => return false,
        }
        true
    }

    /// Takes the word at the cursor away.
    fn at_delete(&mut self) {
        let line = self.before_cursor();
        let word = line.rsplit(char::is_whitespace).next().unwrap_or_default();
        for _ in word.chars() {
            self.input.delete_char();
        }
    }

    /// Put `path` in the place of the word at the cursor; `whole`: and end the word.
    fn at_take(&mut self, path: &str, whole: bool) {
        self.at_delete();
        if !fits_a_word(path) {
            return self.attach_add(path);
        }
        // Tab on a folder goes on inside it
        let end = if whole || !path.ends_with('/') {
            " "
        } else {
            ""
        };
        self.input.insert_str(format!("@{path}{end}"));
    }

    // ---- snippets ----

    /// `/snippet <args>` as typed. `false`: the text stays in the editor.
    pub(crate) fn snippet_typed(&mut self, line: &str, args: &str) -> bool {
        let (verb, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
        let name = (rest.split_whitespace().next().unwrap_or_default()).trim_start_matches('/');
        if verb == "delete" && !name.is_empty() && self.attach.delete.as_deref() != Some(line) {
            self.attach.delete = Some(line.to_owned());
            return false;
        }
        self.attach.replace = None;
        if verb == "edit" {
            if name.is_empty() {
                self.notice("usage: /snippet edit <name>", false);
            } else {
                self.ask_snippet(format!("show {name}"), Want::Edit);
            }
            return true;
        }
        // a refused text is not written into the transcript: it can be a key
        let said = match verb {
            "save" => format!("/snippet save {name} {}", theme::ELLIPSIS.0),
            _ => line.to_owned(),
        };
        self.push(Block::Panel(Panel::Said(said)));
        self.ask_snippet(args.to_owned(), Want::Typed);
        true
    }

    fn ask_snippet(&mut self, args: String, want: Want) {
        self.attach.asks.push_back(Ask::Snippet(args, want));
    }

    /// A snippet chosen in the palette: its text comes into the editor.
    pub(crate) fn snippet_fill(&mut self, name: &str) {
        let line = self.input.lines().join("\n");
        self.ask_snippet(format!("show {name}"), Want::Fill(line));
    }

    fn snippet_said(&mut self, args: &str, want: Want, text: &str, is_error: bool, data: &Value) {
        let s = |k: &str| data[k].as_str().unwrap_or_default().to_owned();
        if is_error {
            return self.notice(text, true);
        }
        match want {
            Want::Edit => {
                if !self.input.is_empty() {
                    let words = "Your message is still here: send it, then /snippet edit again.";
                    return self.notice(words, false);
                }
                let body = s("text");
                let dashes = if body.starts_with("--") { "-- " } else { "" };
                self.input = new_input();
                (self.input).insert_str(format!("/snippet save {} {dashes}{body}", s("name")));
            }
            Want::Fill(line) => {
                if self.input.lines().join("\n") != line {
                    return;
                }
                self.input = new_input();
                let body = s("text");
                // a snippet is only text, and Enter on this text would run the command it spells
                if body.trim_start().starts_with('/') {
                    self.input.insert_str(format!("/{} ", s("name")));
                    return;
                }
                match body.split_once("$ARGUMENTS") {
                    Some((before, after)) => {
                        self.input.insert_str(before);
                        let at = self.input.cursor();
                        self.input.insert_str(after);
                        let to = (at.0 as u16, at.1 as u16);
                        self.input.move_cursor(CursorMove::Jump(to.0, to.1));
                    }
                    None => {
                        self.input.insert_str(body);
                    }
                }
                self.attach.filled = true;
            }
            Want::Compare(name, rest) => {
                self.attach.replace = Some(Replace {
                    name,
                    rest,
                    old: s("text"),
                    since: (self.clock)(),
                });
            }
            Want::Typed => {
                if data["snippets"].as_array().is_some_and(|l| !l.is_empty()) {
                    let rows = data["snippets"].as_array().cloned().unwrap_or_default();
                    self.push(Block::Panel(Panel::Snippets(rows)));
                } else if data["text"].is_string() {
                    self.push(Block::Panel(Panel::Snippet(data.clone())));
                } else if data["exists"] == true {
                    let rest = args.trim_start().strip_prefix("save").unwrap_or_default();
                    let rest = rest.trim_start();
                    let (name, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                    let name = name.trim_start_matches('/').to_owned();
                    let want = Want::Compare(name.clone(), rest.to_owned());
                    self.ask_snippet(format!("show {name}"), want);
                } else if let Some(why) = data["refused"].as_str() {
                    self.push(Block::Panel(Panel::Refused {
                        what: "snippet",
                        said: "not saved",
                        name: None,
                        why: why.to_owned(),
                    }));
                } else {
                    self.reread_commands();
                    self.notice(text, false);
                }
            }
        }
    }

    /// The replace question's keys, on an empty editor. `false`: not its key.
    pub(crate) fn replace_key(&mut self, key: &KeyEvent) -> bool {
        let now = (self.clock)();
        let Some(r) = &self.attach.replace else {
            return false;
        };
        if !self.input.is_empty() || !key.modifiers.is_empty() {
            return false;
        }
        match key.code {
            // the Enter that sent the command, held, is no answer
            KeyCode::Enter if now.saturating_duration_since(r.since) < APPROVE_WAIT => {}
            KeyCode::Enter => {
                let args = format!("save {} --replace {}", r.name, r.rest);
                self.attach.replace = None;
                self.ask_snippet(args, Want::Typed);
            }
            KeyCode::Esc => {
                let kept = format!("Kept /{} as it was.", r.name);
                self.attach.replace = None;
                self.notice(&kept, false);
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn replacing(&self) -> bool {
        self.attach.replace.is_some()
    }

    /// The editor's text changed: what held for the old one ends.
    pub(crate) fn attach_text_changed(&mut self) {
        self.attach.selected = 0;
        self.attach.dismissed = None;
        self.attach.delete = None;
        self.attach.filled &= !self.input.is_empty();
    }

    // ---- the lines above the composer ----

    /// What stands between the gap row and the composer: the replace question, what is attached,
    /// and what the keys do with the text.
    pub(crate) fn above_composer(&self, g: Grid) -> Vec<L> {
        let mut out = self.replace_lines(g);
        out.extend(self.attached_lines(g));
        let first = self.input.lines().first().map_or("", String::as_str);
        let hint = if let Some(line) = &self.attach.delete {
            let name = line.split_whitespace().nth(2).unwrap_or_default();
            let name = visible(name.trim_start_matches('/'));
            Some(format!("enter again deletes /{name}"))
        } else if self.busy && first.starts_with("/steer ") {
            Some("enter steers: stops what runs and follows this now".to_owned())
        } else if self.attach.filled {
            Some("Its text is in the message: change it, then send.".to_owned())
        } else if self.busy && !self.input.is_empty() && !first.starts_with('/') {
            Some(self.busy_hint(g))
        } else {
            None
        };
        out.extend(hint.map(|h| {
            let h = chrome::cut(&h, g.inner());
            Line::from(vec![pad(MARGIN), styled(h, Role::Quiet)])
        }));
        out
    }

    /// `enter queues · ctrl+s steers · esc stops`, the last ones left out where they do not fit.
    pub(crate) fn busy_hint(&self, g: Grid) -> String {
        let mut parts = vec!["enter queues".to_owned()];
        parts.extend(
            (self.keymap.name(crate::keymap::Action::Steer)).map(|k| format!("{k} steers")),
        );
        // SA7a: Esc ends the turn and every subagent of it (no stop of one child, Q-B)
        parts.push(match self.subagents_running() {
            n if n > 1 => format!("esc stops all {n}"),
            _ => "esc stops".to_owned(),
        });
        let sep = format!(" {} ", theme::glyph(theme::SEP));
        while parts.len() > 1 && parts.join(&sep).width() > g.inner() {
            parts.pop();
        }
        parts.join(&sep)
    }

    fn attached_lines(&self, g: Grid) -> Vec<L> {
        let things = self.things();
        if things.is_empty() {
            return Vec::new();
        }
        let sep = theme::glyph(theme::SEP);
        let blind = things.iter().any(|t| t.kind == AttachKind::Image)
            && (self.models.iter())
                .find(|m| m.answers_to(&self.model))
                .is_some_and(|m| m.images == Some(false));
        let avail = g.w.saturating_sub(g.vcol() + MARGIN).max(1);
        let (text, right) = match things.as_slice() {
            all if self.attach.listed => {
                let s = if all.len() == 1 { "" } else { "s" };
                (
                    format!("{} thing{s} {sep} /attach lists them", all.len()),
                    String::new(),
                )
            }
            // the warning needs its room
            [one] if blind => (visible(one.short()), String::new()),
            [one] => (visible(one.name()), fact_words(&self.fact(one))),
            all => {
                let names: Vec<String> = all.iter().map(|t| self.in_a_row(t)).collect();
                let whole = names.join(", ");
                if all.len() <= 4 && whole.width() <= avail {
                    (whole, String::new())
                } else {
                    let some = |k: usize| {
                        let names: Vec<String> =
                            all[..k].iter().map(|t| visible(t.short())).collect();
                        let more = all.len() - k;
                        format!(
                            "{} and {more} more {sep} /attach lists them",
                            names.join(", ")
                        )
                    };
                    let k = (1..=2.min(all.len() - 1)).rev();
                    let fits = k.map(some).find(|t| t.width() <= avail);
                    let count = format!("{} things {sep} /attach lists them", all.len());
                    (fits.unwrap_or(count), String::new())
                }
            }
        };
        let mark = blind.then(|| styled(theme::glyph(theme::WAIT), Role::Attn));
        let role = if blind { Role::Attn } else { Role::Ink };
        let mut out = fact_row(g, mark, "attached", (&text, role), &right, false);
        if blind {
            let model = visible(self.model_shown());
            let words = format!("{model} cannot see pictures: it gets the name only {sep} /model");
            out.extend(under(g, &words, Role::Ink));
        }
        out
    }

    fn in_a_row(&self, t: &Thing) -> String {
        match t.kind {
            AttachKind::Folder => {
                let n = match self.fact(t).0 {
                    n if n.is_empty() => n,
                    n => format!(" ({n})"),
                };
                format!("{}{n}", visible(t.name()))
            }
            AttachKind::File => visible(t.name()),
            _ => visible(t.short()),
        }
    }

    fn replace_lines(&self, g: Grid) -> Vec<L> {
        let Some(r) = &self.attach.replace else {
            return Vec::new();
        };
        let mark = Some(styled(theme::glyph(theme::WAIT), Role::Attn));
        let what = format!("/{}?", visible(&r.name));
        let mut out = fact_row(g, mark, "replace", (&what, Role::Attn), "", false);
        let new = match save_text(&r.rest) {
            "" => "(your last message)",
            text => text,
        };
        for (label, text) in [("now", r.old.as_str()), ("new", new)] {
            let mut lines = quoted(g, None, label, &visible_lines(text.trim_end()), false);
            let n = lines.len();
            if n > REPLACE_LINES + 1 {
                lines.truncate(REPLACE_LINES);
                lines.extend(under(
                    g,
                    &format!("{} more lines", n - REPLACE_LINES),
                    Role::Quiet,
                ));
            }
            out.extend(lines);
        }
        out.push(L::default());
        out
    }

    /// At the live end: steers on their way and prompts waiting for their turn, and the page a
    /// sent message waits for.
    pub(crate) fn waiting_lines(&self, g: Grid) -> Vec<L> {
        let mut out = Vec::new();
        if let Some(url) =
            (self.attach.fetching.as_ref()).filter(|_| !self.busy && self.front_request().is_none())
        {
            let mark = Some(styled(theme::glyph(theme::RUN), Role::Quiet));
            let words = format!("fetching {}", visible(host(url)));
            out.extend(fact_row(g, mark, "web", (&words, Role::Ink), "", false));
        }
        for text in &self.attach.steers {
            let text = visible_lines(text);
            out.extend(fact_row(g, None, "steer", (&text, Role::Ink), "", true));
        }
        for (text, _) in self.queued.iter().filter(|(_, shown)| !shown) {
            let text = visible_lines(text);
            out.extend(fact_row(
                g,
                None,
                "next",
                (&text, Role::Ink),
                "queued",
                true,
            ));
        }
        out
    }

    /// A message sent while nothing runs waits for its page before its turn starts.
    pub(crate) fn note_fetching(&mut self, text: &str, refs: &[AttachRef]) {
        self.attach.resolving =
            !refs.is_empty() || typed_refs(text).any(|p| self.look(p).is_some());
        self.attach.fetching = refs.iter().find_map(|r| match r {
            AttachRef::Url { url } if !url.starts_with("mcp:") => Some(url.clone()),
            _ => None,
        });
    }

    pub(crate) fn turn_began(&mut self) {
        self.attach.resolving = false;
        self.attach.fetching = None;
    }
}

// ---- drawing ----

/// A row with its label in the label column at every width (the mock): the text wrapped whole from
/// the value column, `right` on its line where it fits, else on one of its own.
pub(crate) fn fact_row(
    g: Grid,
    mark: Option<Span<'static>>,
    label: &str,
    (text, role): (&str, Role),
    right: &str,
    words: bool,
) -> Vec<L> {
    let at = g.vcol();
    let avail = g.w.saturating_sub(at + MARGIN).max(1);
    let pieces = if words {
        chrome::wrap(text, avail)
    } else {
        chrome::exact(text, avail)
    };
    let one = pieces.len() == 1;
    let mut head = Some(vec![
        pad(MARGIN),
        mark.unwrap_or_else(|| pad(1)),
        pad(1),
        styled(pad_to(label, LABEL), Role::Quiet),
    ]);
    let mut out: Vec<L> = (pieces.into_iter())
        .map(|p| {
            let mut spans = head.take().unwrap_or_else(|| vec![pad(at)]);
            spans.push(styled(p, role));
            Line::from(spans)
        })
        .collect();
    if right.is_empty() {
        return out;
    }
    if right.width() > avail {
        out.extend(under(g, right, Role::Quiet));
        return out;
    }
    let right = vec![styled(right, Role::Quiet)];
    let left = match out.last() {
        Some(l) if one && l.width() + chrome::width(&right) + 2 + MARGIN <= g.w => {
            out.pop().map(|l| l.spans).unwrap_or_default()
        }
        _ => vec![pad(at)],
    };
    out.push(lr(left, right, g.w));
    out
}

/// Words of the harness under a row, from the value column.
fn under(g: Grid, text: &str, role: Role) -> Vec<L> {
    let at = g.vcol();
    let avail = g.w.saturating_sub(at + MARGIN).max(1);
    (chrome::wrap(text, avail).into_iter())
        .map(|l| Line::from(vec![pad(at), styled(l, role)]))
        .collect()
}

/// The row of a tool's picture: its name, what it is, and that the model lost it. `file`: it can
/// be attached again.
pub(crate) fn picture_lines(g: Grid, name: &str, p: &Picture, file: bool) -> Vec<L> {
    let mut out = fact_row(
        g,
        None,
        "picture",
        (name, Role::Ink),
        &picture_fact(p),
        false,
    );
    if p.unsent {
        let gone = match file {
            true => "The model no longer has this picture. Attach it again if it still matters.",
            false => "The model no longer has this picture.",
        };
        out.extend(under(g, gone, Role::Quiet));
    }
    out
}

/// The pictures of folded reads: the last few.
pub(crate) fn folded_pictures(g: Grid, pictures: &[(String, &Picture)]) -> Vec<L> {
    let earlier = pictures.len().saturating_sub(PICTURES);
    let mut out = Vec::new();
    if earlier > 0 {
        let words = format!("{earlier} earlier");
        out.extend(fact_row(
            g,
            None,
            "picture",
            (&words, Role::Quiet),
            "",
            true,
        ));
    }
    for (name, p) in &pictures[earlier..] {
        out.extend(picture_lines(g, name, p, true));
    }
    out
}

fn sent_row(g: Grid, a: &Attached) -> Vec<L> {
    let label = match a.kind {
        AttachKind::File => "file",
        AttachKind::Image => "picture",
        AttachKind::Folder => "folder",
        AttachKind::Url => "page",
    };
    let name = (a.path.as_deref().map(home_short))
        .or_else(|| a.url.clone().filter(|_| a.kind == AttachKind::Url))
        .unwrap_or_else(|| a.name.clone());
    let name = visible(&name);
    if let Some(why) = &a.refused {
        let mark = Some(styled(theme::glyph(theme::FAIL), Role::Fail));
        let text = format!("{name} was not attached: {}", visible(why));
        return fact_row(g, mark, label, (&text, Role::Ink), "", true);
    }
    let fact = match &a.picture {
        Some(p) => picture_fact(p),
        None if a.bytes > 0 => size(a.bytes),
        None => String::new(),
    };
    // MP2: a server's resource says whose it is
    let server = (a.url.as_deref().and_then(|u| u.strip_prefix("mcp:")))
        .and_then(|rest| rest.split(':').next())
        .map(|server| format!("from {}", visible(server)));
    let note = a.note.as_deref().map(visible).unwrap_or_default();
    let note = joined(&[&note, server.as_deref().unwrap_or_default()]);
    let mut out = match &a.picture {
        // a picture's note is a sentence
        Some(p) if !p.unsent => {
            let mut out = fact_row(g, None, label, (&name, Role::Ink), &fact, false);
            if !note.is_empty() {
                out.extend(under(g, &note, Role::Quiet));
            }
            return out;
        }
        _ => fact_row(
            g,
            None,
            label,
            (&name, Role::Ink),
            &joined(&[&fact, &note]),
            false,
        ),
    };
    if a.picture.as_ref().is_some_and(|p| p.unsent) {
        let gone = "The model no longer has this picture. Attach it again if it still matters.";
        out.extend(under(g, gone, Role::Quiet));
    }
    out
}

fn by(v: &Value) -> &'static str {
    match v["made_by"].as_str() {
        Some("model") => "by the agent",
        _ => "by you",
    }
}

fn at_margin(g: Grid, text: &str, role: Role) -> Vec<L> {
    (chrome::key_lines(text, g.inner()).into_iter())
        .map(|l| Line::from(vec![pad(MARGIN), styled(l, role)]))
        .collect()
}

pub(crate) fn panel_lines(g: Grid, panel: &Panel) -> Vec<L> {
    let sep = theme::glyph(theme::SEP);
    match panel {
        Panel::Said(text) => {
            let text = match text.strip_suffix(theme::ELLIPSIS.0) {
                Some(cut) => format!("{cut}{}", theme::glyph(theme::ELLIPSIS)),
                None => text.clone(),
            };
            crate::transcript::request_lines(g, &text, None)
        }
        Panel::List(rows) if rows.is_empty() => {
            fact_row(g, None, "attached", ("nothing", Role::Ink), "", true)
        }
        Panel::List(rows) => {
            let mut out = Vec::new();
            for (i, (name, fact)) in rows.iter().enumerate() {
                let fact = fact_words(fact);
                let avail = g.inner().saturating_sub(4).max(1);
                let mut spans = vec![pad(MARGIN), styled(format!("{:<4}", i + 1), Role::Quiet)];
                let mut pieces = chrome::exact(&visible(name), avail).into_iter();
                spans.push(styled(pieces.next().unwrap_or_default(), Role::Ink));
                let rest: Vec<String> = pieces.collect();
                let right = vec![styled(fact.clone(), Role::Quiet)];
                if rest.is_empty() && chrome::width(&spans) + fact.width() + 2 + MARGIN <= g.w {
                    out.push(lr(spans, right, g.w));
                    continue;
                }
                out.push(Line::from(spans));
                out.extend(
                    rest.into_iter()
                        .map(|p| Line::from(vec![pad(MARGIN + 4), styled(p, Role::Ink)])),
                );
                out.push(lr(vec![pad(MARGIN)], right, g.w));
            }
            out.push(Line::default());
            let keys = format!(
                "/attach drop {} removes one {sep} /attach clear removes all",
                rows.len().min(2)
            );
            out.extend(at_margin(g, &keys, Role::Quiet));
            out
        }
        Panel::Refused {
            what,
            said,
            name,
            why,
        } => {
            let mark = Some(styled(theme::glyph(theme::FAIL), Role::Fail));
            let mut out = fact_row(g, mark, what, (said, Role::Ink), "", true);
            if let Some(name) = name {
                let gutter = styled(theme::glyph(theme::GUTTER), Role::Quiet);
                let name = visible(name).replace(theme::GUTTER.0, "|");
                let avail = g.w.saturating_sub(g.vcol() + 2 + MARGIN).max(1);
                out.extend(chrome::exact(&name, avail).into_iter().map(|p| {
                    Line::from(vec![
                        pad(g.vcol()),
                        gutter.clone(),
                        pad(1),
                        styled(p, Role::Ink),
                    ])
                }));
            }
            out.extend(under(g, &visible(why), Role::Ink));
            out
        }
        Panel::Snippets(rows) => {
            let name = |r: &Value| format!("/{}", visible(r["name"].as_str().unwrap_or_default()));
            let widest = rows.iter().map(|r| name(r).width()).max().unwrap_or(0);
            let col = (widest + 3).min(g.inner() / 2);
            let mut out = Vec::new();
            for r in rows {
                let does = match r["hidden_by"].as_str() {
                    Some(c) => format!("hidden: /{} is also a command, which wins", visible(c)),
                    None => visible(r["description"].as_str().unwrap_or_default()),
                };
                let mut spans = vec![pad(MARGIN)];
                spans.push(styled(
                    pad_to(&chrome::cut(&name(r), col - 1), col),
                    Role::Strong,
                ));
                let right = if g.narrow { "" } else { by(r) };
                let room = g.inner().saturating_sub(col + right.width() + 2);
                spans.push(styled(chrome::cut(&does, room), Role::Ink));
                out.push(lr(spans, vec![styled(right, Role::Quiet)], g.w));
            }
            out.push(Line::default());
            let keys = format!(
                "/snippet show <name> {sep} save <name> {sep} edit <name> {sep} delete <name>"
            );
            out.extend(at_margin(g, &keys, Role::Quiet));
            out
        }
        Panel::Snippet(v) => {
            let s = |k: &str| v[k].as_str().unwrap_or_default();
            let name = format!("/{}", visible(s("name")));
            let mut out = fact_row(g, None, "name", (&name, Role::Ink), by(v), false);
            if !s("description").is_empty() {
                let does = visible(s("description"));
                out.extend(fact_row(g, None, "does", (&does, Role::Ink), "", true));
            }
            let text = visible_lines(s("text").trim_end());
            out.extend(quoted(g, None, "text", &text, false));
            if text.contains("$ARGUMENTS") {
                out.push(Line::default());
                let what = "$ARGUMENTS stands for what you type after the name.";
                out.extend(
                    (chrome::wrap(what, g.inner()).into_iter())
                        .map(|l| Line::from(vec![pad(MARGIN), styled(l, Role::Quiet)])),
                );
            }
            out
        }
        Panel::Sent(all) => all.iter().flat_map(|a| sent_row(g, a)).collect(),
        Panel::Steered(text) => {
            let text = visible_lines(text);
            fact_row(g, None, "steered", (&text, Role::Strong), "", true)
        }
        Panel::Copied(said) => {
            let mark = Some(styled(theme::glyph(theme::OK), Role::Quiet));
            fact_row(g, mark, "copy", (said, Role::Ink), "", true)
        }
        Panel::NextMessage => {
            let words = "The turn had just ended, so this went as your next message.";
            fact_row(g, None, "note", (words, Role::Quiet), "", true)
        }
    }
}

/// The event a picture of a tool's result came with: the reference, without its bytes.
pub(crate) fn picture_of(metadata: &Value) -> Option<Picture> {
    let mut image = metadata.get("image")?.clone();
    image.as_object_mut()?.remove("data");
    serde_json::from_value(image).ok()
}

/// A finished `snippet` call that saved: the list of commands changed.
pub(crate) fn saved_snippet(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::ToolCallFinished { metadata, .. }
        if metadata.get("snippet").is_some() && metadata["saved"] == true)
}
