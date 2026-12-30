//! The files half of a going-back (docs/design/REWIND.md §5.4, §5.5). Putting a file back is a
//! write, judged when it is made (R2): the index and the redo record say what to write, never where
//! one may write. Each path is opened once by `hae_tools`' writer, judged where the kernel says it
//! is, compared, and written through what was opened. No file is opened here in another way.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use hae_protocol::{BackHow, FileBack, FileLeft, LeftWhy, visible};
use hae_tools::builtin::{Restorer, restore_opened};

use super::{MAX_ROWS, cut_at};
use crate::PermissionManager;
use crate::checkpoints::{Checkpoints, Line, MAX_CHAT, MAX_FILE, Redo, RedoFile, RedoState, hash};
use crate::trace::{OUTSIDE, relative};
use crate::trust_state::TrustState;

/// The characters of a path the person is shown.
const PATH_CHARS: usize = 300;

/// The chat whose files go back, and who judges each write (R2 b, c).
#[derive(Clone)]
pub(crate) struct Place {
    pub checkpoints: Arc<Checkpoints>,
    pub session: String,
    pub root: PathBuf,
    pub permissions: Arc<PermissionManager>,
    pub trust: Arc<TrustState>,
}

/// A file the edit tools wrote in the turn that starts at `message`, of which no copy was kept.
pub(crate) struct Unkept {
    pub message: u32,
    pub path: String,
    pub why: LeftWhy,
}

/// The three lists of a plan, at most 200 of each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    pub back: Vec<FileBack>,
    pub changed: Vec<FileBack>,
    pub left: Vec<FileLeft>,
    /// How many of each were cut.
    pub more: [u32; 3],
    /// The hash `--force` takes; empty when `changed` is.
    pub force: String,
    /// All of `back` and of `changed`, with the paths as they are.
    steps: [Vec<RedoFile>; 2],
    all_left: Vec<(String, LeftWhy)>,
}

/// What became of the files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// Written or removed.
    pub back: u32,
    pub left: Vec<FileLeft>,
    /// How many of `left` were cut.
    pub more: u32,
}

/// Saves the record as it is now, synced: called before the first write and after each.
pub(crate) type Save<'a> = &'a (dyn Fn(&Redo) -> std::io::Result<()> + Send + Sync);

/// A path is hostile text where it is shown (R7).
fn shown(path: &str) -> String {
    cut_at(&visible(path), PATH_CHARS)
}

/// The first rows, and how many more there are.
fn rows<T, R>(all: &[T], row: impl Fn(&T) -> R) -> (Vec<R>, u32) {
    let rows = all.iter().take(MAX_ROWS).map(row).collect();
    (rows, all.len().saturating_sub(MAX_ROWS) as u32)
}

fn left_rows(all: &[(String, LeftWhy)]) -> (Vec<FileLeft>, u32) {
    rows(all, |(path, why)| FileLeft {
        path: shown(path),
        why: *why,
    })
}

impl Place {
    /// `path` opened for a write, with what it holds (`None`: no file is there), or why nothing is
    /// written there: judged now, on where the kernel says it is.
    fn open(&self, path: &str) -> Result<(Restorer, Option<Vec<u8>>), LeftWhy> {
        let at = restore_opened(&self.root.join(path)).map_err(|e| match e.kind() {
            // A folder, or `NOT_REGULAR`.
            std::io::ErrorKind::IsADirectory | std::io::ErrorKind::Other => LeftWhy::Linked,
            _ => LeftWhy::Error,
        })?;
        let real = at.real();
        if let Some(why) = self.permissions.never_put_back(real) {
            return Err(why);
        }
        if !(self.trust.bound_items(&real.to_string_lossy())).is_empty() {
            return Err(LeftWhy::Bound);
        }
        if at.linked() {
            return Err(LeftWhy::Linked);
        }
        if !at.exists() {
            return Ok((at, None));
        }
        let bytes = at.read(MAX_FILE as u64 + 1).map_err(|_| LeftWhy::Error)?;
        if bytes.len() > MAX_FILE {
            // No copy of it can be kept for Redo, so it is not overwritten (`[R14]`).
            return Err(LeftWhy::Large);
        }
        Ok((at, Some(bytes)))
    }

    fn object(&self, name: &str) -> Result<Vec<u8>, LeftWhy> {
        (self.checkpoints.object(&self.session, name)).map_err(|_| LeftWhy::Gone)
    }

    /// `bytes` are the start of the copy `name`, or neither is there.
    fn starts(&self, bytes: Option<&[u8]>, name: Option<&str>) -> bool {
        match (bytes, name) {
            (None, None) => true,
            (Some(bytes), Some(name)) => self.object(name).is_ok_and(|all| all.starts_with(bytes)),
            _ => false,
        }
    }

    /// The file goes from the content `from` to `to` (hashes; `None`: no file), if it still holds
    /// `from`, or if an earlier write of it was cut (`cut`) and it holds a part of either. An error
    /// says why it is left, and whether it was touched.
    fn swap(
        &self,
        file: &RedoFile,
        from: Option<&str>,
        to: Option<&str>,
        cut: bool,
    ) -> Result<(), (LeftWhy, bool)> {
        let left = |why| (why, false);
        let (at, bytes) = self.open(&file.path).map_err(left)?;
        let bytes = bytes.as_deref();
        let now = bytes.map(hash);
        if now.as_deref() == to {
            return Ok(());
        }
        if now.as_deref() != from && !(cut && (self.starts(bytes, from) || self.starts(bytes, to)))
        {
            return Err(left(LeftWhy::Changed));
        }
        let written = match to.map(|name| self.object(name)).transpose().map_err(left)? {
            Some(bytes) => {
                // Before the write: a note too many is safe, a missing one is T54-016 (§6.7).
                let real = at.real().to_string_lossy().into_owned();
                self.permissions.note_unasked_edits(&[real]);
                at.write(&bytes, file.mode)
            }
            None => at.remove(),
        };
        let Err(e) = written else {
            return Ok(());
        };
        tracing::warn!(path = %file.path, error = %e, "a file is not put back");
        let after = (self.open(&file.path)).map(|(_, bytes)| bytes.map(|b| hash(&b)));
        match after {
            Ok(after) if after.as_deref() == to => Ok(()),
            after => Err((LeftWhy::Error, after != Ok(now))),
        }
    }
}

/// What going back over the turns `lines` are of would do to each file (§5.4).
pub(crate) fn plan(place: &Place, lines: &[Line], unkept: &[Unkept]) -> Files {
    let mut files: BTreeMap<&str, Vec<&Line>> = BTreeMap::new();
    for line in lines {
        files.entry(&line.path).or_default().push(line);
    }
    let mut left: BTreeMap<String, LeftWhy> = BTreeMap::new();
    for file in unkept {
        let (path, why) = match file.path.as_str() {
            OUTSIDE => (OUTSIDE.to_owned(), LeftWhy::Outside),
            path => (relative(&place.root.join(path), &place.root), file.why),
        };
        // The copy of a later turn is not what the file was before this one.
        if (files.get(path.as_str())).is_none_or(|lines| file.message < lines[0].message) {
            files.remove(path.as_str());
            left.entry(path).or_insert(why);
        }
    }
    let stored = place.checkpoints.stored(&place.session);
    let mut room = stored.map_or(0, |stored| MAX_CHAT.saturating_sub(stored));
    let [mut back, mut changed] = <[Vec<(RedoFile, FileBack)>; 2]>::default();
    for (path, lines) in files {
        let first = lines[0];
        let mut one = || {
            if let Some(why) = first.left {
                return Err(why);
            }
            let (at, bytes) = place.open(path)?;
            let was = bytes.as_deref().map(hash);
            if was == first.before && first.existed == was.is_some() {
                return Ok(None);
            }
            let size = match &first.before {
                Some(name) => place.object(name)?.len() as u64,
                None if first.existed => return Err(LeftWhy::Gone),
                None => 0,
            };
            let row = FileBack {
                path: shown(path),
                how: match (&was, &first.before) {
                    (Some(_), None) => BackHow::Remove,
                    (None, _) => BackHow::Create,
                    _ => BackHow::Restore,
                },
                bytes: size,
            };
            // A call that was cut before its write has no `after`: the one before it holds.
            let last = lines.iter().rev().find_map(|l| l.after.as_ref());
            let ours = was.is_some() && was.as_ref() == last;
            if let (true, Some(bytes), Some(was)) = (ours, &bytes, &was)
                && place.object(was).is_err()
            {
                room = (room.checked_sub(bytes.len() as u64)).ok_or(LeftWhy::Full)?;
            }
            let step = RedoFile {
                path: path.to_owned(),
                mode: if was.is_some() { at.mode() } else { first.mode },
                was,
                now: first.before.clone(),
                done: false,
                writing: false,
            };
            Ok(Some((ours, step, row)))
        };
        match one() {
            Ok(None) => {}
            Ok(Some((true, step, row))) => back.push((step, row)),
            Ok(Some((false, step, row))) => changed.push((step, row)),
            Err(why) => {
                left.insert(path.to_owned(), why);
            }
        }
    }
    let all_left: Vec<_> = left.into_iter().collect();
    let now: Vec<_> = changed.iter().map(|(f, _)| (&f.path, &f.was)).collect();
    let force = match now.is_empty() {
        true => String::new(),
        false => hash(serde_json::json!(now).to_string().as_bytes()),
    };
    let (back_rows, more_back) = rows(&back, |(_, row)| row.clone());
    let (changed_rows, more_changed) = rows(&changed, |(_, row)| row.clone());
    let (left, more_left) = left_rows(&all_left);
    Files {
        back: back_rows,
        changed: changed_rows,
        left,
        more: [more_back, more_changed, more_left],
        force,
        steps: [back, changed].map(|files| files.into_iter().map(|(f, _)| f).collect()),
        all_left,
    }
}

/// §5.5 step 1, before the record is written: the content now of each file to be touched goes to
/// the copies and the file to `redo.files`. A record of a going-back that stopped half-way has
/// files already, some of them written. `force`: the files of the plan's `changed` too. What is
/// left, and why.
pub(crate) fn keep(
    place: &Place,
    redo: &mut Redo,
    plan: &Files,
    force: bool,
) -> Vec<(String, LeftWhy)> {
    redo.files.retain(|file| file.done || file.writing);
    let mut left = plan.all_left.clone();
    let [back, changed] = &plan.steps;
    let (forced, not) = changed.split_at(if force { changed.len() } else { 0 });
    left.extend(not.iter().map(|f| (f.path.clone(), LeftWhy::Changed)));
    for file in back.iter().chain(forced) {
        let known = redo.files.iter().position(|f| f.path == file.path);
        // Cut in the middle of its write: the record has what it held.
        if known.is_some_and(|i| redo.files[i].writing) {
            continue;
        }
        let kept = place.open(&file.path).and_then(|(_, bytes)| {
            if bytes.as_deref().map(hash) != file.was {
                return Err(LeftWhy::Changed);
            }
            match bytes.map(|b| place.checkpoints.put(&place.session, &b)) {
                None | Some(Ok(Some(_))) => Ok(()),
                Some(Ok(None)) => Err(LeftWhy::Full),
                Some(Err(_)) => Err(LeftWhy::Error),
            }
        });
        match (kept, known) {
            (Ok(()), Some(i)) => redo.files[i] = file.clone(),
            (Ok(()), None) => redo.files.push(file.clone()),
            (Err(why), _) => left.push((file.path.clone(), why)),
        }
    }
    left.retain(|(path, _)| !(redo.files.iter()).any(|f| f.writing && f.path == *path));
    left
}

/// Step 2: puts back `redo.files`, each marked `done` and saved as it is written; `left` is what
/// [`keep`] left.
pub(crate) fn put_back(
    place: &Place,
    redo: &mut Redo,
    left: Vec<(String, LeftWhy)>,
    save: Save<'_>,
) -> Outcome {
    each(redo, left, save, |file, cut| {
        if !file.done {
            place.swap(file, file.was.as_deref(), file.now.as_deref(), cut)?;
            file.done = true;
        }
        Ok(true)
    })
}

/// `/redo`: each file of `redo.files` that was written gets what it held before.
pub(crate) fn bring_back(place: &Place, redo: &mut Redo, save: Save<'_>) -> Outcome {
    if redo.state == RedoState::Started {
        // The one whose write was cut: what is not written at all is not touched.
        redo.files.retain(|f| f.done || f.writing);
    }
    each(redo, Vec::new(), save, |file, cut| {
        if !file.done && !cut {
            return Ok(false);
        }
        place.swap(file, file.now.as_deref(), file.was.as_deref(), cut)?;
        file.done = false;
        Ok(true)
    })
}

/// `write` for each file of `redo`, which gets the file and whether an earlier write of it was cut,
/// and says whether the file counts. The record says which one is being written before it is.
fn each(
    redo: &mut Redo,
    mut left: Vec<(String, LeftWhy)>,
    save: Save<'_>,
    write: impl Fn(&mut RedoFile, bool) -> Result<bool, (LeftWhy, bool)>,
) -> Outcome {
    let mut back = 0;
    for i in 0..redo.files.len() {
        let cut = std::mem::replace(&mut redo.files[i].writing, true);
        if let Err(e) = save(redo) {
            // Not known to be recorded: not written.
            tracing::warn!(error = %e, "the redo record is not written");
            redo.files[i].writing = cut;
            left.push((redo.files[i].path.clone(), LeftWhy::Error));
            continue;
        }
        let file = &mut redo.files[i];
        match write(file, cut) {
            Ok(counts) => {
                back += u32::from(counts);
                file.writing = false;
            }
            Err((why, touched)) => {
                file.writing = cut || touched;
                left.push((file.path.clone(), why));
            }
        }
    }
    if let Err(e) = save(redo) {
        tracing::warn!(error = %e, "the redo record is not written");
    }
    left.sort_by(|a, b| a.0.cmp(&b.0));
    let (left, more) = left_rows(&left);
    Outcome { back, left, more }
}
