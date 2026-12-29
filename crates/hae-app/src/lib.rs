//! The desktop app's window program (DESKTOP-APP.md, DA2a): one window with the system's webview, the
//! page's files inside, and the engine (`hae serve --app`) as a child on a socket pair. No port, no
//! token, no key, no chat: the page's lines go to the engine and the engine's to the page.

pub mod channel;
pub mod engine;
pub mod links;
pub mod page;
pub mod settings;
#[cfg(target_os = "macos")]
pub mod window;
pub mod words;

/// The version the engine must have, exactly (DESKTOP-APP.md §3.1).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
