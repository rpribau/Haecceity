//! `hae serve` as the parent of its engines, one a place (SIDEBAR.md §2.2, §2.3). A page's WebSocket
//! is for one place: once its token was checked (`ws.rs`), its lines go to that place's engine and the
//! engine's lines for it come back, by a number that is never another page's (R20). It reads no wire
//! message but the first. [`Engines`] decides which engines run; what is carried and what is ended
//! are under one lock, so an engine is never ended with a line on its way ([S109]).

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hae_config::places::{Carry, Ended, Engines, HOME};
use hae_config::projects::{self, Refused};
use hae_protocol::wire::{PlacesRefusal, codes};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::sync::{Notify, mpsc};

use crate::mux::pairing_line;
use crate::{Notice, RING_BYTES, lock};

/// An engine that says nothing for this long after its start is ended; a page waits as long for the
/// end of the engine before its own.
const START_WITHIN: Duration = Duration::from_secs(10);
/// Lines that wait for an engine at most; the page that sends one more waits.
const WAITING: usize = 256;
/// How often the engines that rest are looked at, and the lost folders that may be back.
const LOOK: Duration = Duration::from_secs(2);

/// Why a page's connection ends: the reason of its WebSocket's close, one word the page knows
/// (`ui/src/wire/places.ts`).
pub(crate) const ASLEEP: &str = "asleep";
pub(crate) const STOPPED: &str = "stopped";
pub(crate) const VERSION: &str = "version";
pub(crate) const FULL: &str = "full";
/// Any other reason is a lost connection: the page connects again.
pub(crate) const LEAVING: &str = "the server stops";
const SLOW: &str = "this page does not read";

/// How the engines are started.
pub(crate) struct Start {
    /// This same `hae` ([`hae_config::child::launcher`]).
    pub program: PathBuf,
    /// The state folder, whose list says in which folder a place's engine runs (R1).
    pub state: PathBuf,
    pub version: String,
    /// Where the pages connect: what an engine offers them depends on it.
    pub port: u16,
    /// For every engine: the start mode, the live chats.
    pub args: Vec<OsString>,
    /// `--yolo`, for the engine of a project alone (R7).
    pub yolo: bool,
    /// The place `hae serve` was started in, which a bare address opens; `HOME`: no folder.
    pub first: String,
    /// `--model` and `--agent`, which the person named for that place.
    pub first_args: Vec<OsString>,
}

pub(crate) struct Hub {
    start: Start,
    notice: Notice,
    state: Mutex<State>,
    /// An engine is gone.
    gone: Notify,
}

#[derive(Default)]
struct State {
    engines: Engines,
    running: HashMap<String, Engine>,
    /// The last number given to a connection: none is used twice.
    number: u64,
    stopping: bool,
}

struct Engine {
    /// What goes to it. Dropped, its channel closes: it saves its chats and ends.
    lines: Option<mpsc::Sender<String>>,
    pages: HashMap<u64, Page>,
    /// `--gone`: its folder was not there.
    lost: bool,
}

struct Page {
    said: mpsc::UnboundedSender<Said>,
    /// Bytes that wait for the browser.
    waiting: Arc<AtomicUsize>,
}

/// What a page is told.
pub(crate) enum Said {
    Line(String),
    /// Its connection ends, for this reason.
    End(&'static str),
}

/// Why a page got no engine.
pub(crate) enum NotOpened {
    End(&'static str),
    /// An answer to its `initialize`: the place is none it may open.
    Refused(PlacesRefusal, String),
}

impl Hub {
    pub(crate) fn new(start: Start, notice: Notice) -> Arc<Self> {
        Arc::new(Self {
            start,
            notice,
            state: Mutex::default(),
            gone: Notify::new(),
        })
    }

    /// The query of the address that opens the place this server was started in.
    pub(crate) fn first_query(&self) -> Option<String> {
        (self.start.first != HOME).then(|| format!("place={}", self.start.first))
    }

    /// Connects a page of `pairing` to the engine of `place`, started when none runs; `first` is its
    /// `initialize`, whose token was checked and stays here. A new connection is the person's own act, so it is also
    /// **Start again** for an engine that died.
    pub(crate) async fn open(
        self: &Arc<Self>,
        place: &str,
        pairing: usize,
        first: &str,
    ) -> Result<Carried, NotOpened> {
        let folder = self.folder(place).await?;
        let lost = folder.as_ref().is_some_and(|(_, gone)| *gone);
        let by = tokio::time::Instant::now() + START_WITHIN;
        let (first, token) = without_token(first);
        let (mut carried, lines) = loop {
            let gone = self.gone.notified();
            tokio::pin!(gone);
            gone.as_mut().enable();
            {
                let mut state = lock(&self.state);
                let state = &mut *state;
                if state.stopping {
                    return Err(NotOpened::End(LEAVING));
                }
                if !lost && state.running.get(place).is_some_and(|e| e.lost) {
                    // Its folder was found again: another engine, in the folder.
                    state.end(place);
                }
                match state.engines.start(place, Instant::now()) {
                    Carry::Send => break self.join(state, place)?,
                    Carry::Start { end } => {
                        if let Some(idle) = end {
                            state.close(&idle);
                        }
                        let (lines, queue) = mpsc::channel(WAITING);
                        let engine = Engine {
                            lines: Some(lines),
                            pages: HashMap::new(),
                            lost,
                        };
                        state.running.insert(place.to_owned(), engine);
                        let command = self.command(place, folder.as_ref());
                        tokio::spawn(self.clone().live(place.to_owned(), command, queue));
                        break self.join(state, place)?;
                    }
                    Carry::Wait => {}
                    Carry::Full => return Err(NotOpened::End(FULL)),
                    Carry::Ended(how) => return Err(NotOpened::End(word(how))),
                }
            }
            if tokio::time::timeout_at(by, gone).await.is_err() {
                return Err(NotOpened::End(STOPPED));
            }
        };
        carried.token = token;
        // One that died already says so to the page itself.
        let n = carried.number;
        let _ = lines.send(format!("{n}\t{}", pairing_line(pairing))).await;
        let _ = lines.send(format!("{n}\t{first}")).await;
        Ok(carried)
    }

    /// R1, R2: the folder the list has for `place`, judged again, and whether it is gone.
    async fn folder(&self, place: &str) -> Result<Option<(PathBuf, bool)>, NotOpened> {
        if place == HOME {
            return Ok(None);
        }
        let (state, id) = (self.start.state.clone(), place.to_owned());
        let found = tokio::task::spawn_blocking(move || projects::place(&state, &id)).await;
        match found {
            Ok(Ok(found)) => Ok(Some(found)),
            Ok(Err(Refused::Why(why))) => Err(NotOpened::Refused(
                why,
                "that project cannot be opened".into(),
            )),
            Ok(Err(e)) => Err(NotOpened::Refused(PlacesRefusal::Gone, e.to_string())),
            Err(_) => Err(NotOpened::End(STOPPED)),
        }
    }

    fn join(
        self: &Arc<Self>,
        state: &mut State,
        place: &str,
    ) -> Result<(Carried, mpsc::Sender<String>), NotOpened> {
        state.number += 1;
        let number = state.number;
        let engine = state.running.get_mut(place);
        let engine = engine.ok_or(NotOpened::End(STOPPED))?;
        let lines = engine.lines.clone().ok_or(NotOpened::End(STOPPED))?;
        let (said, rx) = mpsc::unbounded_channel();
        let waiting = Arc::<AtomicUsize>::default();
        let page = Page {
            said,
            waiting: waiting.clone(),
        };
        engine.pages.insert(number, page);
        let carried = Carried {
            hub: self.clone(),
            place: place.to_owned(),
            number,
            token: String::new(),
            said: rx,
            waiting,
        };
        Ok((carried, lines))
    }

    fn command(&self, place: &str, folder: Option<&(PathBuf, bool)>) -> Command {
        let how = &self.start;
        // Not through the launcher: it is the person's engine, with their whole environment.
        let mut command = Command::new(&how.program);
        command.args(["serve", "--app", "--parent", &how.version, "--behind"]);
        command.arg(how.port.to_string()).args(&how.args);
        if place == how.first {
            command.args(&how.first_args);
        }
        match folder {
            // It goes to the home itself, and from no folder that may be gone.
            None => command.arg("--no-project").current_dir("/"),
            Some((folder, true)) => {
                command.arg("--sleeps").arg("--gone").arg(folder);
                command.current_dir("/")
            }
            Some((folder, false)) => {
                if how.yolo {
                    command.arg("--yolo");
                }
                command.arg("--sleeps").current_dir(folder)
            }
        };
        command
    }

    /// The engine's life, from its start to its end, then what its pages are told of it.
    async fn live(self: Arc<Self>, place: String, command: Command, queue: mpsc::Receiver<String>) {
        let how = self.run(&place, command, queue).await;
        {
            let mut state = lock(&self.state);
            let asked = state.engines.gone(&place, how);
            let word = match () {
                () if state.stopping => LEAVING,
                () if asked => ASLEEP,
                () => word(how),
            };
            if let Some(engine) = state.running.remove(&place) {
                engine.tell_all(word);
            }
        }
        self.gone.notify_waiters();
    }

    async fn run(&self, place: &str, command: Command, mut queue: mpsc::Receiver<String>) -> Ended {
        // The system may look at a new program for seconds before it starts.
        let started = tokio::task::spawn_blocking(move || spawn(command)).await;
        let (mut child, channel) = match started {
            Ok(Ok(started)) => started,
            Ok(Err(e)) => {
                (self.notice)(format!("hae: an engine cannot start: {e}"));
                return Ended::Stopped;
            }
            Err(_) => return Ended::Stopped,
        };
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(say(stderr, self.notice.clone()));
        }
        let (reader, writer) = channel.into_split();
        let write = tokio::spawn(async move {
            let mut writer = BufWriter::new(writer);
            while let Some(line) = queue.recv().await {
                writer.write_all(line.as_bytes()).await?;
                writer.write_all(b"\n").await?;
                if queue.is_empty() {
                    writer.flush().await?;
                }
            }
            writer.shutdown().await
        });
        let mut lines = BufReader::with_capacity(64 * 1024, reader).lines();
        let (mut heard, mut how) = (false, Ended::Stopped);
        loop {
            let next = lines.next_line();
            let line = match heard {
                true => next.await,
                false => match tokio::time::timeout(START_WITHIN, next).await {
                    Ok(line) => line,
                    Err(_) => {
                        (self.notice)("hae: an engine does not answer: it was stopped".into());
                        let _ = child.start_kill();
                        break;
                    }
                },
            };
            let Ok(Some(line)) = line else { break };
            heard = true;
            match line.split_once('\t') {
                Some(("!", "idle")) => self.rests(place, true),
                Some(("!", "busy")) => self.rests(place, false),
                Some(("!", word)) if word.starts_with("version\t") => how = Ended::Version,
                Some((n, message)) => {
                    if let Ok(n) = n.parse() {
                        lock(&self.state).deliver(place, n, message);
                    }
                }
                None => {}
            }
        }
        write.abort();
        let _ = child.wait().await;
        how
    }

    fn rests(&self, place: &str, idle: bool) {
        (lock(&self.state).engines).said(place, idle, Instant::now());
    }

    /// D7: ends the engines that rest, and those of a lost folder that is back; until this server stops.
    pub(crate) async fn watch(self: Arc<Self>) {
        loop {
            tokio::time::sleep(LOOK).await;
            let lost: Vec<String> = {
                let mut state = lock(&self.state);
                for place in state.engines.sleepy(Instant::now()) {
                    state.close(&place);
                }
                (state.running.iter())
                    .filter(|(_, engine)| engine.lost)
                    .map(|(place, _)| place.clone())
                    .collect()
            };
            for place in lost {
                if let Ok(Some((_, false))) = self.folder(&place).await {
                    lock(&self.state).end(&place);
                }
            }
        }
    }

    /// Ends every engine, each as Ctrl+C ends `hae serve`: returns when every chat is saved.
    pub(crate) async fn stop(&self) {
        loop {
            let gone = self.gone.notified();
            tokio::pin!(gone);
            gone.as_mut().enable();
            {
                let mut state = lock(&self.state);
                state.stopping = true;
                for engine in state.running.values_mut() {
                    engine.lines = None;
                }
                if state.running.is_empty() {
                    return;
                }
            }
            gone.await;
        }
    }
}

impl State {
    /// Ends an engine that does not rest.
    fn end(&mut self, place: &str) {
        if self.engines.end(place) {
            self.close(place);
        }
    }

    /// Its channel closes, and its pages are told at once: what they send next is for the next engine.
    fn close(&mut self, place: &str) {
        if let Some(engine) = self.running.get_mut(place) {
            engine.lines = None;
            engine.tell_all(ASLEEP);
            engine.pages.clear();
        }
    }

    /// A line of the engine of `place` for its connection `n`; for one that is closed, nobody's.
    fn deliver(&mut self, place: &str, n: u64, message: &str) {
        let Some(engine) = self.running.get_mut(place) else {
            return;
        };
        let Some(page) = engine.pages.get(&n) else {
            return;
        };
        let before = page.waiting.fetch_add(message.len(), Ordering::AcqRel);
        if before as u64 > RING_BYTES {
            // It reads nothing: it gets a new start when it does.
            let _ = page.said.send(Said::End(SLOW));
            engine.leave(n);
            return;
        }
        let _ = page.said.send(Said::Line(message.to_owned()));
    }
}

impl Engine {
    fn tell_all(&self, word: &'static str) {
        for page in self.pages.values() {
            let _ = page.said.send(Said::End(word));
        }
    }

    /// The connection `n` is over.
    fn leave(&mut self, n: u64) {
        if self.pages.remove(&n).is_none() {
            return;
        }
        let Some(lines) = &self.lines else { return };
        // `<n>\t` alone. It must not be lost: the engine keeps a chat for a page that shows it.
        if let Err(mpsc::error::TrySendError::Full(line)) = lines.try_send(format!("{n}\t")) {
            let lines = lines.clone();
            tokio::spawn(async move { lines.send(line).await });
        }
    }
}

/// A page's connection to one engine, until it is dropped.
pub(crate) struct Carried {
    hub: Arc<Hub>,
    place: String,
    number: u64,
    token: String,
    said: mpsc::UnboundedReceiver<Said>,
    waiting: Arc<AtomicUsize>,
}

impl Carried {
    pub(crate) async fn next(&mut self) -> Said {
        let said = self.said.recv().await.unwrap_or(Said::End(LEAVING));
        if let Said::Line(line) = &said {
            self.waiting.fetch_sub(line.len(), Ordering::AcqRel);
        }
        said
    }

    /// Carries one message of the page; the answer when it is none a line can hold.
    pub(crate) async fn line(&self, text: &str) -> Option<String> {
        use crate::rpc::error;
        // R20: the rest of it would be read as a line of any number, so of another page's.
        if text.contains(['\n', '\r']) {
            let what = "a message is one line";
            return Some(error(None, codes::INVALID_REQUEST, what, None));
        }
        // R18: an `initialize` sent again would bring it.
        if !self.token.is_empty() && text.contains(&self.token) {
            let what = "initialize was sent already";
            return Some(error(None, codes::INVALID_REQUEST, what, None));
        }
        // A number with nothing after it closes the connection.
        if text.trim().is_empty() {
            return Some(error(None, codes::PARSE_ERROR, "not JSON", None));
        }
        let lines = {
            let mut state = lock(&self.hub.state);
            let engine = state.running.get(&self.place);
            let mine = engine.filter(|e| e.pages.contains_key(&self.number));
            // It ended, or is ending: this page is told already.
            let lines = mine?.lines.clone()?;
            if state.engines.line(&self.place, Instant::now()) != Carry::Send {
                return None;
            }
            lines
        };
        let _ = lines.send(format!("{}\t{text}", self.number)).await;
        None
    }
}

impl Drop for Carried {
    fn drop(&mut self) {
        if let Some(engine) = lock(&self.hub.state).running.get_mut(&self.place) {
            engine.leave(self.number);
        }
    }
}

fn word(how: Ended) -> &'static str {
    match how {
        Ended::Stopped => STOPPED,
        Ended::Version => VERSION,
    }
}

/// The `initialize` an engine gets, which is the page's without its token (R18), and that token.
fn without_token(text: &str) -> (String, String) {
    let mut message: Value = serde_json::from_str(text).unwrap_or_default();
    let params = message.get_mut("params").and_then(Value::as_object_mut);
    let token = params.and_then(|p| p.remove("token"));
    let token = token.as_ref().and_then(Value::as_str).unwrap_or_default();
    // On one line, whatever the page sent.
    (message.to_string(), token.to_owned())
}

/// The refusal of a place as the answer to `initialize`.
pub(crate) fn refusal(text: &str, why: PlacesRefusal, message: &str) -> String {
    let asked: Value = serde_json::from_str(text).unwrap_or_default();
    let id = serde_json::from_value(asked["id"].clone()).ok();
    let data = json!({ "reason": why });
    crate::rpc::error(id, codes::OP_NOT_ALLOWED, message, Some(data))
}

/// The place an address of `/ws` names: `-` with none; `None` for what is no id (R1).
pub(crate) fn place_of(query: Option<&str>) -> Option<String> {
    let mut named = (query.unwrap_or_default().split('&')).filter_map(|p| p.strip_prefix("place="));
    match (named.next(), named.next()) {
        (None, _) => Some(HOME.to_owned()),
        (Some(id), None) if id == HOME || projects::is_id(id) => Some(id.to_owned()),
        _ => None,
    }
}

/// Starts an engine on one end of a new socket pair; the other end.
fn spawn(mut command: Command) -> std::io::Result<(Child, UnixStream)> {
    use std::os::fd::OwnedFd;
    // One at a time: until the pair is close-on-exec, another engine could get an end of it, and this
    // one's end would not be seen.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
    command
        .stdin(OwnedFd::from(theirs.try_clone()?))
        .stdout(OwnedFd::from(theirs))
        .stderr(Stdio::piped())
        // The terminal's Ctrl+C is for this process, which then ends each engine by its channel.
        .process_group(0);
    let child = command.spawn()?;
    // With it goes our copy of the engine's end.
    drop(command);
    ours.set_nonblocking(true)?;
    Ok((child, UnixStream::from_std(ours)?))
}

/// What an engine says to the person, in this terminal.
async fn say(stderr: tokio::process::ChildStderr, notice: Notice) {
    let mut stderr = BufReader::new(stderr);
    let mut line = Vec::new();
    // A line with no end is said in parts.
    while let Ok(1..) = (&mut stderr)
        .take(64 * 1024)
        .read_until(b'\n', &mut line)
        .await
    {
        notice(String::from_utf8_lossy(&line).trim_end().to_owned());
        line.clear();
    }
}

/// `folder` on the list, for a server started in it: its place; and what to say when it is none.
/// An error: the list itself cannot be used, so there is one place, as before.
pub(crate) fn started_in(
    state: &Path,
    folder: &Path,
) -> Result<(String, Option<&'static str>), Refused> {
    let why = match projects::add(state, folder, false) {
        Ok((project, _)) => return Ok((project.id, None)),
        Err(Refused::Why(why)) => why,
        Err(e) => return Err(e),
    };
    let said = match why {
        PlacesRefusal::Keys => "Haecceity does not open this folder: it holds keys.",
        PlacesRefusal::Protected => "Haecceity keeps its own files there: it cannot be a project.",
        PlacesRefusal::TooMany => "The list of projects is full: take one off it first.",
        _ => "This folder cannot be a project.",
    };
    Ok((HOME.to_owned(), Some(said)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_no_place_of_an_address() {
        for (query, place) in [
            (None, Some("-")),
            (Some(""), Some("-")),
            (Some("x=1"), Some("-")),
            (Some("place=-"), Some("-")),
            (Some("place=3fa9c1d2"), Some("3fa9c1d2")),
            (Some("place="), None),
            (Some("place=3FA9C1D2"), None),
            (Some("place=/Users/alice/code"), None),
            (Some("place=%2Ftmp"), None),
            (Some("place=3fa9c1d2&place=3fa9c1d3"), None),
        ] {
            assert_eq!(place_of(query).as_deref(), place, "{query:?}");
        }
    }

    /// A hub whose engines are `/bin/sh serve …`: the script `serve` of each place's folder. It writes
    /// down what it gets, says that it rests, and repeats each line. A place a folder.
    struct Fake {
        dir: tempfile::TempDir,
        hub: Arc<Hub>,
        places: Vec<String>,
    }

    const REPEATS: &str = "printf '!\\tidle\\n'
while IFS= read -r line; do printf '%s\\n' \"$line\" >> heard; printf '%s\\n' \"$line\"; done";

    impl Fake {
        fn new(scripts: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let state = dir.path().join("state");
            std::fs::create_dir(&state).unwrap();
            let mut places = Vec::new();
            for (n, script) in scripts.iter().enumerate() {
                let folder = dir.path().join(format!("p{n}"));
                std::fs::create_dir(&folder).unwrap();
                std::fs::write(folder.join("serve"), script).unwrap();
                places.push(started_in(&state, &folder).unwrap().0);
            }
            let start = Start {
                program: "/bin/sh".into(),
                state,
                version: "1".into(),
                port: 1,
                args: Vec::new(),
                yolo: false,
                first: HOME.into(),
                first_args: Vec::new(),
            };
            let hub = Hub::new(start, Arc::new(|_| {}));
            Self { dir, hub, places }
        }

        async fn open(&self, n: usize) -> Result<Carried, &'static str> {
            let opened = self.hub.open(&self.places[n], 7, INIT).await;
            opened.map_err(|why| match why {
                NotOpened::End(word) => word,
                NotOpened::Refused(..) => "refused",
            })
        }

        fn heard(&self, n: usize) -> String {
            let file = self.dir.path().join(format!("p{n}/heard"));
            std::fs::read_to_string(file).unwrap()
        }
    }

    const INIT: &str = "{\"id\":1,\n\"params\":{\"wire\":1,\"token\":\"T0KEN\"}}";

    impl Carried {
        async fn told(&mut self) -> Result<String, &'static str> {
            let said = tokio::time::timeout(START_WITHIN * 3, self.next()).await;
            match said.expect("a word in time") {
                Said::Line(line) => Ok(line),
                Said::End(word) => Err(word),
            }
        }
    }

    /// R18, R19, R20: what an engine reads.
    #[tokio::test]
    async fn the_token_does_not_reach_an_engine() {
        let fake = Fake::new(&[REPEATS]);
        let mut page = fake.open(0).await.unwrap();
        let parents = "!{\"pairing\":\"7\"}";
        assert_eq!(page.told().await.unwrap(), parents);
        assert_eq!(
            page.told().await.unwrap(),
            r#"{"id":1,"params":{"wire":1}}"#
        );
        // A page's own word on its pairing is a line like any other, after the parent's.
        assert_eq!(page.line("!{\"pairing\":\"0\"}").await, None);
        assert_eq!(page.told().await.unwrap(), "!{\"pairing\":\"0\"}");
        for text in [
            INIT,
            "{\"token\":\"T0KEN\"}",
            "{}\r2\t{}",
            "{}\n2\t{}",
            "",
            " \u{a0}",
        ] {
            assert!(page.line(text).await.is_some(), "{text:?}");
        }
        assert_eq!(page.line("last").await, None);
        assert_eq!(page.told().await.unwrap(), "last");
        // Its end is told, and its number is nobody's again.
        drop(page);
        let mut other = fake.open(0).await.unwrap();
        for _ in 0..2 {
            other.told().await.unwrap();
        }
        fake.hub.stop().await;
        let heard = fake.heard(0);
        assert!(!heard.contains("T0KEN"), "{heard}");
        let lines: Vec<_> = heard.lines().collect();
        assert_eq!(
            lines[..2],
            [
                &format!("1\t{parents}"),
                "1\t{\"id\":1,\"params\":{\"wire\":1}}"
            ]
        );
        assert_eq!(lines[2..5], ["1\t!{\"pairing\":\"0\"}", "1\tlast", "1\t"]);
        assert_eq!(lines[5], format!("2\t{parents}"));
        assert_eq!(other.told().await, Err(LEAVING));
        assert!(matches!(fake.open(0).await, Err(LEAVING)));
    }

    /// R21: the most at once; one that rests makes room, and its page is told that it sleeps.
    #[tokio::test]
    async fn a_place_too_many_waits_for_one_that_rests() {
        use hae_config::places::PROJECTS_AT_ONCE as MOST;
        let busy = REPEATS.replace("idle", "busy");
        let mut scripts = vec![busy.as_str(); MOST];
        scripts.push(REPEATS);
        let fake = Fake::new(&scripts);
        let mut pages = Vec::new();
        for n in 0..MOST {
            pages.push(fake.open(n).await.unwrap());
            pages[n].told().await.unwrap();
        }
        assert_eq!(fake.open(MOST).await.err(), Some(FULL));
        assert_eq!(fake.hub.state.lock().unwrap().running.len(), MOST);
        fake.hub.rests(&fake.places[1], true);
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let mut new = fake.open(MOST).await.unwrap();
        new.told().await.unwrap();
        pages[1].told().await.unwrap();
        assert_eq!(pages[1].told().await, Err(ASLEEP));
        // The others go on.
        assert_eq!(pages[0].line("on").await, None);
        pages[0].told().await.unwrap();
        assert_eq!(pages[0].told().await.unwrap(), "on");
        fake.hub.stop().await;
    }

    #[tokio::test]
    async fn an_engine_that_ends_by_itself_says_why_to_its_pages_alone() {
        let fake = Fake::new(&["exit 2", "printf '!\\tversion\\t9\\n'; exit 2", REPEATS]);
        let mut lives = fake.open(2).await.unwrap();
        for (n, word) in [(0, STOPPED), (1, VERSION)] {
            // It may be gone before the page is told anything.
            let mut page = fake.open(n).await.unwrap();
            assert_eq!(page.told().await, Err(word));
            assert_eq!(page.line("{}").await, None);
        }
        assert_eq!(lives.line("on").await, None);
        for _ in 0..2 {
            lives.told().await.unwrap();
        }
        assert_eq!(lives.told().await.unwrap(), "on");
        fake.hub.stop().await;
    }
}
