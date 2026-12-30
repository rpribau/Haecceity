//! What only macOS does: the one menu bar, the dialogs with Esc, the Dock.

use std::path::PathBuf;

use muda::{AboutMetadata, Menu, PredefinedMenuItem, Submenu};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSButton, NSView, NSWindow};
use objc2_foundation::{NSCopying, NSString};
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoop, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS};
use tao::window::{Window, WindowBuilder};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtDarwin, WebViewExtMacOS};

use super::{Error, Event, item};

/// `measured`: no focus and no Dock icon.
pub fn events(measured: bool) -> Result<EventLoop<Event>, Error> {
    let mut events = EventLoopBuilder::<Event>::with_user_event().build();
    if measured {
        events.set_activation_policy(ActivationPolicy::Accessory);
        events.set_activate_ignoring_other_apps(false);
    }
    Ok(events)
}

/// The bar shows the three buttons and no text (UX1). The window keeps its title, which the Dock, Mission
/// Control and screen readers say.
pub fn builder() -> WindowBuilder {
    WindowBuilder::new()
        .with_automatic_window_tabbing(false)
        .with_title_hidden(true)
}

/// Builds the webview in `window`; `died`: the page's process ended.
pub fn webview(
    builder: WebViewBuilder,
    window: &Window,
    died: impl Fn() + 'static,
) -> Result<WebView, Error> {
    let builder = builder.with_on_web_content_process_terminate_handler(died);
    let webview = builder.build(window)?;
    no_windows_without_a_click(&webview);
    Ok(webview)
}

/// T131-003: WebKit on macOS lets a script open windows by itself, and each would reach the person's
/// browser. With this off only a click or a key of the person opens one.
#[allow(unsafe_code)]
fn no_windows_without_a_click(webview: &WebView) {
    let view = webview.webview();
    // SAFETY: the main thread, which built the webview; reads two properties of a live view and sets a flag.
    unsafe {
        view.configuration()
            .preferences()
            .setJavaScriptCanOpenWindowsAutomatically(false);
    }
}

/// The menu bar is the app's, not the window's.
pub fn opened(_: &Menu, _: &Window) -> Result<(), Error> {
    Ok(())
}

pub fn closes(_: &Menu, _: &Window) {}

/// Brings the window to the front.
pub fn show(window: &Window) {
    window.set_minimized(false);
    window.set_visible(true);
    window.set_focus();
}

pub fn hide(window: &Window) {
    window.set_visible(false);
}

/// The size the next window gets, in logical pixels; `None`: this one fills the screen.
pub fn size(window: &Window) -> Option<(f64, f64)> {
    let size: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
    window
        .fullscreen()
        .is_none()
        .then_some((size.width, size.height))
}

/// The items of the menu that the app does not do itself: here the system does them.
pub fn act(_: &str, _: &Window, _: &WebView) {}

/// The folder picker on `on`; `title` is the line at the top of the sheet.
pub fn pick(on: &Window, title: Option<&str>, done: impl FnOnce(Option<PathBuf>) + Send + 'static) {
    let mut picker = rfd::AsyncFileDialog::new().set_parent(on);
    if let Some(title) = title {
        picker = picker.set_title(title);
    }
    let answer = picker.pick_folder();
    std::thread::spawn(move || {
        done(pollster::block_on(answer).map(|folder| folder.path().to_owned()));
    });
}

/// The question on `on`, with the button that keeps and the one that stops; `done` gets true for the
/// second. The first button is the one Enter presses: it keeps the window. Not the blocking dialog: a
/// click on the Dock icon meanwhile would enter the event loop a second time.
pub fn ask(
    on: &Window,
    head: &str,
    line: &str,
    [keep, stop]: [&'static str; 2],
    done: impl FnOnce(bool) + Send + 'static,
) {
    let answer = rfd::AsyncMessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title(head)
        .set_description(line)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            keep.into(),
            stop.into(),
        ))
        .set_parent(on)
        .show();
    esc_presses(keep);
    std::thread::spawn(move || {
        let answer = pollster::block_on(answer);
        done(matches!(answer, rfd::MessageDialogResult::Custom(b) if b == stop));
    });
}

/// Lets Esc press the button `keep` of the question just opened, as Enter does: macOS gives Esc only to
/// a button called "Cancel", and a button has one key. So a second one, of no size, does the same.
fn esc_presses(keep: &str) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    for sheet in sheets() {
        let Some(view) = sheet.contentView() else {
            continue;
        };
        if let Some(keep) = button(&view, keep)
            && let Some(cell) = keep.cell()
        {
            let esc = NSButton::new(main);
            // The copy brings what the button does.
            esc.setCell(Some(&cell.copy()));
            esc.setTag(keep.tag());
            esc.setKeyEquivalent(&NSString::from_str("\u{1b}"));
            esc.setRefusesFirstResponder(true);
            view.addSubview(&esc);
            // The window took it away with the copy.
            keep.setKeyEquivalent(&NSString::from_str("\r"));
        }
    }
}

/// The dialogs open on the app's windows.
fn sheets() -> Vec<Retained<NSWindow>> {
    let Some(main) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let windows = NSApplication::sharedApplication(main).windows();
    windows.iter().filter_map(|w| w.attachedSheet()).collect()
}

fn button(view: &NSView, title: &str) -> Option<Retained<NSButton>> {
    view.subviews().iter().find_map(|view| {
        let found = button(&view, title);
        found.or_else(|| {
            let view = view.downcast::<NSButton>().ok()?;
            (view.title().to_string() == title).then_some(view)
        })
    })
}

/// The system's menu (§3.3). On macOS the Edit items are what brings ⌘C, ⌘V and ⌘A to the page.
pub fn menu(recent: &Submenu) -> muda::Result<Menu> {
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
        &[
            &item("new", "New Window", Some("n"))?,
            &item("open", "Open Folder…", Some("o"))?,
            recent,
            &line(),
            &PredefinedMenuItem::close_window(Some("Close Window")),
        ],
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
    let menu = Menu::with_items(&[&app, &file, &edit, &view, &window])?;
    menu.init_for_nsapp();
    Ok(menu)
}

#[cfg(debug_assertions)]
pub fn test_key(key: &str) {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
    // T131 (test-DA8): `press tab|enter|space`, a key as the system hands one to the webview.
    if let Some(key) = key.strip_prefix("press ") {
        return test_press(key);
    }
    // The folder picker: here a test only closes it.
    if key == "cancel" {
        for sheet in sheets() {
            if let Some(on) = sheet.sheetParent() {
                on.endSheet_returnCode(&sheet, objc2_app_kit::NSModalResponseCancel);
            }
        }
        return;
    }
    if key == "stop" {
        for sheet in sheets() {
            if let Some(on) = sheet.sheetParent() {
                on.endSheet_returnCode(&sheet, objc2_app_kit::NSAlertSecondButtonReturn);
            }
        }
        return;
    }
    let (text, code) = if key == "esc" {
        ("\u{1b}", 53)
    } else {
        ("\r", 36)
    };
    let text = NSString::from_str(text);
    for sheet in sheets() {
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            Default::default(),
            NSEventModifierFlags::empty(),
            0.0,
            sheet.windowNumber(),
            None,
            &text,
            &text,
            false,
            code,
        );
        if let Some(event) = event {
            sheet.sendEvent(&event);
        }
    }
}

/// T131 (test-DA8): a key down and up in the page of every window, as the system hands them to the webview, as
/// [`test_click`] does for the mouse.
#[cfg(debug_assertions)]
fn test_press(key: &str) {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let (text, code) = match key {
        "tab" => ("\t", 48),
        "space" => (" ", 49),
        _ => ("\r", 36),
    };
    let text = NSString::from_str(text);
    for window in NSApplication::sharedApplication(main).windows() {
        let Some(page) = window.contentView() else {
            continue;
        };
        let size = page.frame().size;
        let at = objc2_foundation::NSPoint::new(size.width / 2.0, size.height / 2.0);
        let Some(view) = page.hitTest(at) else {
            continue;
        };
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                Default::default(),
                NSEventModifierFlags::empty(),
                0.0,
                window.windowNumber(),
                None,
                &text,
                &text,
                false,
                code,
            );
            match event {
                Some(event) if kind == NSEventType::KeyDown => view.keyDown(&event),
                Some(event) => view.keyUp(&event),
                None => {}
            }
        }
    }
}

/// A click at `x`, `y` of the page, as the system hands one to the webview. Not through the window: in one
/// without the focus the first click only gives it.
#[cfg(debug_assertions)]
pub fn test_click(x: f64, y: f64) {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::NSPoint;
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    for window in NSApplication::sharedApplication(main).windows() {
        let Some(page) = window.contentView() else {
            continue;
        };
        let at = NSPoint::new(x, page.frame().size.height - y);
        let Some(view) = page.hitTest(at) else {
            continue;
        };
        for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                at,
                NSEventModifierFlags::empty(),
                0.0,
                window.windowNumber(),
                None,
                0,
                1,
                1.0,
            );
            match event {
                Some(event) if kind == NSEventType::LeftMouseDown => view.mouseDown(&event),
                Some(event) => view.mouseUp(&event),
                None => {}
            }
        }
    }
}

/// Says on stderr what the system has of every window on the screen: its title, whether the bar draws
/// it, the buttons in the bar and the bar's height.
#[cfg(debug_assertions)]
pub fn test_bar() {
    use objc2_app_kit::{NSWindowButton, NSWindowTitleVisibility};
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    for window in NSApplication::sharedApplication(main).windows() {
        let Some(page) = window.contentView().filter(|_| window.isVisible()) else {
            continue;
        };
        let buttons = [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ];
        let buttons = buttons
            .into_iter()
            .filter_map(|which| window.standardWindowButton(which))
            .filter(|button| !button.isHidden())
            .count();
        let bar = serde_json::json!({
            "k": "bar",
            "title": window.title().to_string(),
            "drawn": window.titleVisibility() == NSWindowTitleVisibility::Visible,
            "buttons": buttons,
            "height": window.frame().size.height - page.frame().size.height,
        });
        eprintln!("hae-app: bar {bar}");
    }
}
