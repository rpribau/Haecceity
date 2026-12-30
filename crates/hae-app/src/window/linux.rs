//! What only Linux does, with GTK 3 and WebKitGTK: a menu bar in each window and the dialogs. GTK's own
//! dialogs and not `rfd`: that one starts a second thread which runs the same GTK loop as `tao`.
//! None of them blocks, so the engines are served while one is open.

use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{ResponseType, gdk, glib};
use muda::{Menu, PredefinedMenuItem, Submenu};
use tao::event_loop::{EventLoop, EventLoopBuilder};
use tao::platform::unix::WindowExtUnix;
use tao::window::{Window, WindowBuilder};
use webkit2gtk::{SettingsExt, WebViewExt};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

use super::{Error, Event, item};

/// The name of the menu entry and its icon (`packaging/linux/`).
const NAME: &str = "haecceity";

pub fn events(_measured: bool) -> Result<EventLoop<Event>, Error> {
    // Before GTK starts: the desktop finds the window's entry, and so its icon, by this name.
    glib::set_prgname(Some(NAME));
    glib::set_application_name("Haecceity");
    // `tao` starts GTK too, and panics when there is no screen.
    gtk::init()?;
    gtk::Window::set_default_icon_name(NAME);
    Ok(EventLoopBuilder::<Event>::with_user_event().build())
}

/// The title stays in the bar, as the desktop draws it.
pub fn builder() -> WindowBuilder {
    WindowBuilder::new()
}

/// Builds the webview in `window`; `died`: the page's process ended.
pub fn webview(
    builder: WebViewBuilder,
    window: &Window,
    died: impl Fn() + 'static,
) -> Result<WebView, Error> {
    // Not `build`, which works on X11 only.
    let webview = builder.build_gtk(window.default_vbox().ok_or("the window is empty")?)?;
    let view = webview.webview();
    view.connect_web_process_terminated(move |_, _| died());
    // T131-003: off by default in WebKitGTK; said, so that no default changes it.
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_javascript_can_open_windows_automatically(false);
    }
    Ok(webview)
}

/// Puts the menu bar at the top of a new window.
pub fn opened(menu: &Menu, window: &Window) -> Result<(), Error> {
    Ok(menu.init_for_gtk_window(window.gtk_window(), window.default_vbox())?)
}

/// `muda` keeps each window by its address, which the next one may get.
pub fn closes(menu: &Menu, window: &Window) {
    let _ = menu.remove_for_gtk_window(window.gtk_window());
}

/// Brings the window to the front.
pub fn show(window: &Window) {
    window.gtk_window().present();
}

/// At once: `tao` would do it in its loop, which stands still while the engines end.
pub fn hide(window: &Window) {
    window.gtk_window().hide();
    window.gtk_window().display().flush();
}

/// The size the next window gets, in logical pixels; `None`: this one fills the screen. GTK's own,
/// because on Wayland `tao`'s has the shadow in it and every window would be larger than the last.
pub fn size(window: &Window) -> Option<(f64, f64)> {
    let window = window.gtk_window();
    let full = gdk::WindowState::MAXIMIZED | gdk::WindowState::FULLSCREEN;
    let fills = window
        .window()
        .is_some_and(|shown| shown.state().intersects(full));
    let (width, height) = window.size();
    (!fills).then_some((width.into(), height.into()))
}

/// The items of the menu that the app does not do itself.
pub fn act(id: &str, window: &Window, webview: &WebView) {
    let command = match id {
        "about" => return about(window),
        "minimize" => return window.set_minimized(true),
        "undo" => "Undo",
        "redo" => "Redo",
        "cut" => "Cut",
        "copy" => "Copy",
        "paste" => "Paste",
        "select-all" => "SelectAll",
        _ => return,
    };
    webview.webview().execute_editing_command(command);
}

/// Shows `dialog` without a loop of its own; `done` gets the answer, then it closes.
fn open(dialog: impl IsA<gtk::Dialog>, done: impl FnOnce(ResponseType) + 'static) {
    let dialog: gtk::Dialog = dialog.upcast();
    glib::MainContext::default().spawn_local(async move {
        done(dialog.run_future().await);
        dialog.close();
    });
}

fn about(window: &Window) {
    let about = gtk::AboutDialog::builder()
        .transient_for(window.gtk_window())
        .modal(true)
        .program_name("Haecceity")
        .logo_icon_name(NAME)
        .version(crate::VERSION)
        // The owner's condition for Linux (DESKTOP-APP.md, "Owner decisions").
        .comments("A preview on Linux, not tried by a person.")
        .build();
    open(about, |_| {});
}

/// The folder picker on `on`.
pub fn pick(on: &Window, title: Option<&str>, done: impl FnOnce(Option<PathBuf>) + 'static) {
    let picker = gtk::FileChooserDialog::with_buttons(
        title.or(Some("Open Folder")),
        Some(on.gtk_window()),
        gtk::FileChooserAction::SelectFolder,
        &[
            ("Cancel", ResponseType::Cancel),
            ("Open", ResponseType::Accept),
        ],
    );
    picker.set_modal(true);
    picker.set_default_response(ResponseType::Accept);
    let chosen = picker.clone();
    open(picker, move |answer| {
        done(
            (answer == ResponseType::Accept)
                .then(|| chosen.filename())
                .flatten(),
        );
    });
}

/// The question on `on`, with the button that keeps and the one that stops; `done` gets true for the
/// second only: Enter presses the first, and Esc or closing the question is no answer.
pub fn ask(
    on: &Window,
    head: &str,
    line: &str,
    [keep, stop]: [&'static str; 2],
    done: impl FnOnce(bool) + 'static,
) {
    let question = gtk::MessageDialog::builder()
        .transient_for(on.gtk_window())
        .modal(true)
        .message_type(gtk::MessageType::Warning)
        .text(head)
        .secondary_text(line)
        .build();
    let keep = question.add_button(keep, ResponseType::Cancel);
    question.add_button(stop, ResponseType::Accept);
    question.set_default_response(ResponseType::Cancel);
    keep.grab_focus();
    open(question, move |answer| done(answer == ResponseType::Accept));
}

/// The menu of each window. No item takes a key that a terminal in the page needs `[D11]`, so New
/// Window, Close Window, Quit and the Edit items have none; the page has its own ⌃C, ⌃V and the rest.
/// For the same reason the Edit items are not `muda`'s own, which take Ctrl+Z.
pub fn menu(recent: &Submenu) -> muda::Result<Menu> {
    let line = PredefinedMenuItem::separator;
    let app = Submenu::with_items(
        "Haecceity",
        true,
        &[
            &item("about", "About Haecceity", None)?,
            &line(),
            &item("quit", "Quit Haecceity", None)?,
        ],
    )?;
    let file = Submenu::with_items(
        "File",
        true,
        &[
            &item("new", "New Window", None)?,
            &item("open", "Open Folder…", Some("o"))?,
            recent,
            &line(),
            &item("close", "Close Window", None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &item("undo", "Undo", None)?,
            &item("redo", "Redo", None)?,
            &line(),
            &item("cut", "Cut", None)?,
            &item("copy", "Copy", None)?,
            &item("paste", "Paste", None)?,
            &item("select-all", "Select All", None)?,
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
    let window = Submenu::with_items("Window", true, &[&item("minimize", "Minimize", None)?])?;
    Menu::with_items(&[&app, &file, &edit, &view, &window])
}

/// `esc` and `enter` do what those keys are bound to in a dialog; `stop` chooses the second button of
/// the question and cancels the picker.
#[cfg(debug_assertions)]
pub fn test_key(key: &str) {
    for window in gtk::Window::list_toplevels() {
        let Ok(dialog) = window.downcast::<gtk::Dialog>() else {
            continue;
        };
        match key {
            "esc" => dialog.emit_by_name::<()>("close", &[]),
            "enter" => drop(dialog.activate_default()),
            _ if dialog.is::<gtk::FileChooserDialog>() => dialog.response(ResponseType::Cancel),
            _ => dialog.response(ResponseType::Accept),
        }
    }
}
