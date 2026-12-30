//! The page at `hae://app/`: its files, its headers, its address and what it may say to the window
//! (S4 to S6).

use hae_protocol::page::{FRAME_OPTIONS, FRAME_POLICY, HEADERS, policy};
use serde_json::Value;

use crate::settings::Theme;

mod web {
    include!(concat!(env!("OUT_DIR"), "/web_files.rs"));
}

pub const SCHEME: &str = "hae";
pub const ADDRESS: &str = "hae://app/";
/// On the answers of `/rx`, with the value `unread`: the login shell was asked for its environment and
/// did not say (DA2b).
pub const SHELL: &str = "x-hae-shell";
/// The licences page, which opens in a small window of its own.
pub const LICENSES: &str = "hae://app/licenses.txt";

/// The document of a terminal, the one thing the page frames (TERMINAL-PANE.md D10).
const FRAME: &str = "/terminal-frame";

/// Where the webview may go: the page, and the terminal's document in its frame. `wry` does not say
/// which frame goes there; its own policy lets only the page frame it, and it cannot speak to the
/// window ([`is_page`]).
pub fn may_open(address: &str) -> bool {
    is_page(address) || address == "hae://app/terminal-frame"
}

/// Whether `address` is the page itself, the one place the window may be: `hae://app/` with any
/// query or fragment.
pub fn is_page(address: &str) -> bool {
    address
        .strip_prefix(ADDRESS)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#']))
}

/// The embedded file at `path`, with its content type.
pub fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    let name = match path {
        "/" => "index.html",
        FRAME => "terminal.html",
        "/licenses.txt" => "THIRD-PARTY-NOTICES.txt",
        _ => path
            .strip_prefix('/')
            .filter(|p| p.starts_with("assets/"))?,
    };
    let (_, kind, bytes) = web::FILES.iter().find(|(p, _, _)| *p == name)?;
    Some((kind, bytes))
}

/// The security headers of the answer for `path`, the same as `hae serve`'s but for the WebSocket.
pub fn headers(path: &str) -> impl Iterator<Item = (&'static str, String)> {
    let framed = path == FRAME;
    let rest = HEADERS.map(|(name, value)| match name {
        "x-frame-options" if framed => (name, FRAME_OPTIONS.to_owned()),
        _ => (name, value.to_owned()),
    });
    let policy = if framed {
        FRAME_POLICY.to_owned()
    } else {
        policy(None)
    };
    std::iter::once(("content-security-policy", policy)).chain(rest)
}

/// What runs in the engine, as the page last said it `[D19]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Running {
    pub turns: u64,
    pub terminals: u64,
    /// An ask waits for the person.
    pub waiting: bool,
}

/// What the page says to the window (`window.ipc.postMessage`). It has two more verbs, both
/// requests: `/rx` asks for lines and `/start` starts a stopped engine again.
#[derive(Debug, PartialEq, Eq)]
pub enum Said {
    /// `w<line>`: one wire message.
    Line(String),
    /// `s{"turns":1,"terminals":0,"waiting":false}`: what runs now.
    Running(Running),
    /// `tdark`, `tlight`, `tsystem`: keep the theme.
    Theme(Theme),
    /// `u`, `utold`: a new version is installed. The window looks for itself (`again.rs`). `told`: the
    /// person just said yes to a question that names the turns running in this window.
    Installed { told: bool },
}

impl Said {
    /// `None`: nothing the page may say.
    pub fn read(message: &str) -> Option<Self> {
        let (verb, rest) = message.split_at_checked(1)?;
        match verb {
            // One message is one line; JSON has no raw line break.
            "w" => (!rest.contains('\n')).then(|| Self::Line(rest.to_owned())),
            "s" => {
                let v: Value = serde_json::from_str(rest).ok()?;
                Some(Self::Running(Running {
                    turns: v["turns"].as_u64()?,
                    terminals: v["terminals"].as_u64()?,
                    waiting: v["waiting"].as_bool()?,
                }))
            }
            "u" => match rest {
                "" => Some(Self::Installed { told: false }),
                "told" => Some(Self::Installed { told: true }),
                _ => None,
            },
            "t" => Theme::read(rest).map(Self::Theme),
            _ => None,
        }
    }
}
