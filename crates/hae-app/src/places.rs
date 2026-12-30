//! The engines under the windows, one a place (SIDEBAR.md §2.2, §2.3): which run, the lines of each page to
//! them and back, and the window's words about their ends. The pages name a place by the id the list
//! (`projects.json`) gives it; the folder is read from that list, never from a page (R1). Everything here
//! is called on one thread, which never waits for a disk or an engine.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use hae_config::places::{Carry, Ended, Engines, HOME, SLEEPS_AFTER, tilde};
use hae_config::projects::{self, Project, Refused};
use hae_protocol::wire::PlacesRefusal;
use serde_json::{Value, json};

use crate::channel::Channel;
use crate::engine::{End, Engine, News, What};
use crate::page::Pick;
use crate::shell::Env;

/// Lines that wait for an engine that starts or ends, at most ([S109]).
const LINES: usize = 256;
/// How long they wait. Not for the home engine: its page says itself that it takes long.
const STARTS: Duration = Duration::from_secs(10);
/// How long the engine of a gone folder may take to end once the folder is found.
const ENDS: Duration = Duration::from_secs(10);
const SLOW: &str = "the engine did not answer for 10 seconds";

/// Held while a gone project's folder is changed on the list, so no engine starts in the lost one meanwhile.
static FINDING: Mutex<()> = Mutex::new(());

/// What comes back to [`Places::heed`], on its thread.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// Of the engine of this number.
    News(u64, News),
    /// The engine of this number had its time to start, or (`true`) to end for the lines that wait.
    Late(u64, bool),
    /// Look at the engines that rest.
    Rest,
}

/// One connection of one page, as the engine's reader sees it.
struct Route {
    channel: Arc<Channel>,
    open: AtomicBool,
}

type Routes = Arc<Mutex<HashMap<u64, Arc<Route>>>>;

fn lock(routes: &Routes) -> std::sync::MutexGuard<'_, HashMap<u64, Arc<Route>>> {
    routes.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Page {
    channel: Arc<Channel>,
    /// Its connections: the place and the number, never used twice.
    open: HashMap<String, u64>,
}

struct Awake {
    number: u64,
    to: Sender<String>,
    /// Until the engine starts.
    from: Option<Receiver<String>>,
    engine: Option<Engine>,
    routes: Routes,
    heard: bool,
    idle: bool,
    /// Lines sent before it was heard.
    early: usize,
    /// Lines that wait for its end: the page, the connection, the line.
    held: Vec<(u64, u64, String)>,
}

pub struct Places {
    program: PathBuf,
    state: Option<PathBuf>,
    /// `--permission-mode` of every engine, when the start was given one.
    pub mode: Option<String>,
    /// What the login shell adds; `None` while it is asked, and no engine starts.
    env: Option<Env>,
    tell: Arc<dyn Fn(Event) + Send + Sync>,
    table: Engines,
    awake: HashMap<String, Awake>,
    pages: HashMap<u64, Page>,
    /// How the engines ended that nobody here ended.
    dead: HashMap<String, End>,
    /// **Start again** was refused for them: as many run as may.
    crowded: HashSet<String>,
    /// Engines given up, saving their chats.
    ending: Vec<(u64, Engine)>,
    /// The last number given to an engine or a connection.
    last: u64,
    looking: bool,
}

impl Places {
    pub fn new(
        program: PathBuf,
        state: Option<PathBuf>,
        mode: Option<String>,
        env: Option<Env>,
        tell: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        Self {
            program,
            state,
            mode,
            env,
            tell: Arc::new(tell),
            table: Engines::default(),
            awake: HashMap::new(),
            pages: HashMap::new(),
            dead: HashMap::new(),
            crowded: HashSet::new(),
            ending: Vec::new(),
            last: 0,
            looking: false,
        }
    }

    pub fn env(&self) -> &[(OsString, OsString)] {
        self.env.as_deref().unwrap_or_default()
    }

    /// The shell has answered: the engines that wait for it start.
    pub fn set_env(&mut self, env: Env) {
        self.env = Some(env);
        let places: Vec<String> = self.awake.keys().cloned().collect();
        for place in places {
            self.launch(&place);
        }
    }

    pub fn add_page(&mut self, page: u64, channel: Arc<Channel>) {
        let open = HashMap::new();
        self.pages.insert(page, Page { channel, open });
    }

    /// The page is gone: its connections end, and what runs in the engines goes on.
    pub fn remove_page(&mut self, page: u64) {
        let Some(gone) = self.pages.remove(&page) else {
            return;
        };
        gone.channel.close();
        for (place, n) in gone.open {
            if let Some(engine) = self.awake.get(&place)
                && let Some(route) = lock(&engine.routes).remove(&n)
            {
                route.open.store(false, Ordering::Release);
                let _ = engine.to.send(format!("{n}\t"));
            }
        }
    }

    /// Whether an engine runs in which something could.
    pub fn any(&self) -> bool {
        !self.awake.is_empty()
    }

    /// Starts the engine of `place` before a page asks: the window and it take their time at once.
    pub fn warm(&mut self, place: &str) {
        if !self.awake.contains_key(place)
            && let Carry::Start { end } = self.table.line(place, Instant::now())
        {
            self.begin(place, end);
        }
    }

    /// A wire line of `page` for the engine of `place`, which starts for it.
    pub fn line(&mut self, page: u64, place: &str, line: &str) {
        let Some(from) = self.pages.get_mut(&page) else {
            return;
        };
        if !from.open.contains_key(place) {
            // One that crossed with the end of its connection: the page was told, and says it again.
            if !opens(line) {
                return;
            }
            self.last += 1;
            from.open.insert(place.to_owned(), self.last);
        }
        self.carry(page, place, line);
    }

    fn carry(&mut self, page: u64, place: &str, line: &str) {
        match self.table.line(place, Instant::now()) {
            Carry::Send => {}
            Carry::Start { end } => self.begin(place, end),
            Carry::Wait => return self.hold(page, place, line),
            Carry::Full => return self.refuse(page, place, &full(place)),
            Carry::Ended(_) => {
                let word = match (self.crowded.remove(place), self.dead.get(place)) {
                    (false, Some(end)) => end.word(place),
                    _ => full(place),
                };
                return self.refuse(page, place, &word);
            }
        }
        let (Some(from), Some(engine)) = (self.pages.get(&page), self.awake.get_mut(place)) else {
            return;
        };
        // None: its engine ended at its start, and the page was told.
        let Some(n) = from.open.get(place).copied() else {
            return;
        };
        lock(&engine.routes).entry(n).or_insert_with(|| {
            Arc::new(Route {
                channel: from.channel.clone(),
                open: AtomicBool::new(true),
            })
        });
        let _ = engine.to.send(format!("{n}\t{line}"));
        engine.early += usize::from(!engine.heard);
        if engine.early > LINES && place != HOME {
            self.give_up(place);
        }
    }

    /// A line for an engine that is ending waits for the next one.
    fn hold(&mut self, page: u64, place: &str, line: &str) {
        let n = self.pages.get(&page).and_then(|p| p.open.get(place));
        let (Some(n), Some(engine)) = (n, self.awake.get_mut(place)) else {
            return;
        };
        engine.held.push((page, *n, line.to_owned()));
        let (number, held) = (engine.number, engine.held.len());
        if held == 1 {
            self.tell_in(STARTS, Event::Late(number, true));
        } else if held > LINES {
            self.give_up(place);
        }
    }

    /// The person's **Start again**; `false`: it runs already. At the limit it is taken, and the page's
    /// next line is told so.
    pub fn start_again(&mut self, place: &str) -> bool {
        match self.table.start(place, Instant::now()) {
            Carry::Start { end } => self.begin(place, end),
            Carry::Full => drop(self.crowded.insert(place.to_owned())),
            Carry::Send | Carry::Wait | Carry::Ended(_) => return false,
        }
        true
    }

    fn begin(&mut self, place: &str, end: Option<String>) {
        if let Some(other) = end {
            self.sleep(&other);
        }
        self.crowded.remove(place);
        self.dead.remove(place);
        self.last += 1;
        let (to, from) = channel();
        let engine = Awake {
            number: self.last,
            to,
            from: Some(from),
            engine: None,
            routes: Routes::default(),
            heard: false,
            idle: false,
            early: 0,
            held: Vec::new(),
        };
        self.awake.insert(place.to_owned(), engine);
        self.launch(place);
    }

    fn launch(&mut self, place: &str) {
        let Some(env) = &self.env else { return };
        let Some(engine) = self.awake.get_mut(place) else {
            return;
        };
        let Some(input) = engine.from.take() else {
            return;
        };
        let number = engine.number;
        let (state, id, mode) = (self.state.clone(), place.to_owned(), self.mode.clone());
        let (routes, from) = (engine.routes.clone(), place.to_owned());
        let tell = self.tell.clone();
        let started = Engine::start(
            &self.program,
            env,
            move || what(state.as_deref(), &id, mode.as_deref()),
            input,
            move |n, line| {
                // Not held while the page is behind.
                let route = lock(&routes).get(&n).cloned();
                if let Some(route) = route {
                    route.channel.push(&from, line, &route.open);
                }
            },
            move |news| tell(Event::News(number, news)),
        );
        match started {
            Ok(started) => {
                engine.engine = Some(started);
                if place != HOME {
                    self.tell_in(STARTS, Event::Late(number, false));
                }
            }
            Err(e) => {
                let detail = format!("no channel for the engine: {e}");
                self.gone(number, End::Stopped { detail });
            }
        }
    }

    fn tell_in(&self, after: Duration, event: Event) {
        let tell = self.tell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            tell(event);
        });
    }

    pub fn heed(&mut self, event: Event) {
        match event {
            Event::News(number, News::Gone(end)) => {
                self.ending.retain(|(ending, _)| *ending != number);
                self.gone(number, end);
            }
            Event::News(number, news) => {
                let found = self.awake.iter_mut().find(|(_, e)| e.number == number);
                let Some((place, engine)) = found else {
                    return;
                };
                if let News::Idle(idle) = news {
                    engine.idle = idle;
                    self.table.said(place, idle, Instant::now());
                    self.look(SLEEPS_AFTER);
                } else {
                    engine.heard = true;
                }
            }
            Event::Late(number, held) => {
                let late = self.awake.iter().find(|(_, e)| {
                    e.number == number && (if held { !e.held.is_empty() } else { !e.heard })
                });
                if let Some((place, _)) = late {
                    let place = place.clone();
                    self.give_up(&place);
                }
            }
            Event::Rest => {
                self.looking = false;
                for place in self.table.sleepy(Instant::now()) {
                    self.sleep(&place);
                }
                self.look(SLEEPS_AFTER / 4);
            }
        }
    }

    /// D7: looks again at the engines that rest, while there is one.
    fn look(&mut self, after: Duration) {
        let rests = |(place, e): (&String, &Awake)| place != HOME && e.idle;
        if !self.looking && self.awake.iter().any(rests) {
            self.looking = true;
            self.tell_in(after, Event::Rest);
        }
    }

    /// Ends the engine of `place`, which the table knows; its pages are told.
    fn sleep(&mut self, place: &str) {
        self.end_connections(place, &json!({"place": place, "end": "asleep"}));
        let Some(engine) = self.awake.get_mut(place) else {
            return;
        };
        engine.idle = false;
        match &engine.engine {
            Some(engine) => engine.close(),
            // The shell is still asked.
            None => {
                let (number, detail) = (engine.number, String::new());
                self.gone(number, End::Stopped { detail });
            }
        }
    }

    /// Ends the engine of a folder that was found again, whatever it does: it works in the lost one.
    pub fn end(&mut self, place: &str) -> Option<Engine> {
        // None: the shell is still asked, and the engine will start in the folder that was found.
        let engine = self.awake.get_mut(place)?.engine.take()?;
        // One that is ending already saves too: it is waited for as well.
        if self.table.end(place) {
            engine.close();
            self.end_connections(place, &json!({"place": place, "end": "asleep"}));
        }
        Some(engine)
    }

    /// The engine of `place` does not start, or does not end: the lines that wait are given back.
    fn give_up(&mut self, place: &str) {
        let end = End::Stopped {
            detail: SLOW.into(),
        };
        let Some(engine) = self.awake.get_mut(place) else {
            return;
        };
        if engine.heard {
            engine.held.clear();
            return self.end_connections(place, &end.word(place));
        }
        let (number, started) = (engine.number, engine.engine.take());
        self.gone(number, end);
        if let Some(started) = started {
            started.close();
            self.ending.push((number, started));
        }
    }

    fn gone(&mut self, number: u64, end: End) {
        let found = self.awake.iter().find(|(_, e)| e.number == number);
        let Some(place) = found.map(|(place, _)| place.clone()) else {
            return;
        };
        let how = match end {
            End::Stopped { .. } => Ended::Stopped,
            End::Version { .. } => Ended::Version,
        };
        let asked = self.table.gone(&place, how);
        if !asked {
            self.end_connections(&place, &end.word(&place));
            self.dead.insert(place.clone(), end);
        }
        let Some(engine) = self.awake.remove(&place) else {
            return;
        };
        for (page, n, line) in engine.held {
            let still = self.pages.get(&page).and_then(|p| p.open.get(&place));
            if still == Some(&n) {
                self.carry(page, &place, &line);
            }
        }
    }

    /// Every connection to `place` ends, with this word to its page.
    fn end_connections(&mut self, place: &str, word: &Value) {
        if let Some(engine) = self.awake.get(place) {
            for (_, route) in lock(&engine.routes).drain() {
                route.open.store(false, Ordering::Release);
            }
        }
        for page in self.pages.values_mut() {
            if page.open.remove(place).is_some() {
                page.channel.say(word);
            }
        }
    }

    fn refuse(&mut self, page: u64, place: &str, word: &Value) {
        if let Some(page) = self.pages.get_mut(&page) {
            page.open.remove(place);
            page.channel.say(word);
        }
    }

    /// Every engine saves its chats and ends; the caller waits for them.
    pub fn close(&mut self) -> Vec<Engine> {
        for page in self.pages.values() {
            page.channel.close();
        }
        let awake = self.awake.drain().filter_map(|(_, e)| e.engine);
        let all: Vec<Engine> = awake.chain(self.ending.drain(..).map(|(_, e)| e)).collect();
        all.iter().for_each(Engine::close);
        all
    }
}

fn full(place: &str) -> Value {
    json!({"place": place, "end": "full"})
}

/// The first line of a connection. Nothing else of the wire is read here.
fn opens(line: &str) -> bool {
    let line: Value = serde_json::from_str(line).unwrap_or_default();
    line["method"] == "initialize"
}

/// R1, R2: how the engine of `place` is started. A project's folder is the list's, judged again; one
/// that is gone is only named.
pub fn what(state: Option<&Path>, place: &str, mode: Option<&str>) -> Result<What, String> {
    let home = std::env::home_dir().unwrap_or_else(|| "/".into());
    let (folder, mut args): (PathBuf, Vec<OsString>) = if place == HOME {
        (home, vec!["--no-project".into()])
    } else {
        let state = state.ok_or("there is no state folder: HOME is not set")?;
        let _found = FINDING.lock().unwrap_or_else(PoisonError::into_inner);
        let (folder, gone) = projects::place(state, place).map_err(|e| match e {
            Refused::Why(PlacesRefusal::Gone) => "it is not on the list of projects".to_owned(),
            Refused::Why(_) => "its folder is private now, so it cannot be a project".to_owned(),
            e @ Refused::File { .. } => e.to_string(),
        })?;
        let sleeps = "--sleeps".into();
        match gone {
            false => (folder, vec![sleeps]),
            true => (home, vec![sleeps, "--gone".into(), folder.into()]),
        }
    };
    if let Some(mode) = mode {
        args.extend(["--permission-mode".into(), mode.into()]);
    }
    Ok(What { folder, args })
}

/// What a folder became: the word for the page, and the project's folder when one was opened.
pub type Taken = (Value, Option<PathBuf>);

/// A folder of the menu, of `hae app` or of another start of the app: a project of the list, or for the
/// home a chat with no folder (D10).
pub fn go(state: Option<&Path>, folder: &Path) -> Taken {
    let real = |path: &Path| path.canonicalize().ok();
    if real(folder).is_some() && real(folder) == std::env::home_dir().and_then(|h| real(&h)) {
        return (json!({ "go": HOME }), None);
    }
    match add(state, folder, false) {
        Ok(project) => (json!({ "go": project.id }), Some(project.path)),
        Err(why) => (json!({"picked": {"why": why}, "for": "open"}), None),
    }
}

/// What the system's picker gave for `pick`. It looks at the disk and may wait: not on the window's
/// thread. `end` ends the engine of a place and hands it back.
pub fn picked(
    state: Option<&Path>,
    pick: &Pick,
    folder: &Path,
    end: impl FnOnce(&str) -> Option<Engine>,
) -> Taken {
    let (what, project) = match pick {
        Pick::Open => ("open", add(state, folder, false)),
        // On the list only once the chat is there.
        Pick::Move => ("move", add(state, folder, true)),
        Pick::Find(id) => ("find", find(state, id, folder, end)),
    };
    match project {
        Ok(project) => {
            let home = std::env::home_dir().unwrap_or_default();
            let home = home.canonicalize().unwrap_or(home);
            let path = tilde(&project.path, &home);
            let picked = json!({"id": project.id, "name": project.name(), "path": path});
            let opened = (*pick == Pick::Open).then_some(project.path);
            (json!({"picked": picked, "for": what}), opened)
        }
        Err(why) => (json!({"picked": {"why": why}, "for": what}), None),
    }
}

fn add(state: Option<&Path>, folder: &Path, off: bool) -> Result<Project, Value> {
    let state = state.ok_or("file")?;
    projects::add(state, folder, off)
        .map(|(project, _)| project)
        .map_err(why)
}

/// §5.4. The engine that shows the chats of the lost folder is gone first: what it saves last still
/// names that folder.
fn find(
    state: Option<&Path>,
    id: &str,
    folder: &Path,
    end: impl FnOnce(&str) -> Option<Engine>,
) -> Result<Project, Value> {
    let state = state.ok_or("file")?;
    projects::judge(folder).map_err(|e| why(e.into()))?;
    let _finding = FINDING.lock().unwrap_or_else(PoisonError::into_inner);
    let lost = projects::find(state, id).map_err(why)?;
    if lost.is_some_and(|project| project.gone())
        && let Some(engine) = end(id)
    {
        engine.wait(ENDS);
    }
    projects::found(state, id, folder).map_err(why)
}

/// The page has a sentence for each reason, and one for any other.
fn why(refused: Refused) -> Value {
    match refused {
        Refused::Why(why) => json!(why),
        e @ Refused::File { .. } => {
            eprintln!("hae-app: {e}");
            json!("file")
        }
    }
}
