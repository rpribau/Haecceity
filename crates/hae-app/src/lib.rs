//! The desktop app's window program (DESKTOP-APP.md, DA2a, DA2b; SIDEBAR.md, SB4): windows with the system's
//! webview, the page's files inside, and an engine a place (`hae serve --app`), shared by the windows, as
//! children on socket pairs. No port, no
//! token, no key, no chat: the page's lines go to the engines and the engines' to the page.

pub mod again;
pub mod channel;
pub mod engine;
pub mod links;
pub mod one;
pub mod page;
pub mod places;
pub mod settings;
pub mod shell;
#[cfg(any(target_os = "macos", all(target_os = "linux", feature = "window")))]
pub mod window;
pub mod words;

/// The version the engine must have, exactly (DESKTOP-APP.md §3.1).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
