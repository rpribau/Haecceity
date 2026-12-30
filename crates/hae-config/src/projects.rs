//! The list of projects, `<state>/projects.json`, and the one judge of a project folder
//! (SIDEBAR.md §5.1, R2). The window, `hae serve` and the home engine read and write the list here
//! and nowhere else. It is 0600, written whole beside itself and renamed, under the state folder's
//! lock, in a folder no command of the agent may write.

use std::path::{Path, PathBuf};

use hae_protocol::wire::{PlaceEdit, PlacesRefusal};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::places::{self, Guard, Once};

/// The list's file in the state folder.
pub const FILE: &str = "projects.json";
const VERSION: u64 = 1;
/// Entries at most; the oldest one taken off makes room.
const MAX: usize = 500;

/// Why the list was not changed, or not read.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    /// The person's answer to a folder or an id, for the page's sentence.
    #[error("refused: {0:?}")]
    Why(PlacesRefusal),
    /// The file itself: never written over when it cannot be read.
    #[error("the list of projects, {path}: {why}")]
    File { path: String, why: String },
}

impl From<PlacesRefusal> for Refused {
    fn from(why: PlacesRefusal) -> Self {
        Self::Why(why)
    }
}

/// One folder of the list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Eight lowercase hex digits, given once.
    pub id: String,
    kind: Folder,
    /// As the disk has it, links resolved.
    pub path: PathBuf,
    #[serde(default)]
    pub folded: bool,
    /// Taken off the list, or chosen for a chat that moves: not shown.
    #[serde(default)]
    pub off: bool,
    /// The folders it had before it was found again, until their chats have the new one (§5.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<PathBuf>,
    /// What a later version wrote.
    #[serde(flatten)]
    more: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Folder {
    Folder,
}

impl Project {
    /// The folder's own name.
    pub fn name(&self) -> String {
        match self.path.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => self.path.display().to_string(),
        }
    }

    /// Its folder is not there: its chats can be read, and none can be started.
    pub fn gone(&self) -> bool {
        !self.path.is_dir()
    }

    /// The folder, judged again (R2): what the list has may have been replaced since, by a link too.
    pub fn folder(&self) -> Result<PathBuf, PlacesRefusal> {
        match judge(&self.path)? {
            now if now == self.path => Ok(now),
            _ => Err(PlacesRefusal::Gone),
        }
    }
}

/// An entry of the file; one of another kind (a gateway of a later version) is kept as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Entry {
    Folder(Project),
    Other(Value),
}

impl Entry {
    fn folder(&self) -> Option<&Project> {
        match self {
            Self::Folder(p) if is_id(&p.id) && p.path.is_absolute() => Some(p),
            _ => None,
        }
    }

    fn folder_mut(&mut self) -> Option<&mut Project> {
        self.folder()?;
        match self {
            Self::Folder(p) => Some(p),
            Self::Other(_) => None,
        }
    }

    fn shown(&self) -> bool {
        self.folder().is_some_and(|p| !p.off)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Kept {
    version: u64,
    projects: Vec<Entry>,
    #[serde(flatten)]
    more: Map<String, Value>,
}

/// An id of the list, by its form (R1).
pub fn is_id(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// R2: the folder a project at `folder` would have, on its real path, or why it is none: the home or
/// above it, a key place or a folder in or around one, a place of Haecceity's own or a browser's.
/// Whole here, and asked of no engine ([S114]). A folder inside a git repository gives the
/// repository's, as the engine takes it for its project, and that one is judged too.
pub fn judge(folder: &Path) -> Result<PathBuf, PlacesRefusal> {
    Judge::here().ok_or(PlacesRefusal::Home)?.judge(folder)
}

/// [`judge`] for many folders.
pub struct Judge {
    keys: Guard,
    own: Guard,
}

impl Judge {
    /// This account's; `None` with no home, where nothing says what is private.
    pub fn here() -> Option<Self> {
        let home = std::env::home_dir()?;
        let mut own = places::own_places();
        own.extend(places::browsers_in(
            &home,
            crate::config_dir().as_deref(),
            cfg!(target_os = "macos"),
        ));
        Some(Self::of(&home, &places::key_places(&home), &own))
    }

    /// With the home `home`, its key places and the places of Haecceity's own and the browsers.
    pub fn of(home: &Path, keys: &[PathBuf], own: &[PathBuf]) -> Self {
        Self {
            keys: Guard::new(home, keys),
            own: Guard::new(home, own),
        }
    }

    pub fn judge(&self, folder: &Path) -> Result<PathBuf, PlacesRefusal> {
        // Relative, it is no place at all; not UTF-8, it has no place in the file.
        if !folder.is_absolute() || folder.to_str().is_none() {
            return Err(PlacesRefusal::Gone);
        }
        let real = self.may_be(folder)?;
        // Only now: a refused place answers the same, there or not ([S120]).
        if !real.is_dir() || real.to_str().is_none() {
            return Err(PlacesRefusal::Gone);
        }
        let root = places::disk_path(&crate::load::git_root(&real).unwrap_or(real));
        self.refused(&root)?;
        Ok(root)
    }

    /// The real place of `folder`, there or not, unless the judge refuses it for what it is.
    pub fn may_be(&self, folder: &Path) -> Result<PathBuf, PlacesRefusal> {
        let real = places::disk_path(folder);
        self.refused(&real).map(|()| real)
    }

    /// The real place of `folder`, there or not, unless it is a private place or inside one: what the
    /// chooser may show (SIDEBAR.md R15). A folder that only holds one may be gone through.
    pub fn may_show(&self, folder: &Path) -> Result<PathBuf, PlacesRefusal> {
        let real = places::disk_path(folder);
        for (guard, why) in [
            (&self.keys, PlacesRefusal::Keys),
            (&self.own, PlacesRefusal::Protected),
        ] {
            if guard.once(&real) == Some(Once::Keys) {
                return Err(why);
            }
        }
        Ok(real)
    }

    fn refused(&self, real: &Path) -> Result<(), PlacesRefusal> {
        if self.keys.above_home(real) {
            return Err(PlacesRefusal::Home);
        }
        let holds = |guard: &Guard| guard.once(real).is_some_and(Once::is_private);
        if holds(&self.keys) {
            return Err(PlacesRefusal::Keys);
        }
        if holds(&self.own) {
            return Err(PlacesRefusal::Protected);
        }
        Ok(())
    }
}

/// Every folder of the list in its order, those that are `off` too. The first read of a machine that
/// has no list makes it from the app's last folders (§11).
pub fn list(state: &Path) -> Result<Vec<Project>, Refused> {
    let kept = match read(state)? {
        Some(kept) => kept,
        None => return change(state, |entries| Ok(folders(entries))),
    };
    Ok(folders(&kept.projects))
}

/// The entry `id`, on the list or off it.
pub fn find(state: &Path, id: &str) -> Result<Option<Project>, Refused> {
    Ok(list(state)?.into_iter().find(|p| p.id == id))
}

/// R1: the folder to start the engine of place `id` in, and whether it is gone (`--gone`). Only for
/// an id that is on the list.
pub fn place(state: &Path, id: &str) -> Result<(PathBuf, bool), Refused> {
    let project = find(state, id)?.filter(|p| !p.off);
    let project = project.ok_or(PlacesRefusal::Gone)?;
    match project.folder() {
        Ok(folder) => Ok((folder, false)),
        Err(PlacesRefusal::Gone) => Ok((project.path, true)),
        Err(why) => Err(why.into()),
    }
}

/// `folder`, judged, is a project of the list, on top when it was not on it; `off`: kept off it, for a
/// chat that moves (`session/move` puts it on). The entry as it is now, and whether it was on the
/// list already.
pub fn add(state: &Path, folder: &Path, off: bool) -> Result<(Project, bool), Refused> {
    let path = judge(folder)?;
    change(state, |entries| {
        let at = position(entries, |p| is_folder(p, &path));
        if let Some(at) = at {
            let had = entries[at].shown();
            if !had && !off {
                let mut entry = entries.remove(at);
                if let Some(p) = entry.folder_mut() {
                    p.off = false;
                }
                entries.insert(0, entry);
            }
            let found =
                position(entries, |p| is_folder(p, &path)).and_then(|at| entries[at].folder());
            return Ok((found.cloned().ok_or(PlacesRefusal::Gone)?, had));
        }
        if entries.len() >= MAX {
            let oldest = (entries.iter()).rposition(|e| e.folder().is_some_and(|p| p.off));
            entries.remove(oldest.ok_or(PlacesRefusal::TooMany)?);
        }
        let project = new(entries, path, off);
        entries.insert(0, Entry::Folder(project.clone()));
        Ok((project, false))
    })
}

/// Order, folding, off the list and back (R11): it names no folder, and changes none.
pub fn edit(state: &Path, id: &str, op: PlaceEdit) -> Result<(), Refused> {
    change(state, |entries| {
        let at = position(entries, |p| p.id == id).ok_or(PlacesRefusal::Gone)?;
        let other = match op {
            PlaceEdit::Up => (0..at).rev().find(|&i| entries[i].shown()),
            PlaceEdit::Down => (at + 1..entries.len()).find(|&i| entries[i].shown()),
            _ => None,
        };
        if let Some(other) = other {
            entries.swap(at, other);
        }
        if let Some(p) = entries[at].folder_mut() {
            match op {
                PlaceEdit::Fold => p.folded = true,
                PlaceEdit::Unfold => p.folded = false,
                PlaceEdit::Off => p.off = true,
                PlaceEdit::Back => p.off = false,
                PlaceEdit::Up | PlaceEdit::Down => {}
            }
        }
        Ok(())
    })
}

/// §5.4: the folder of the gone project `id` is `folder` now. A folder that is a project of the list,
/// and a project whose folder is there, are refused: no other way moves chats between projects.
pub fn found(state: &Path, id: &str, folder: &Path) -> Result<Project, Refused> {
    let path = judge(folder)?;
    change(state, |entries| {
        let at = position(entries, |p| p.id == id).ok_or(PlacesRefusal::Gone)?;
        let taken = entries
            .iter()
            .any(|e| e.shown() && e.folder().is_some_and(|p| is_folder(p, &path)));
        if taken || entries[at].folder().is_some_and(|p| !p.gone()) {
            return Err(PlacesRefusal::Listed.into());
        }
        let project = entries[at].folder_mut().ok_or(PlacesRefusal::Gone)?;
        let was = std::mem::replace(&mut project.path, path.clone());
        project.was.push(was);
        let project = project.clone();
        // One entry a folder: one of it that was taken off is this project now.
        entries.retain(|e| {
            e.folder()
                .is_none_or(|p| p.id == id || !is_folder(p, &path))
        });
        Ok(project)
    })
}

/// The chats of the folders `was` have the project's folder now.
pub fn settled(state: &Path, id: &str, was: &[PathBuf]) -> Result<(), Refused> {
    change(state, |entries| {
        if let Some(at) = position(entries, |p| p.id == id)
            && let Some(p) = entries[at].folder_mut()
        {
            p.was.retain(|w| !was.contains(w));
        }
        Ok(())
    })
}

/// The entry `p` is `folder`, however either is spelled; a gone one is known by its name alone.
fn is_folder(p: &Project, folder: &Path) -> bool {
    p.path == folder || places::same_file(&p.path, folder)
}

fn folders(entries: &[Entry]) -> Vec<Project> {
    entries.iter().filter_map(Entry::folder).cloned().collect()
}

fn position(entries: &[Entry], is: impl Fn(&Project) -> bool) -> Option<usize> {
    entries.iter().position(|e| e.folder().is_some_and(&is))
}

fn new(entries: &[Entry], path: PathBuf, off: bool) -> Project {
    let id = loop {
        let id = format!("{:08x}", crate::keys::random() as u32);
        if position(entries, |p| p.id == id).is_none() {
            break id;
        }
    };
    Project {
        id,
        kind: Folder::Folder,
        path,
        folded: false,
        off,
        was: Vec::new(),
        more: Map::new(),
    }
}

/// §11: the folders the app opened last, the newest first, that are there and pass the judge.
fn of_the_app(state: &Path) -> Vec<Entry> {
    let kept: Value = (crate::opened::read_no_link(&state.join("app.json")).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut entries = Vec::new();
    let Some(judge) = Judge::here() else {
        return entries;
    };
    for place in kept["places"].as_array().into_iter().flatten() {
        if place["kind"] == "folder"
            && let Some(path) = place["path"].as_str()
            && let Ok(path) = judge.judge(Path::new(path))
            && position(&entries, |p| is_folder(p, &path)).is_none()
        {
            entries.push(Entry::Folder(new(&entries, path, false)));
        }
    }
    entries
}

fn failed(state: &Path, why: impl std::fmt::Display) -> Refused {
    Refused::File {
        path: hae_protocol::visible(&state.join(FILE).display().to_string()),
        why: why.to_string(),
    }
}

/// `None`: there is no list yet.
fn read(state: &Path) -> Result<Option<Kept>, Refused> {
    let bytes = match crate::opened::read_no_link(&state.join(FILE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(state, e)),
    };
    let kept: Kept = serde_json::from_slice(&bytes).map_err(|e| failed(state, e))?;
    if kept.version != VERSION {
        return Err(failed(state, "a newer Haecceity wrote it"));
    }
    Ok(Some(kept))
}

/// `f` on the entries as the file has them now, written when it changed them.
fn change<T>(
    state: &Path,
    f: impl FnOnce(&mut Vec<Entry>) -> Result<T, Refused>,
) -> Result<T, Refused> {
    let _lock = crate::write::locked(state).map_err(|e| failed(state, e))?;
    let before = read(state)?;
    let mut kept = before.clone().unwrap_or_else(|| Kept {
        version: VERSION,
        projects: of_the_app(state),
        more: Map::new(),
    });
    let answer = f(&mut kept.projects)?;
    if before.as_ref() != Some(&kept) {
        let text = serde_json::to_string_pretty(&kept).map_err(|e| failed(state, e))?;
        crate::write::write_atomic(&state.join(FILE), &text, 0o600)
            .map_err(|e| failed(state, e))?;
    }
    Ok(answer)
}
