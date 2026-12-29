//! The page at `hae://app/`: its files, its headers, its address and what it may say to the window
//! (S4 to S6).

use hae_protocol::page::{HEADERS, policy};
use serde_json::Value;

use crate::settings::Theme;

mod web {
    include!(concat!(env!("OUT_DIR"), "/web_files.rs"));
}

pub const SCHEME: &str = "hae";
pub const ADDRESS: &str = "hae://app/";
/// The licences page, which opens in a small window of its own.
pub const LICENSES: &str = "hae://app/licenses.txt";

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
        "/licenses.txt" => "THIRD-PARTY-NOTICES.txt",
        _ => path
            .strip_prefix('/')
            .filter(|p| p.starts_with("assets/"))?,
    };
    let (_, kind, bytes) = web::FILES.iter().find(|(p, _, _)| *p == name)?;
    Some((kind, bytes))
}

/// The security headers of every answer, the same as `hae serve`'s but for the WebSocket.
pub fn headers() -> impl Iterator<Item = (&'static str, String)> {
    let rest = HEADERS.map(|(name, value)| (name, value.to_owned()));
    std::iter::once(("content-security-policy", policy(None))).chain(rest)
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
            "t" => Theme::read(rest).map(Self::Theme),
            _ => None,
        }
    }
}
