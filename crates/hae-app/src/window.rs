//! The windows: `tao` (window and event loop), `wry` (the system's webview), `muda` (the menu). What the
//! two systems do differently is in `window/macos.rs` and `window/linux.rs`, with the same functions.
//! Everything the webview, the menu and the engine say arrives as an [`Event`], so all state is
//! changed on the main thread, in order.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use muda::accelerator::{CMD_OR_CTRL, Key, KeyAccelerator};
use muda::{Menu, MenuEvent, MenuItem, Submenu};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event as LoopEvent, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget as Target};
use tao::window::{UserAttentionType, Window, WindowBuilder};
use wry::http::Response;
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionResponse, RequestAsyncResponder as Responder,
    WebView, WebViewBuilder,
};

use crate::channel::{Answer, Channel, End};
use crate::engine::{Engine, News};
use crate::page::{self, Running, Said};
use crate::settings::{self, Theme};
use crate::shell::{self, Env};
use crate::{again, links, one, words};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;

type Error = Box<dyn std::error::Error>;

/// How long the page may take to say it is there, before a closing question that says "may".
const PAGE_ANSWERS: Duration = Duration::from_millis(500);
/// How long the engine may take to save its chats once the window is gone.
const ENGINE_ENDS: Duration = Duration::from_secs(10);
/// `--sunk` of `ui/src/theme.css`: what is seen before the page paints.
const DARK: (u8, u8, u8, u8) = (0x11, 0x11, 0x10, 0xff);
const LIGHT: (u8, u8, u8, u8) = (0xf2, 0xf2, 0xef, 0xff);

const TEXT: &str = "text/plain; charset=utf-8";

/// What stops an engine's work, after a question when something runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    /// This window.
    Close(u64),
    Reload(u64),
    /// Every window.
    Quit,
    /// Every window, and the new version opens on the same folders. The window whose person was told
    /// that its turns stop.
    Again(Option<u64>),
}

enum Event {
    /// Of the page in the window of this number.
    Page(u64, Page),
    /// Of the engine behind this [`Link`].
    Answer(u64, Answer),
    News(u64, News),
    Menu(MenuEvent),
    Licenses,
    /// The login shell's environment, or that it could not be read.
    Shell(Option<Env>),
    /// Another start of the app gives its folder.
    Given(one::Given),
    /// Show the folder picker.
    Pick,
    Picked(Option<PathBuf>),
    /// For the question of this number: this window's page is alive, or (none) the time is over.
    Alive(u64, Option<u64>),
    Decided(Act, bool),
    /// Whether a new version is there to open again as, and [`Act::Again`]'s window.
    Checked(bool, Option<u64>),
}

enum Page {
    /// `window.ipc.postMessage`.
    Said(String),
    /// `/rx`.
    Asks(Responder),
    /// `/start`.
    Start(Responder),
    /// A page starts: the first, or one loaded again.
    Loads,
    Loaded,
    /// The page's process died.
    Died,
}

/// One page with one engine: the engine takes one connection, and a page needs a fresh one.
struct Link {
    number: u64,
    channel: Arc<Channel>,
    to_engine: Sender<String>,
    /// Until the engine starts.
    from_page: Option<Receiver<String>>,
    engine: Option<Engine>,
    /// The page has spoken or asked on it.
    used: bool,
    ended: bool,
}

impl Link {
    fn new(number: u64, proxy: &EventLoopProxy<Event>) -> Self {
        let (to_engine, from_page) = channel();
        let link = Self {
            number,
            channel: Arc::new(Channel::default()),
            to_engine,
            from_page: Some(from_page),
            engine: None,
            used: false,
            ended: false,
        };
        let (channel, proxy) = (link.channel.clone(), proxy.clone());
        std::thread::spawn(move || {
            channel.serve(|answer| drop(proxy.send_event(Event::Answer(number, answer))));
        });
        link
    }

    fn start(&mut self, common: &Common, folder: &Path) {
        // The shell is still asked: its answer starts every engine that waits.
        let Some(env) = &common.env else { return };
        let Some(input) = self.from_page.take() else {
            return;
        };
        let (number, proxy) = (self.number, common.proxy.clone());
        let news = move |news| drop(proxy.send_event(Event::News(number, news)));
        let channel = self.channel.clone();
        let mode = common.mode.as_deref();
        match Engine::start(&common.program, folder, mode, env, input, channel, news) {
            Ok(engine) => self.engine = Some(engine),
            Err(e) => {
                self.ended = true;
                self.channel.end(End::Stopped {
                    detail: format!("no channel for the engine: {e}"),
                });
            }
        }
    }

    /// Lets the page go; the engine, when it runs, saves its chats and is handed back.
    fn close(&mut self) -> Option<(u64, Engine)> {
        self.channel.close();
        let engine = self.engine.take().filter(|_| !self.ended)?;
        engine.close();
        Some((self.number, engine))
    }
}

/// What every window uses.
struct Common {
    program: PathBuf,
    /// This program's file as it was at the start: after an update the new one is there.
    app: Option<PathBuf>,
    /// `--permission-mode` of every engine, when the start was given one.
    mode: Option<String>,
    proxy: EventLoopProxy<Event>,
    /// What the login shell adds for the engines; `None` while it is asked.
    env: Option<Env>,
    /// It was asked and did not say: the page tells the person.
    unread: bool,
    measured: bool,
    /// The last number given to a window, a [`Link`] or a question.
    last: u64,
}

impl Common {
    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }
}

/// One window on a project. Its webview goes before it.
struct Pane {
    webview: WebView,
    window: Window,
    folder: PathBuf,
    link: Link,
    /// The engine of the page before, saving its chats: the next starts when it is gone.
    leaving: Option<(u64, Engine)>,
    asks: Option<Responder>,
    /// The project's name, as shown.
    project: String,
    running: Option<Running>,
    zoom: f64,
    /// When the page's process last died.
    died: Option<Instant>,
}

impl Pane {
    /// Whether something may run in it.
    fn busy(&self) -> bool {
        self.link.used && !self.link.ended
    }

    /// A new connection for the page, its engine started once the one before is gone.
    fn renew(&mut self, common: &mut Common) {
        let next = Link::new(common.number(), &common.proxy);
        let mut old = std::mem::replace(&mut self.link, next);
        self.asks = None;
        if let Some(engine) = old.close() {
            self.leaving = Some(engine);
        }
        if self.leaving.is_none() {
            self.link.start(common, &self.folder);
        }
    }

    /// The page says what runs: the Dock icon bounces once when an ask waits or a turn ends while
    /// the person looks elsewhere (§3.3).
    fn runs(&mut self, now: Running) {
        let before = self.running.replace(now).unwrap_or_default();
        if (now.waiting && !before.waiting || now.turns < before.turns) && !self.window.is_focused()
        {
            self.window
                .request_user_attention(Some(UserAttentionType::Informational));
        }
    }
}

/// The question that is open, or about to be.
struct Question {
    number: u64,
    act: Act,
    /// The windows it is about, and those whose page answered.
    about: Vec<u64>,
    alive: BTreeSet<u64>,
    /// The window it is drawn on, once it is.
    on: Option<u64>,
}

struct App {
    common: Common,
    state: Option<PathBuf>,
    theme: Theme,
    panes: BTreeMap<u64, Pane>,
    /// The window used last: the menu acts on it.
    front: u64,
    /// Engines whose window is closed, saving their chats.
    ending: Vec<(u64, Engine)>,
    licenses: Option<(Window, WebView)>,
    question: Option<Question>,
    /// The folder picker is open, on a window of its own when there is no other.
    picking: bool,
    bare: Option<Window>,
    menu: Menu,
    /// File › Open Recent.
    recent: Submenu,
    socket: Option<one::Socket>,
    /// The versions are being asked (`again.rs`).
    checking: bool,
    /// The end is followed by the new version on the same folders.
    again: bool,
}

/// Opens the window on `folder`, or the folder picker without one; returns only when it cannot. The
/// process ends with its last window. `ask_shell`: it was not started from a terminal.
pub fn run(
    program: PathBuf,
    folder: Option<PathBuf>,
    state: Option<PathBuf>,
    ask_shell: bool,
    mode: Option<String>,
) -> Result<Infallible, Error> {
    // For the measurements and the tests, on a person's machine: the window takes no focus and has
    // no Dock icon, and the times of the start go to stderr. It gives nobody any power.
    let measured = std::env::var_os("HAE_APP_MEASURE").is_some();
    let events = system::events(measured)?;
    let proxy = events.create_proxy();
    if ask_shell {
        let proxy = proxy.clone();
        std::thread::spawn(move || drop(proxy.send_event(Event::Shell(shell::login()))));
    }
    // Without it, each start is a copy of its own. A copy with a mode takes no other start's
    // folder: its mode is not what that start asked for.
    let given = proxy.clone();
    let socket = state
        .as_deref()
        .filter(|_| mode.is_none())
        .and_then(|state| {
            one::listen(state, move |folder| {
                drop(given.send_event(Event::Given(folder)));
            })
            .ok()
        });
    #[cfg(debug_assertions)]
    if std::env::var_os("HAE_TEST_MENU").is_some() {
        test_menu(proxy.clone());
    }

    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        drop(menu_proxy.send_event(Event::Menu(event)));
    })));
    let recent = Submenu::new("Open Recent", false);
    let menu = system::menu(&recent)?;

    let mut app = App {
        common: Common {
            program,
            app: std::env::current_exe().and_then(std::fs::canonicalize).ok(),
            mode,
            proxy,
            env: (!ask_shell).then(Vec::new),
            unread: false,
            measured,
            last: 0,
        },
        theme: state.as_deref().map(settings::theme).unwrap_or_default(),
        state,
        panes: BTreeMap::new(),
        front: 0,
        ending: Vec::new(),
        licenses: None,
        question: None,
        picking: false,
        bare: None,
        menu,
        recent,
        socket,
        checking: false,
        again: false,
    };
    app.list_recent();
    match folder {
        Some(folder) => app.open(folder, &events)?,
        // Once the loop runs: before, the picker would run one of its own.
        None => drop(app.common.proxy.send_event(Event::Pick)),
    }
    events.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        let ends = match event {
            LoopEvent::UserEvent(event) => app.on(event, target),
            LoopEvent::WindowEvent {
                window_id, event, ..
            } => {
                let pane = app.panes.iter().find(|(_, p)| p.window.id() == window_id);
                match (pane.map(|(id, _)| *id), event) {
                    (Some(id), WindowEvent::CloseRequested) => app.ask_first(Act::Close(id)),
                    (Some(id), WindowEvent::Focused(true)) => {
                        app.front = id;
                        // Seen: on Linux the window asks until it is told to stop.
                        app.panes[&id].window.request_user_attention(None);
                        false
                    }
                    (None, WindowEvent::CloseRequested) => {
                        app.licenses.take_if(|(window, _)| window.id() == window_id);
                        false
                    }
                    _ => false,
                }
            }
            LoopEvent::Reopen {
                has_visible_windows: false,
                ..
            } => {
                app.show(app.front);
                false
            }
            // Also when the system ends the app (the Dock's Quit, a log out).
            LoopEvent::LoopDestroyed => {
                app.end();
                false
            }
            _ => false,
        };
        if ends {
            *flow = ControlFlow::Exit;
        }
    })
}

impl App {
    /// True: the app ends.
    fn on(&mut self, event: Event, target: &Target<Event>) -> bool {
        match event {
            // A window that is closed says nothing more.
            Event::Page(id, said) => self.page(id, said),
            Event::Answer(number, answer) => {
                let unread = self.common.unread;
                if let Some(pane) = self.pane_of(number)
                    && let Some(responder) = pane.asks.take()
                {
                    let (status, body) = match answer {
                        Answer::Lines(lines) => (200, lines),
                        Answer::End(end) => (410, end.json()),
                    };
                    let shell = unread.then_some((page::SHELL, "unread".to_owned()));
                    respond(responder, status, TEXT, body.into_bytes().into(), "", shell);
                }
            }
            Event::News(number, News::Ready(project)) => {
                if let Some(pane) = self.pane_of(number) {
                    pane.project = words::name(&project);
                    pane.window.set_title(&pane.project);
                }
            }
            Event::News(number, News::Gone) => {
                self.ending.retain(|(ending, _)| *ending != number);
                if let Some(pane) = self.pane_of(number) {
                    pane.link.ended = true;
                }
                for pane in self.panes.values_mut() {
                    if pane.leaving.take_if(|(old, _)| *old == number).is_some() {
                        pane.link.start(&self.common, &pane.folder);
                    }
                }
            }
            Event::Licenses => {
                if let Some((window, _)) = &self.licenses {
                    window.set_focus();
                } else {
                    // Without it the page is as it was; the menu's About names the licence.
                    self.licenses = licenses(target, self.theme).ok();
                }
            }
            Event::Shell(env) => {
                self.common.unread = env.is_none();
                self.common.env = Some(env.unwrap_or_default());
                for pane in self.panes.values_mut().filter(|p| p.leaving.is_none()) {
                    pane.link.start(&self.common, &pane.folder);
                }
            }
            Event::Given(given) => {
                if self.go_to(given.folder.clone(), target) {
                    given.opened();
                }
            }
            Event::Pick => self.pick(target),
            Event::Picked(folder) => {
                self.picking = false;
                if let Some(folder) = folder.and_then(|f| f.canonicalize().ok()) {
                    self.go_to(folder, target);
                }
                // After the project's window, so the app is never without one.
                self.bare = None;
                return self.panes.is_empty();
            }
            Event::Menu(event) => return self.menu(event.id.as_ref(), target),
            Event::Alive(number, page) => {
                let Some(question) = &mut self.question else {
                    return false;
                };
                if question.number != number || question.on.is_some() {
                    return false;
                }
                question.alive.extend(page);
                if page.is_none() || question.alive.len() == question.about.len() {
                    return self.ask();
                }
            }
            Event::Decided(act, yes) => {
                self.question = None;
                return yes && self.perform(act);
            }
            Event::Checked(changed, told) => {
                self.checking = false;
                return changed && self.ask_first(Act::Again(told));
            }
        }
        false
    }

    fn page(&mut self, id: u64, said: Page) {
        let Some(pane) = self.panes.get_mut(&id) else {
            return;
        };
        match said {
            Page::Said(message) => match Said::read(&message) {
                Some(Said::Line(line)) => {
                    pane.link.used = true;
                    let _ = pane.link.to_engine.send(line);
                }
                Some(Said::Running(now)) => pane.runs(now),
                Some(Said::Theme(theme)) => {
                    pane.window.set_theme(look(theme));
                    self.theme = theme;
                    if let Some(state) = &self.state {
                        // Not kept, it still holds for this run.
                        let _ = settings::keep_theme(state, theme);
                    }
                }
                Some(Said::Installed { told }) => {
                    if !self.checking
                        && let Some(app) = self.common.app.clone()
                    {
                        self.checking = true;
                        let (engine, proxy) =
                            (self.common.program.clone(), self.common.proxy.clone());
                        std::thread::spawn(move || {
                            let changed = again::changed(&engine, &app);
                            drop(proxy.send_event(Event::Checked(changed, told.then_some(id))));
                        });
                    }
                }
                None => {}
            },
            Page::Asks(responder) => {
                pane.link.used = true;
                pane.asks = Some(responder);
                pane.link.channel.ask();
            }
            // By the person's click only; a running engine is not started again.
            Page::Start(responder) => {
                let ended = pane.link.ended;
                if ended {
                    pane.renew(&mut self.common);
                }
                let status = if ended { 204 } else { 409 };
                respond(responder, status, TEXT, vec![].into(), "", None);
            }
            Page::Loads => {
                pane.running = None;
                if pane.link.used {
                    pane.renew(&mut self.common);
                }
            }
            // shortcut: what ran stops with the page; keep it when the engine takes a second page.
            Page::Loaded => {
                // Debug builds only: the window's test drives the page (its links need a click, and
                // a script from here counts as one).
                #[cfg(debug_assertions)]
                if let Ok(script) = std::env::var("HAE_TEST_PAGE_SCRIPT") {
                    let _ = pane.webview.evaluate_script(&script);
                }
            }
            Page::Died => {
                // Once, not in a loop when it dies at its start.
                let again = pane.died.replace(Instant::now());
                if again.is_none_or(|at| at.elapsed() > Duration::from_secs(30)) {
                    let _ = pane.webview.reload();
                }
            }
        }
    }

    /// The window whose page this [`Link`] serves now.
    fn pane_of(&mut self, link: u64) -> Option<&mut Pane> {
        self.panes.values_mut().find(|p| p.link.number == link)
    }

    /// A new window on `folder`, with an engine of its own.
    fn open(&mut self, folder: PathBuf, target: &Target<Event>) -> Result<(), Error> {
        let id = self.common.number();
        let project = words::folder(&folder);
        let (width, height) = self
            .state
            .as_deref()
            .and_then(settings::size)
            .unwrap_or((1100.0, 760.0));
        let mut window =
            window(&project, self.theme).with_inner_size(LogicalSize::new(width, height));
        if let Some(front) = self.panes.get(&self.front)
            && let Ok(at) = front.window.outer_position()
        {
            // Not exactly over the one before.
            let at: LogicalPosition<f64> = at.to_logical(front.window.scale_factor());
            window = window.with_position(LogicalPosition::new(at.x + 28.0, at.y + 28.0));
        }
        if self.common.measured {
            // Covered, it would not paint; the pointer passing over it is not rest.
            window = window.with_focused(false).with_always_on_top(true);
        }
        // The engine first: it and the webview take their time at once.
        let mut link = Link::new(self.common.number(), &self.common.proxy);
        link.start(&self.common, &folder);
        let made = window
            .build(target)
            .map_err(Error::from)
            .and_then(|window| {
                if self.common.measured {
                    window.set_ignore_cursor_events(true)?;
                }
                let webview = webview(&window, id, self.theme, &self.common)?;
                system::opened(&self.menu, &window)?;
                Ok((window, webview))
            });
        let (window, webview) = match made {
            Ok(made) => made,
            Err(e) => {
                self.ending.extend(link.close());
                return Err(e);
            }
        };
        if let Some(state) = &self.state {
            // Not kept, the project is only missing from Open Recent.
            let _ = settings::keep_folder(state, &folder);
        }
        let pane = Pane {
            webview,
            window,
            folder,
            link,
            leaving: None,
            asks: None,
            project,
            running: None,
            zoom: 1.0,
            died: None,
        };
        self.panes.insert(id, pane);
        self.front = id;
        self.list_recent();
        Ok(())
    }

    /// The project's window comes to the front, or opens beside the others; false: it cannot.
    fn go_to(&mut self, folder: PathBuf, target: &Target<Event>) -> bool {
        let shown = |id: &u64| self.panes[id].folder == folder;
        // Of two on the same project, the one used last.
        let there = std::iter::once(&self.front)
            .filter(|front| self.panes.contains_key(front))
            .chain(self.panes.keys())
            .copied()
            .find(shown);
        if there.is_none()
            && let Err(e) = self.open(folder, target)
        {
            eprintln!("hae-app: the window cannot open: {e}");
            return false;
        }
        self.show(there.unwrap_or(self.front));
        true
    }

    /// Brings a window to the front.
    fn show(&self, id: u64) {
        if let Some(pane) = self.panes.get(&id).filter(|_| !self.common.measured) {
            system::show(&pane.window);
        }
    }

    /// Fills File › Open Recent.
    fn list_recent(&self) {
        while self.recent.remove_at(0).is_some() {}
        let folders = self.state.as_deref().map(settings::folders);
        // One that is not there now (a disk taken out) is left out, not forgotten.
        for folder in folders.iter().flatten().filter(|f| f.is_dir()) {
            // `&` alone would mark the next letter.
            let name = words::folder(folder).replace('&', "&&");
            let id = format!("{RECENT}{}", folder.display());
            let _ = self.recent.append(&MenuItem::with_id(id, name, true, None));
        }
        self.recent.set_enabled(!self.recent.items().is_empty());
    }

    /// The system's folder picker, on the window in front.
    fn pick(&mut self, target: &Target<Event>) {
        if self.picking {
            return;
        }
        if self.panes.is_empty() {
            // The picker needs a window: without one it would run a loop of its own inside `tao`'s
            // event, which a click on the Dock icon would enter a second time.
            let bare = window("Haecceity", self.theme)
                .with_inner_size(LogicalSize::new(1100.0, 760.0))
                .with_focused(!self.common.measured)
                .build(target);
            self.bare = bare.ok();
        }
        let front = self.panes.get(&self.front).map(|pane| &pane.window);
        let proxy = self.common.proxy.clone();
        let Some(on) = front.or(self.bare.as_ref()) else {
            drop(proxy.send_event(Event::Picked(None)));
            return;
        };
        self.picking = true;
        system::pick(on, move |folder| {
            drop(proxy.send_event(Event::Picked(folder)));
        });
    }

    fn menu(&mut self, id: &str, target: &Target<Event>) -> bool {
        #[cfg(debug_assertions)]
        match id.strip_prefix("test ") {
            // What the red button and ⌘W say, which need the focus.
            Some("close") => return self.ask_first(Act::Close(self.front)),
            #[cfg(target_os = "macos")]
            Some("bar") => {
                system::test_bar();
                return false;
            }
            #[cfg(target_os = "macos")]
            Some(at) if at.starts_with("click ") => {
                let mut at = at[6..].split(' ').filter_map(|n| n.parse().ok());
                if let (Some(x), Some(y)) = (at.next(), at.next()) {
                    system::test_click(x, y);
                }
                return false;
            }
            Some(key) => {
                system::test_key(key);
                return false;
            }
            None => {}
        }
        if let Some(folder) = id.strip_prefix(RECENT) {
            match Path::new(folder).canonicalize() {
                Ok(folder) if folder.is_dir() => drop(self.go_to(folder, target)),
                _ => self.list_recent(),
            }
            return false;
        }
        match id {
            "quit" => return self.ask_first(Act::Quit),
            "open" => {
                self.pick(target);
                return false;
            }
            _ => {}
        }
        let Some(pane) = self.panes.get_mut(&self.front) else {
            return false;
        };
        match id {
            "new" => {
                let folder = pane.folder.clone();
                if let Err(e) = self.open(folder, target) {
                    eprintln!("hae-app: the window cannot open: {e}");
                }
                return false;
            }
            "reload" => return self.ask_first(Act::Reload(self.front)),
            "close" => return self.ask_first(Act::Close(self.front)),
            "zoom-in" => pane.zoom = (pane.zoom + 0.1).min(3.0),
            "zoom-out" => pane.zoom = (pane.zoom - 0.1).max(0.5),
            "actual-size" => pane.zoom = 1.0,
            _ => {
                system::act(id, &pane.window, &pane.webview);
                return false;
            }
        }
        let _ = pane.webview.zoom(pane.zoom);
        false
    }

    /// Does `act`, after the question when something runs; true: the app ends now.
    fn ask_first(&mut self, act: Act) -> bool {
        if let Some(question) = &self.question {
            // One at a time: the open one is shown again.
            if let Some(on) = question.on {
                self.show(on);
            }
            return false;
        }
        let busy = |id: &u64| self.panes.get(id).is_some_and(Pane::busy);
        let about: Vec<u64> = match act {
            Act::Close(id) | Act::Reload(id) => vec![id],
            Act::Quit | Act::Again(_) => self.panes.keys().copied().collect(),
        };
        let about: Vec<u64> = about.into_iter().filter(busy).collect();
        if about.is_empty() {
            return self.perform(act);
        }
        let number = self.common.number();
        for id in about.iter().copied() {
            // What the page said last is true only while the page is alive.
            let proxy = self.common.proxy.clone();
            let _ = self.panes[&id]
                .webview
                .evaluate_script_with_callback("1", move |_| {
                    drop(proxy.send_event(Event::Alive(number, Some(id))));
                });
        }
        let proxy = self.common.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(PAGE_ANSWERS);
            drop(proxy.send_event(Event::Alive(number, None)));
        });
        self.question = Some(Question {
            number,
            act,
            about,
            alive: BTreeSet::new(),
            on: None,
        });
        false
    }

    /// Asks the question when something runs, or does its act.
    fn ask(&mut self) -> bool {
        let Some(question) = &mut self.question else {
            return false;
        };
        let act = question.act;
        // By project: two windows on one are one line.
        let mut projects: BTreeMap<&Path, (String, Option<Running>)> = BTreeMap::new();
        for id in &question.about {
            let Some(pane) = self.panes.get(id) else {
                continue;
            };
            let mut now = pane.running.filter(|_| question.alive.contains(id));
            if act == Act::Again(Some(*id)) {
                now = now.map(words::untold);
            }
            projects
                .entry(&pane.folder)
                .and_modify(|(_, all)| *all = words::both(*all, now))
                .or_insert_with(|| (pane.project.clone(), now));
        }
        let projects: Vec<_> = projects.into_values().collect();
        let asked = match act {
            Act::Reload(_) => projects
                .first()
                .and_then(|(project, now)| words::question(project, "Reloading", *now)),
            _ => words::quitting(&projects),
        };
        let on = match act {
            Act::Close(id) | Act::Reload(id) => id,
            Act::Again(Some(told)) => told,
            Act::Quit | Act::Again(None) => self.front,
        };
        let pane = self.panes.get_key_value(&on);
        let Some(((head, line), (on, pane))) = asked.zip(pane.or(self.panes.iter().next())) else {
            self.question = None;
            return self.perform(act);
        };
        question.on = Some(*on);
        let stop = match act {
            Act::Reload(_) => words::STOP_RELOAD,
            Act::Again(_) => words::STOP_AGAIN,
            _ => words::STOP,
        };
        let several = matches!(act, Act::Quit | Act::Again(_)) && self.panes.len() > 1;
        let keep = if several {
            words::KEEP_ALL
        } else {
            words::KEEP
        };
        #[cfg(debug_assertions)]
        if self.common.measured {
            eprintln!(
                "hae-app: asks {}",
                format!("{head} {line}").replace('\n', " ")
            );
        }
        self.show(*on);
        let proxy = self.common.proxy.clone();
        system::ask(&pane.window, &head, &line, [keep, stop], move |yes| {
            drop(proxy.send_event(Event::Decided(act, yes)));
        });
        false
    }

    fn perform(&mut self, act: Act) -> bool {
        match act {
            Act::Quit => true,
            Act::Again(_) => {
                self.again = true;
                true
            }
            Act::Close(id) => {
                self.keep_size(id);
                if let Some(mut pane) = self.panes.remove(&id) {
                    system::closes(&self.menu, &pane.window);
                    self.ending.extend(pane.link.close());
                    self.ending.extend(pane.leaving.take());
                }
                if self.front == id {
                    self.front = self.panes.keys().next_back().copied().unwrap_or_default();
                }
                self.panes.is_empty()
            }
            Act::Reload(id) => {
                // The page that starts gets its own engine ([`Page::Loads`]).
                if let Some(pane) = self.panes.get(&id) {
                    let _ = pane.webview.reload();
                }
                false
            }
        }
    }

    /// The next window has the size of this one.
    fn keep_size(&self, id: u64) {
        if let (Some(state), Some(pane)) = (&self.state, self.panes.get(&id))
            && let Some(size) = system::size(&pane.window)
        {
            let _ = settings::keep_size(state, size);
        }
    }

    /// Nothing is left running: every engine saves its chats and ends before the app does.
    fn end(&mut self) {
        // First: a start from now on is a copy of its own.
        self.socket = None;
        self.keep_size(self.front);
        self.licenses = None;
        for pane in self.panes.values_mut() {
            system::hide(&pane.window);
            self.ending.extend(pane.link.close());
            self.ending.extend(pane.leaving.take());
        }
        // A shell that is still asked.
        hae_config::tree::stop_all();
        let start = Instant::now();
        for (_, engine) in &self.ending {
            engine.wait(ENGINE_ENDS.saturating_sub(start.elapsed()));
        }
        if self.again
            && let Some(app) = &self.common.app
        {
            let front = self.panes.get(&self.front).map(|p| p.folder.clone());
            let folders = again::folders(self.panes.values().map(|p| p.folder.clone()), front);
            let env = self.common.env.as_deref().unwrap_or_default();
            // shortcut: that the shell did not answer is not said a second time; pass it on when someone misses it.
            again::open(
                app,
                &folders,
                self.common.mode.as_deref(),
                env,
                self.state.as_deref(),
            );
        }
    }
}

/// The menu ids of the recent folders: this, and the path.
const RECENT: &str = "recent:";

fn look(theme: Theme) -> Option<tao::window::Theme> {
    match theme {
        Theme::System => None,
        Theme::Dark => Some(tao::window::Theme::Dark),
        Theme::Light => Some(tao::window::Theme::Light),
    }
}

fn window(project: &str, theme: Theme) -> WindowBuilder {
    system::builder()
        .with_title(project)
        .with_theme(look(theme))
        .with_min_inner_size(LogicalSize::new(390.0, 320.0))
}

/// What every webview of the app has: our files and nothing else, nothing kept on disk, no
/// developer tools, no download, no camera (S4 to S8).
fn locked(window: &Window) -> WebViewBuilder<'_> {
    WebViewBuilder::new()
        .with_incognito(true)
        .with_devtools(false)
        .with_background_color(match window.theme() {
            tao::window::Theme::Light => LIGHT,
            _ => DARK,
        })
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false)
}

fn webview(window: &Window, id: u64, theme: Theme, common: &Common) -> Result<WebView, Error> {
    let say = || {
        let proxy = common.proxy.clone();
        move |said| drop(proxy.send_event(Event::Page(id, said)))
    };
    let (files, said, loads, died) = (say(), say(), say(), say());
    let opens = common.proxy.clone();
    let mut builder = locked(window)
        .with_asynchronous_custom_protocol(
            page::SCHEME.into(),
            move |_, request, responder| match (request.method().as_str(), request.uri().path()) {
                ("GET", "/rx") => files(Page::Asks(responder)),
                ("POST", "/start") => files(Page::Start(responder)),
                #[cfg(debug_assertions)]
                (_, path) if path.starts_with("/test-pause/") => {
                    let pause = path[12..].parse().unwrap_or_default();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(pause));
                        respond(responder, 200, TEXT, vec![].into(), "", None);
                    });
                }
                (_, path) => file(responder, path),
            },
        )
        .with_ipc_handler(move |request| {
            // On macOS the address is that of the frame that speaks; on Linux it is always the page's
            // [D16], and the page's policy lets no frame of another origin in.
            if page::is_page(&request.uri().to_string()) {
                said(Page::Said(request.into_body()));
            }
        })
        .with_navigation_handler(|to| page::may_open(&to))
        .with_new_window_req_handler(move |to, _| {
            if to == page::LICENSES {
                drop(opens.send_event(Event::Licenses));
            } else {
                links::open(&to);
            }
            NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |event, _| {
            loads(match event {
                PageLoadEvent::Started => Page::Loads,
                PageLoadEvent::Finished => Page::Loaded,
            });
        })
        .with_url(page::ADDRESS);
    if theme != Theme::System {
        // Where the page looks for it (`ui/src/theme.ts`); this store ends with the window. Once: a page
        // loaded again keeps what the person chose since.
        builder = builder.with_initialization_script_for_main_only(
            format!(
                "if (!sessionStorage.getItem('hae.theme')) {{ sessionStorage.setItem('hae.theme', 'given'); \
                 localStorage.setItem('hae.theme', '{}'); }}",
                theme.name()
            ),
            true,
        );
    }
    if common.measured {
        eprintln!("hae-app: window {}", now());
        builder = builder.with_document_title_changed_handler(|title| {
            if let Some(ms) = title.strip_prefix("painted ") {
                eprintln!("hae-app: painted {ms}");
            }
        });
        builder = builder.with_initialization_script_for_main_only(PAINTED, true);
    }
    #[cfg(debug_assertions)]
    if std::env::var_os("HAE_TEST_PAGE_SCRIPT").is_some() {
        builder = builder.with_initialization_script_for_main_only(CLOCK, false);
    }
    system::webview(builder, window, move || died(Page::Died))
}

/// Says the time of the first paint with something in it, in the title, which only we read.
const PAINTED: &str = "new PerformanceObserver((list) => {
  for (const e of list.getEntriesByName('first-contentful-paint'))
    document.title = 'painted ' + Math.round(performance.timeOrigin + e.startTime);
}).observe({ type: 'paint', buffered: true });";

/// Debug builds only: behind a locked screen the webview draws no frame, and the page changes only on one,
/// and its timers are seconds late; an answer of ours is not. With these a test can run there.
#[cfg(debug_assertions)]
const CLOCK: &str = "if (document.hidden && parent !== self) {
  for (const f of ['requestAnimationFrame', 'cancelAnimationFrame', 'setTimeout', 'clearTimeout'])
    self[f] = parent[f].bind(parent);
} else if (document.hidden) {
  const ask = fetch, waiting = new Set();
  let last = 0;
  const after = (ms, run) => {
    const id = ++last;
    waiting.add(id);
    ask('/test-pause/' + Math.max(0, Math.ceil(ms || 0))).then(() => waiting.delete(id) && run());
    return id;
  };
  requestAnimationFrame = (draw) => after(16, () => draw(performance.now()));
  setTimeout = (run, ms, ...more) => after(ms, () => run(...more));
  cancelAnimationFrame = clearTimeout = (id) => void waiting.delete(id);
}";

fn now() -> u128 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis()
}

/// The licences page in a small window of its own: a file, no channel.
fn licenses(target: &Target<Event>, theme: Theme) -> Result<(Window, WebView), Error> {
    let window = window("Licences", theme)
        .with_inner_size(LogicalSize::new(720.0, 640.0))
        .build(target)?;
    let builder = locked(&window)
        .with_asynchronous_custom_protocol(page::SCHEME.into(), |_, request, responder| {
            file(responder, request.uri().path());
        })
        .with_navigation_handler(|to| to == page::LICENSES)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_url(page::LICENSES);
    let webview = system::webview(builder, &window, || {})?;
    Ok((window, webview))
}

fn file(responder: Responder, path: &str) {
    match page::file(path) {
        Some((kind, bytes)) => respond(responder, 200, kind, bytes.into(), path, None),
        None => respond(responder, 404, TEXT, vec![].into(), path, None),
    }
}

fn respond(
    responder: Responder,
    status: u16,
    kind: &str,
    body: Cow<'static, [u8]>,
    path: &str,
    more: Option<(&'static str, String)>,
) {
    let mut answer = Response::builder()
        .status(status)
        .header("content-type", kind);
    for (name, value) in page::headers(path).chain(more) {
        answer = answer.header(name, value);
    }
    // Every part is ours and well formed.
    if let Ok(answer) = answer.body(body) {
        responder.respond(answer);
    }
}

/// An item of the menu with its id and its key, held with ⌘ or Ctrl.
fn item(id: &str, text: &str, key: Option<&str>) -> muda::Result<MenuItem> {
    let item = MenuItem::with_id(id, text, true, None);
    // The character, not its place on a US keyboard.
    item.set_key_accelerator(
        key.map(|key| KeyAccelerator::new(CMD_OR_CTRL, Key::Character(key.to_owned()))),
    )?;
    Ok(item)
}

/// Debug builds only: the window's test chooses in the menu by its ids, one a line on stdin;
/// `test close` closes the window in front, and in the open question `test esc` and `test enter` press
/// the key and `test stop` chooses the second button. `test click x y` (macOS) is a click of the mouse
/// there in the page, and `test bar` says what the system has of the window's title bar.
#[cfg(debug_assertions)]
fn test_menu(proxy: EventLoopProxy<Event>) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            drop(proxy.send_event(Event::Menu(MenuEvent { id: line.into() })));
        }
    });
}
