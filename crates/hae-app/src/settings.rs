//! The app's own file, `app.json` in the state folder (S9): the theme, the last folders and the
//! window's size. Fields it does not know are kept.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// How many folders "Open Recent" remembers.
const FOLDERS: usize = 10;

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
    keep(state, "theme", theme.name().into())
}

/// The folders opened last, the newest first.
pub fn folders(state: &Path) -> Vec<PathBuf> {
    entries(&load(state)).iter().filter_map(folder).collect()
}

/// `path` is the newest folder now; the oldest above [`FOLDERS`] are forgotten.
pub fn keep_folder(state: &Path, path: &Path) -> std::io::Result<()> {
    // A path that is no text has no place in the file: it is opened, and not remembered.
    let Some(text) = path.to_str() else {
        return Ok(());
    };
    let mut places = entries(&load(state));
    places.retain(|place| folder(place).as_deref() != Some(path));
    places.insert(0, json!({"kind": "folder", "path": text}));
    let mut count = 0;
    places.retain(|place| {
        count += usize::from(folder(place).is_some());
        folder(place).is_none() || count <= FOLDERS
    });
    keep(state, "places", places.into())
}

/// The size of the window closed last, in logical pixels.
pub fn size(state: &Path) -> Option<(f64, f64)> {
    let kept = load(state);
    let side = |i: usize| {
        kept["size"][i]
            .as_f64()
            .filter(|n| (1.0..=20_000.0).contains(n))
    };
    Some((side(0)?, side(1)?))
}

pub fn keep_size(state: &Path, (width, height): (f64, f64)) -> std::io::Result<()> {
    keep(state, "size", json!([width.round(), height.round()]))
}

/// Each entry has a kind `[D19]`: `folder` today; one of another kind is kept as it is.
fn entries(kept: &Value) -> Vec<Value> {
    kept["places"].as_array().cloned().unwrap_or_default()
}

fn folder(place: &Value) -> Option<PathBuf> {
    let path = PathBuf::from(place["path"].as_str()?);
    (place["kind"] == "folder" && path.is_absolute()).then_some(path)
}

fn keep(state: &Path, name: &str, value: Value) -> std::io::Result<()> {
    let mut kept = load(state);
    kept[name] = value;
    std::fs::create_dir_all(state)?;
    // Written beside it (0600) and renamed: never half a file, never through a link.
    let mut file = tempfile::NamedTempFile::new_in(state)?;
    file.write_all(kept.to_string().as_bytes())?;
    file.persist(state.join("app.json"))?;
    Ok(())
}
