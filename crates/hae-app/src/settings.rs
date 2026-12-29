//! The app's own file, `app.json` in the state folder (S9): the theme today; DA2b adds the folders
//! and the window's size. Fields it does not know are kept.

use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

impl Theme {
    pub fn read(name: &str) -> Option<Self> {
        match name {
            "system" => Some(Self::System),
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

fn load(state: &Path) -> Value {
    hae_config::opened::read_no_link(&state.join("app.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

pub fn theme(state: &Path) -> Theme {
    let kept = load(state);
    kept["theme"]
        .as_str()
        .and_then(Theme::read)
        .unwrap_or_default()
}

pub fn keep_theme(state: &Path, theme: Theme) -> std::io::Result<()> {
    let mut kept = load(state);
    kept["theme"] = theme.name().into();
    std::fs::create_dir_all(state)?;
    // Written beside it (0600) and renamed: never half a file, never through a link.
    let mut file = tempfile::NamedTempFile::new_in(state)?;
    file.write_all(kept.to_string().as_bytes())?;
    file.persist(state.join("app.json"))?;
    Ok(())
}
