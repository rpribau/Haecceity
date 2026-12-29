//! The window on macOS: `tao` (window and event loop), `wry` (the system's webview), `muda` (the menu),
//! `rfd` (the closing question). Everything the webview, the menu and the engine say arrives as an
//! [`Event`], so all state is changed on the main thread, in order.

use std::borrow::Cow;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use muda::accelerator::{CMD_OR_CTRL, Key, KeyAccelerator};
use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tao::dpi::LogicalSize;
use tao::event::{Event as LoopEvent, WindowEvent};
use tao::event_loop::{
    ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget as Target,
};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS};
use tao::window::{UserAttentionType, Window, WindowBuilder};
use wry::http::Response;
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionResponse, RequestAsyncResponder as Responder,
    WebView, WebViewBuilder, WebViewBuilderExtDarwin,
};

use crate::channel::{Answer, Channel, End};
use crate::engine::{Engine, News};
use crate::page::{self, Running, Said};
use crate::settings::{self, Theme};
use crate::{links, words};

type Error = Box<dyn std::error::Error>;

/// How long the page may take to say it is there, before a closing question that says "may".
const PAGE_ANSWERS: Duration = Duration::from_millis(500);
/// How long the engine may take to save its chats once the window is gone.
const ENGINE_ENDS: Duration = Duration::from_secs(10);
/// `--sunk` of `ui/src/theme.css`: what is seen before the page paints.
const DARK: (u8, u8, u8, u8) = (0x11, 0x11, 0x10, 0xff);
const LIGHT: (u8, u8, u8, u8) = (0xf2, 0xf2, 0xef, 0xff);

const TEXT: &str = "text/plain; charset=utf-8";

/// What stops the engine's work, after a question when something runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Close,
    Reload,
}

enum Event {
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
    PageDied,
    Answer(u64, Answer),
    News(u64, News),
    Menu(MenuEvent),
    Licenses,
    /// The page answered (true) or did not in time, for the question of this number.
    Page(u64, bool),
    Decided(Act, bool),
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

    fn start(&mut self, program: &Path, folder: &Path, proxy: &EventLoopProxy<Event>) {
        let Some(input) = self.from_page.take() else {
            return;
        };
        let (number, proxy) = (self.number, proxy.clone());
        let news = move |news| drop(proxy.send_event(Event::News(number, news)));
        match Engine::start(program, folder, input, self.channel.clone(), news) {
            Ok(engine) => self.engine = Some(engine),
            Err(e) => {
                self.ended = true;
                self.channel.end(End::Stopped {
                    detail: format!("no channel for the engine: {e}"),
                });
            }
        }
    }
}

struct App {
    program: PathBuf,
    folder: PathBuf,
    state: Option<PathBuf>,
    proxy: EventLoopProxy<Event>,
    window: Window,
    webview: WebView,
    licenses: Option<(Window, WebView)>,
    link: Link,
    /// The engine of the page before, saving its chats: the next starts when it is gone.
    leaving: Option<(u64, Engine)>,
    asks: Option<Responder>,
    /// The project's name, as shown.
    project: String,
    theme: Theme,
    running: Option<Running>,
    zoom: f64,
    /// When the page's process last died.
    died: Option<Instant>,
    /// The question that is open, and its number.
    asking: Option<Act>,
    question: u64,
}

/// Opens the window on `folder`; returns only when it cannot. The process ends with the window.
pub fn run(program: PathBuf, folder: PathBuf) -> Result<Infallible, Error> {
    // For the measurements and the tests, on a person's machine: the window takes no focus and has
    // no Dock icon, and the times of the start go to stderr. It gives nobody any power.
    let measured = std::env::var_os("HAE_APP_MEASURE").is_some();
    let mut events = EventLoopBuilder::<Event>::with_user_event().build();
    if measured {
        events.set_activation_policy(ActivationPolicy::Accessory);
        events.set_activate_ignoring_other_apps(false);
    }
    let proxy = events.create_proxy();
    // The engine first: it and the webview take their time at once.
    let mut link = Link::new(0, &proxy);
    link.start(&program, &folder, &proxy);

    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        drop(menu_proxy.send_event(Event::Menu(event)));
    })));
    let menu = menu()?;
    menu.init_for_nsapp();

    let state = hae_config::state_dir();
    let theme = state.as_deref().map(settings::theme).unwrap_or_default();
    let project = words::name(&folder.file_name().unwrap_or_default().to_string_lossy());
    let mut window = window(&project, theme).with_inner_size(LogicalSize::new(1100.0, 760.0));
    if measured {
        // Covered, it would not paint; the pointer passing over it is not rest.
        window = window.with_focused(false).with_always_on_top(true);
    }
    let window = window.build(&events)?;
    if measured {
        window.set_ignore_cursor_events(true)?;
    }
    let webview = webview(&window, theme, &proxy, measured)?;

    let mut app = App {
        program,
        folder,
        state,
        proxy,
        window,
        webview,
        licenses: None,
        link,
        leaving: None,
        asks: None,
        project,
        theme,
        running: None,
        zoom: 1.0,
        died: None,
        asking: None,
        question: 0,
    };
    events.run(move |event, target, flow| {
        // The menu lives as long as the window.
        let _ = &menu;
        *flow = ControlFlow::Wait;
        match event {
            LoopEvent::UserEvent(event) => {
                if app.on(event, target) {
                    *flow = ControlFlow::Exit;
                }
            }
            LoopEvent::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == app.window.id() {
                    if app.ask_first(Act::Close) {
                        *flow = ControlFlow::Exit;
                    }
                } else {
                    app.licenses = None;
                }
            }
            // Also when the system ends the app (the Dock's Quit, a log out).
            LoopEvent::LoopDestroyed => app.end(),
            _ => {}
        }
    })
}

impl App {
    /// True: the app ends.
    fn on(&mut self, event: Event, target: &Target<Event>) -> bool {
        match event {
            Event::Said(message) => match Said::read(&message) {
                Some(Said::Line(line)) => {
                    self.link.used = true;
                    let _ = self.link.to_engine.send(line);
                }
                Some(Said::Running(now)) => self.runs(now),
                Some(Said::Theme(theme)) => self.keep(theme),
                None => {}
            },
            Event::Asks(responder) => {
                self.link.used = true;
                self.asks = Some(responder);
                self.link.channel.ask();
            }
            Event::Answer(number, answer) => {
                if number == self.link.number
                    && let Some(responder) = self.asks.take()
                {
                    let (status, body) = match answer {
                        Answer::Lines(lines) => (200, lines),
                        Answer::End(end) => (410, end.json()),
                    };
                    respond(responder, status, TEXT, body.into_bytes().into());
                }
            }
            // By the person's click only; a running engine is not started again.
            Event::Start(responder) => {
                let ended = self.link.ended;
                if ended {
                    self.renew();
                }
                let status = if ended { 204 } else { 409 };
                respond(responder, status, TEXT, vec![].into());
            }
            Event::Loads => {
                self.running = None;
                if self.link.used {
                    self.renew();
                }
            }
            // shortcut: what ran stops with the page; keep it when the engine takes a second page.
            Event::Loaded => {
                // Debug builds only: the window's test drives the page (its links need a click, and
                // a script from here counts as one).
                #[cfg(debug_assertions)]
                if let Ok(script) = std::env::var("HAE_TEST_PAGE_SCRIPT") {
                    let _ = self.webview.evaluate_script(&script);
                }
            }
            Event::PageDied => {
                // Once, not in a loop when it dies at its start.
                let again = self.died.replace(Instant::now());
                if again.is_none_or(|at| at.elapsed() > Duration::from_secs(30)) {
                    let _ = self.webview.reload();
                }
            }
            Event::News(number, News::Ready(project)) => {
                if number == self.link.number {
                    self.project = words::name(&project);
                    self.window.set_title(&self.project);
                }
            }
            Event::News(number, News::Gone) => {
                if number == self.link.number {
                    self.link.ended = true;
                } else if self.leaving.as_ref().is_some_and(|(n, _)| *n == number) {
                    self.leaving = None;
                    self.link.start(&self.program, &self.folder, &self.proxy);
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
            Event::Menu(event) => return self.menu(event.id.as_ref()),
            Event::Page(number, answered) => {
                if let Some(act) = self.asking
                    && number == self.question
                {
                    // The later of the two answers is for nobody.
                    self.question += 1;
                    return self.ask(act, if answered { self.running } else { None });
                }
            }
            Event::Decided(act, yes) => {
                self.asking = None;
                return yes && self.perform(act);
            }
        }
        false
    }

    /// A new connection for the page, its engine started once the one before is gone.
    fn renew(&mut self) {
        let next = Link::new(self.link.number + 1, &self.proxy);
        let mut old = std::mem::replace(&mut self.link, next);
        old.channel.close();
        self.asks = None;
        if let Some(engine) = old.engine.take().filter(|_| !old.ended) {
            engine.close();
            self.leaving = Some((old.number, engine));
        }
        if self.leaving.is_none() {
            self.link.start(&self.program, &self.folder, &self.proxy);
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

    fn keep(&mut self, theme: Theme) {
        self.theme = theme;
        self.window.set_theme(look(theme));
        if let Some(state) = &self.state {
            // Not kept, it still holds for this window.
            let _ = settings::keep_theme(state, theme);
        }
    }

    fn menu(&mut self, id: &str) -> bool {
        match id {
            "quit" => return self.ask_first(Act::Close),
            "reload" => return self.ask_first(Act::Reload),
            "zoom-in" => self.zoom = (self.zoom + 0.1).min(3.0),
            "zoom-out" => self.zoom = (self.zoom - 0.1).max(0.5),
            "actual-size" => self.zoom = 1.0,
            _ => return false,
        }
        let _ = self.webview.zoom(self.zoom);
        false
    }

    /// Does `act`, after the question when something runs; true: the app ends now.
    fn ask_first(&mut self, act: Act) -> bool {
        if self.asking.is_some() {
            return false;
        }
        if self.link.ended || !self.link.used {
            return self.perform(act);
        }
        self.asking = Some(act);
        let number = self.question;
        // What the page said last is true only while the page is alive.
        let proxy = self.proxy.clone();
        let _ = self.webview.evaluate_script_with_callback("1", move |_| {
            drop(proxy.send_event(Event::Page(number, true)));
        });
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(PAGE_ANSWERS);
            drop(proxy.send_event(Event::Page(number, false)));
        });
        false
    }

    fn ask(&mut self, act: Act, running: Option<Running>) -> bool {
        let (doing, stop) = match act {
            Act::Close => ("Closing", words::STOP),
            Act::Reload => ("Reloading", words::STOP_RELOAD),
        };
        let Some((head, line)) = words::question(&self.project, doing, running) else {
            self.asking = None;
            return self.perform(act);
        };
        // The first button is the one Enter presses: it keeps the window. Not the blocking dialog: a
        // click on the Dock icon meanwhile would enter the event loop a second time.
        let answer = rfd::AsyncMessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title(head)
            .set_description(line)
            .set_buttons(rfd::MessageButtons::OkCancelCustom(
                words::KEEP.into(),
                stop.into(),
            ))
            .set_parent(&self.window)
            .show();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let answer = pollster::block_on(answer);
            let yes = matches!(answer, rfd::MessageDialogResult::Custom(b) if b == stop);
            drop(proxy.send_event(Event::Decided(act, yes)));
        });
        false
    }

    fn perform(&mut self, act: Act) -> bool {
        match act {
            Act::Close => true,
            Act::Reload => {
                // The page that starts gets its own engine ([`Event::Loads`]).
                let _ = self.webview.reload();
                false
            }
        }
    }

    /// Nothing is left running: the engine saves its chats and ends before the app does.
    fn end(&mut self) {
        self.window.set_visible(false);
        self.licenses = None;
        self.link.channel.close();
        if let Some(engine) = &self.link.engine {
            engine.close();
            engine.wait(ENGINE_ENDS);
        }
        if let Some((_, engine)) = &self.leaving {
            engine.wait(ENGINE_ENDS);
        }
    }
}

fn look(theme: Theme) -> Option<tao::window::Theme> {
    match theme {
        Theme::System => None,
        Theme::Dark => Some(tao::window::Theme::Dark),
        Theme::Light => Some(tao::window::Theme::Light),
    }
}

fn window(project: &str, theme: Theme) -> WindowBuilder {
    WindowBuilder::new()
        .with_title(project)
        .with_theme(look(theme))
        .with_min_inner_size(LogicalSize::new(390.0, 320.0))
        .with_automatic_window_tabbing(false)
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

fn webview(
    window: &Window,
    theme: Theme,
    proxy: &EventLoopProxy<Event>,
    measured: bool,
) -> wry::Result<WebView> {
    let (files, said, loads, died, opens) = (
        proxy.clone(),
        proxy.clone(),
        proxy.clone(),
        proxy.clone(),
        proxy.clone(),
    );
    let mut builder = locked(window)
        .with_asynchronous_custom_protocol(
            page::SCHEME.into(),
            move |_, request, responder| match (request.method().as_str(), request.uri().path()) {
                ("GET", "/rx") => drop(files.send_event(Event::Asks(responder))),
                ("POST", "/start") => drop(files.send_event(Event::Start(responder))),
                (_, path) => file(responder, path),
            },
        )
        .with_ipc_handler(move |request| {
            // On macOS the address is that of the frame that speaks.
            if page::is_page(&request.uri().to_string()) {
                drop(said.send_event(Event::Said(request.into_body())));
            }
        })
        .with_navigation_handler(|to| page::is_page(&to))
        .with_new_window_req_handler(move |to, _| {
            if to == page::LICENSES {
                drop(opens.send_event(Event::Licenses));
            } else {
                links::open(&to);
            }
            NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |event, _| {
            drop(loads.send_event(match event {
                PageLoadEvent::Started => Event::Loads,
                PageLoadEvent::Finished => Event::Loaded,
            }));
        })
        .with_on_web_content_process_terminate_handler(move || {
            drop(died.send_event(Event::PageDied));
        })
        .with_url(page::ADDRESS);
    if theme != Theme::System {
        // Where the page looks for it (`ui/src/theme.ts`); this store ends with the window.
        builder = builder.with_initialization_script_for_main_only(
            format!("localStorage.setItem('hae.theme', '{}');", theme.name()),
            true,
        );
    }
    if measured {
        eprintln!("hae-app: window {}", now());
        builder = builder.with_document_title_changed_handler(|title| {
            if let Some(ms) = title.strip_prefix("painted ") {
                eprintln!("hae-app: painted {ms}");
            }
        });
        builder = builder.with_initialization_script_for_main_only(PAINTED, true);
    }
    builder.build(window)
}

/// Says the time of the first paint with something in it, in the title, which only we read.
const PAINTED: &str = "new PerformanceObserver((list) => {
  for (const e of list.getEntriesByName('first-contentful-paint'))
    document.title = 'painted ' + Math.round(performance.timeOrigin + e.startTime);
}).observe({ type: 'paint', buffered: true });";

fn now() -> u128 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis()
}

/// The licences page in a small window of its own: a file, no channel.
fn licenses(target: &Target<Event>, theme: Theme) -> Result<(Window, WebView), Error> {
    let window = window("Licences", theme)
        .with_inner_size(LogicalSize::new(720.0, 640.0))
        .build(target)?;
    let webview = locked(&window)
        .with_asynchronous_custom_protocol(page::SCHEME.into(), |_, request, responder| {
            file(responder, request.uri().path());
        })
        .with_navigation_handler(|to| to == page::LICENSES)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_url(page::LICENSES)
        .build(&window)?;
    Ok((window, webview))
}

fn file(responder: Responder, path: &str) {
    match page::file(path) {
        Some((kind, bytes)) => respond(responder, 200, kind, bytes.into()),
        None => respond(responder, 404, TEXT, vec![].into()),
    }
}

fn respond(responder: Responder, status: u16, kind: &str, body: Cow<'static, [u8]>) {
    let mut answer = Response::builder()
        .status(status)
        .header("content-type", kind);
    for (name, value) in page::headers() {
        answer = answer.header(name, value);
    }
    // Every part is ours and well formed.
    if let Ok(answer) = answer.body(body) {
        responder.respond(answer);
    }
}

/// The system's menu (§3.3). On macOS the Edit items are what brings ⌘C, ⌘V and ⌘A to the page.
fn menu() -> muda::Result<Menu> {
    let item = |id: &str, text: &str, key: Option<&str>| -> muda::Result<MenuItem> {
        let item = MenuItem::with_id(id, text, true, None);
        // The character, not its place on a US keyboard.
        item.set_key_accelerator(
            key.map(|key| KeyAccelerator::new(CMD_OR_CTRL, Key::Character(key.to_owned()))),
        )?;
        Ok(item)
    };
    let line = PredefinedMenuItem::separator;
    let about = AboutMetadata {
        name: Some("Haecceity".into()),
        version: Some(crate::VERSION.into()),
        ..Default::default()
    };
    let app = Submenu::with_items(
        "Haecceity",
        true,
        &[
            &PredefinedMenuItem::about(Some("About Haecceity"), Some(about)),
            &line(),
            &PredefinedMenuItem::hide(Some("Hide Haecceity")),
            &PredefinedMenuItem::hide_others(Some("Hide Others")),
            &PredefinedMenuItem::show_all(Some("Show All")),
            &line(),
            // Not the system's own item, which ends the app without the question.
            &item("quit", "Quit Haecceity", Some("q"))?,
        ],
    )?;
    let file = Submenu::with_items(
        "File",
        true,
        &[&PredefinedMenuItem::close_window(Some("Close Window"))],
    )?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(Some("Undo")),
            &PredefinedMenuItem::redo(Some("Redo")),
            &line(),
            &PredefinedMenuItem::cut(Some("Cut")),
            &PredefinedMenuItem::copy(Some("Copy")),
            &PredefinedMenuItem::paste(Some("Paste")),
            &PredefinedMenuItem::select_all(Some("Select All")),
        ],
    )?;
    let view = Submenu::with_items(
        "View",
        true,
        &[
            &item("zoom-in", "Zoom In", Some("+"))?,
            &item("zoom-out", "Zoom Out", Some("-"))?,
            &item("actual-size", "Actual Size", Some("0"))?,
            &line(),
            &item("reload", "Reload", None)?,
        ],
    )?;
    let window = Submenu::with_items(
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(Some("Minimize")),
            &PredefinedMenuItem::maximize(Some("Zoom")),
            &line(),
            &PredefinedMenuItem::bring_all_to_front(Some("Bring All to Front")),
        ],
    )?;
    Menu::with_items(&[&app, &file, &edit, &view, &window])
}
