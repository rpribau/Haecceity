//! `folders/list`, `places/open` and `places/found`, for a page in a browser (SIDEBAR.md §6.2): the
//! home engine's methods, for a page a person drives (R12). They give names of folders, of one level,
//! and nothing else; nothing of them reaches a model, a chat, a log or a trace (R14).

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use hae_config::opened;
use hae_config::places::{machine, tilde};
use hae_config::projects::{self, Judge};
use hae_protocol::visible;
use hae_protocol::wire::{
    Empty, FolderRow, FoldersInfo, FoldersListParams, FoldersListResult, FoldersWhy,
    PlacesFoundParams, PlacesOpenParams, PlacesOpenResult, PlacesRefusal, RpcError,
};
use nix::dir::{Dir, Type};
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout_at};
use unicode_normalization::UnicodeNormalization;

use crate::places::{answer, apart, failed, id, lobby, of_the_list, parse, read, refused};
use crate::{Control, Host, Slots};

/// Names in one answer.
const MAX_NAMES: usize = 200;
/// Entries of one folder that are read.
const MAX_ENTRIES: usize = 10_000;
/// The longest `text`, in bytes.
const MAX_TEXT: usize = 200;
/// How long a page waits for the disk.
const WAIT: Duration = Duration::from_secs(2);

/// Reads of the disk at once. One that never returns keeps its place until Haecceity is started
/// again ([S120]).
static READS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

/// What a page may do with folders (R13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// Nothing: the desktop app, or a server with no terminal because a command can reach it.
    Off,
    /// Only the folders that have chats, which `places/list` names already.
    Known,
    /// Walk the folders, and open any the judge takes.
    All,
}

impl Offer {
    /// `terminals`: this server has terminals for a page in a browser. The person's two settings are
    /// read again: both apply now.
    pub fn of(host: &Host, terminals: bool) -> Self {
        if !terminals {
            return Self::Off;
        }
        let config = host.current().config;
        match config.terminal.enabled && config.folders.browse {
            true => Self::All,
            false => Self::Known,
        }
    }

    /// `InitializeResult.folders`.
    pub fn info(self) -> FoldersInfo {
        FoldersInfo {
            machine: machine(),
            browse: self == Self::All,
        }
    }
}

/// `work` looks at a disk that may never answer: on a thread of its own, which the end of the program
/// does not wait for. `None`: the time is over.
async fn in_time<T: Send + 'static>(
    reads: &Arc<Semaphore>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let end = Instant::now() + WAIT;
    let place = timeout_at(end, reads.clone().acquire_owned()).await;
    let place = place.ok()?.ok()?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let started = std::thread::Builder::new()
        .name("folders".into())
        .spawn(move || {
            let done = work();
            drop(place);
            let _ = tx.send(done);
        });
    started.ok()?;
    timeout_at(end, rx).await.ok()?.ok()
}

/// What the page may walk: the home and the disks, less what is private or hidden (R15).
struct Machine {
    home: PathBuf,
    /// Each folder in one of these is a disk.
    disks: Vec<PathBuf>,
    judge: Judge,
}

/// The folders the disks of this machine are in.
fn disks() -> Vec<PathBuf> {
    let mut disks = Vec::new();
    if cfg!(target_os = "macos") {
        disks.push(PathBuf::from("/Volumes"));
    } else {
        if let Ok(Some(you)) = nix::unistd::User::from_uid(nix::unistd::getuid()) {
            disks.extend(["/media", "/run/media"].map(|dir| Path::new(dir).join(&you.name)));
        }
        disks.push(PathBuf::from("/mnt"));
    }
    // `/media/<you>` can be a link to the other one.
    let mut disks: Vec<PathBuf> = (disks.iter().filter_map(|d| d.canonicalize().ok())).collect();
    disks.sort();
    disks.dedup();
    disks
}

/// The home or the disk `path` lies in, by its spelling. The disk that holds the home is none: it has
/// the homes of other people.
fn root(path: &Path, home: &Path, disks: &[PathBuf]) -> Option<PathBuf> {
    if path.starts_with(home) {
        return Some(home.to_owned());
    }
    let disk = disks.iter().find_map(|disks| {
        let name = path.strip_prefix(disks).ok()?.components().next()?;
        Some(disks.join(name))
    });
    disk.filter(|disk| !home.starts_with(disk))
}

/// A folder of the home or of a disk.
struct Seen {
    real: PathBuf,
    /// The home or the disk it lies in.
    root: PathBuf,
}

impl Machine {
    fn here() -> Option<Self> {
        let home = std::env::home_dir()?;
        // The disk's own spelling, as `places/list` writes a project's folder with.
        let home = home.canonicalize().unwrap_or(home);
        Some(Self {
            home,
            disks: disks(),
            judge: Judge::here()?,
        })
    }

    /// The folder a `path` of the host names. A path no host gave (relative, with `..`) is nowhere.
    fn named(&self, path: &str) -> Result<PathBuf, PlacesRefusal> {
        let path = match path.strip_prefix('~') {
            Some("") => self.home.clone(),
            Some(rest) if rest.starts_with('/') => self.home.join(rest.trim_start_matches('/')),
            _ => PathBuf::from(path),
        };
        let up = path.components().any(|c| c == Component::ParentDir);
        match path.is_absolute() && !up {
            true => Ok(path),
            false => Err(PlacesRefusal::Outside),
        }
    }

    /// `path` as it is spelled is in the home or on a disk, with no hidden part.
    fn in_sight(&self, path: &Path) -> Result<PathBuf, PlacesRefusal> {
        let root = root(path, &self.home, &self.disks).ok_or(PlacesRefusal::Outside)?;
        // The home's own place may be hidden; a disk's name may not.
        let above = match root == self.home {
            true => root.as_path(),
            false => root.parent().unwrap_or(&root),
        };
        let below = path.strip_prefix(above).unwrap_or(path);
        let mut at = above.to_owned();
        for part in below.components() {
            at.push(part);
            if is_hidden(part.as_os_str(), &at) {
                return Err(PlacesRefusal::Hidden);
            }
        }
        Ok(root)
    }

    /// The folder `path` names, there or not, when a page may see it: as named and where it really is.
    /// Whether a refused one is there is not said ([S120]).
    fn may_see(&self, path: &Path) -> Result<Seen, PlacesRefusal> {
        let real = self.judge.may_show(path)?;
        self.in_sight(path)?;
        let root = self.in_sight(&real)?;
        // What a no-read rule covers.
        if let Ok(meta) = std::fs::symlink_metadata(&real) {
            opened::judge(&real, &meta).map_err(|_| PlacesRefusal::Protected)?;
        }
        Ok(Seen { real, root })
    }

    /// The folder that becomes a project when a page asks for `path`: judged again whatever it is
    /// (R2). `known`: the folders with chats, which `places/list` offers wherever they are.
    fn chosen(
        &self,
        path: &str,
        all: bool,
        known: &HashSet<PathBuf>,
    ) -> Result<PathBuf, PlacesRefusal> {
        let path = self.named(path)?;
        let real = self.judge.may_be(&path)?;
        if !(real == path && known.contains(&path)) {
            if !all {
                return Err(PlacesRefusal::Off);
            }
            self.may_see(&path)?;
        }
        // The repository it lies in, else itself.
        let folder = self.judge.judge(&path)?;
        if folder != real && !known.contains(&folder) {
            if !all {
                return Err(PlacesRefusal::Off);
            }
            self.may_see(&folder)?;
        }
        Ok(folder)
    }

    /// The folders of `at` that hold every word of `text`, each with its real place.
    fn folders(&self, at: &Path, entries: Vec<Entry>, words: &[String]) -> Vec<(String, PathBuf)> {
        let mut found: Vec<(String, PathBuf)> = (entries.into_iter())
            .filter_map(|(name, kind)| {
                let name = name.into_string().ok()?;
                let lower = plain(&name);
                if !words.iter().all(|w| lower.contains(w)) {
                    return None;
                }
                let path = at.join(&name);
                if is_hidden(OsStr::new(&name), &path) {
                    return None;
                }
                let real = match kind {
                    Some(Type::Directory) => path,
                    // Where it leads, or a disk that does not say what its entries are.
                    Some(Type::Symlink) | None => {
                        let real = path.canonicalize().ok()?;
                        self.in_sight(&real).ok()?;
                        real.is_dir().then_some(real)?
                    }
                    Some(_) => return None,
                };
                Some((name, real))
            })
            .collect();
        found.sort_by_cached_key(|(name, _)| (name.to_lowercase(), name.clone()));
        found
    }

    /// `folders/list`. `look` is the one read of the disk that may hang.
    fn list(&self, p: &FoldersListParams, state: &Path, look: Look) -> Result<Listed, RpcError> {
        let words: Vec<String> = plain(p.text.as_deref().unwrap_or_default())
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let path = p.path.as_deref().unwrap_or("~");
        // The home and the disks, not the real root.
        let machine = path == "/";
        let mut out = Listed {
            at: path.to_owned(),
            root: "/".to_owned(),
            ..Listed::default()
        };
        let looked: Vec<PathBuf> = if machine {
            if words.iter().all(|w| "home".contains(w)) {
                out.names.push(FolderRow {
                    name: "~".into(),
                    path: "~".into(),
                    listed: None,
                });
            }
            self.disks.clone()
        } else {
            let seen = (self.named(path))
                .and_then(|path| self.may_see(&path))
                .map_err(refused)?;
            out.at = tilde(&seen.real, &self.home);
            out.root = tilde(&seen.root, &self.home);
            vec![seen.real]
        };
        let listed = projects::list(state).map_err(of_the_list)?;
        for at in looked {
            let folder = match look(&at) {
                Ok(folder) => folder,
                Err(_) if machine => continue,
                Err(e) => {
                    out.why = Some(why(&e));
                    return Ok(out);
                }
            };
            // What was opened may not be what was judged: a link put in between.
            if folder.real != at && (machine || self.may_see(&folder.real).is_err()) {
                out.why = Some(FoldersWhy::Gone);
                return Ok(out);
            }
            out.many |= folder.many;
            for (name, real) in self.folders(&at, folder.entries, &words) {
                if out.names.len() == MAX_NAMES {
                    out.more += 1;
                    continue;
                }
                let path = at.join(&name);
                // A disk is named by its own folder, not by a link beside it.
                let beside = machine && real != path;
                if beside || self.may_see(&real).is_err() {
                    continue;
                }
                let listed = listed.iter().find(|p| !p.off && p.path == real);
                out.names.push(FolderRow {
                    path: tilde(&path, &self.home),
                    name,
                    listed: listed.map(|p| p.id.clone()),
                });
            }
        }
        Ok(out)
    }
}

/// One form for the letters typed and the disk's: macOS may keep é as two characters.
fn plain(text: &str) -> String {
    text.nfc().collect::<String>().to_lowercase()
}

/// An answer without the machine's name.
#[derive(Debug, Default)]
struct Listed {
    at: String,
    root: String,
    names: Vec<FolderRow>,
    more: u32,
    many: bool,
    why: Option<FoldersWhy>,
}

impl From<Listed> for FoldersListResult {
    fn from(l: Listed) -> Self {
        Self {
            machine: machine(),
            at: l.at,
            root: l.root,
            names: l.names,
            more: l.more,
            many: l.many,
            why: l.why,
        }
    }
}

/// A dot, or macOS's hidden flag (`~/Library`).
fn is_hidden(name: &OsStr, path: &Path) -> bool {
    if name.as_bytes().starts_with(b".") {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const UF_HIDDEN: u32 = 0x8000;
        std::fs::symlink_metadata(path).is_ok_and(|m| m.st_flags() & UF_HIDDEN != 0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        false
    }
}

/// A name of a folder, and what it is when the disk says so.
type Entry = (OsString, Option<Type>);

/// An opened folder.
struct Folder {
    /// Where the kernel says it is.
    real: PathBuf,
    entries: Vec<Entry>,
    /// It holds more than were read.
    many: bool,
}

type Look = fn(&Path) -> io::Result<Folder>;

/// The one read of a folder: opened once, its names read through its descriptor.
fn look(at: &Path) -> io::Result<Folder> {
    let (file, real) = opened::open_object(at)?;
    let mut dir = Dir::from_fd(file.into())?;
    let mut folder = Folder {
        real,
        entries: Vec::new(),
        many: false,
    };
    for entry in dir.iter() {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name == "." || name == ".." {
            continue;
        }
        if folder.entries.len() == MAX_ENTRIES {
            folder.many = true;
            break;
        }
        folder.entries.push((name.to_owned(), entry.file_type()));
    }
    Ok(folder)
}

fn why(e: &io::Error) -> FoldersWhy {
    match e.kind() {
        // macOS's own refusal (Desktop, Documents, Downloads) is this kind too.
        io::ErrorKind::PermissionDenied => FoldersWhy::Refused,
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => FoldersWhy::Gone,
        _ => FoldersWhy::Slow,
    }
}

/// `folders/list`.
pub async fn list(
    slots: &Slots,
    conn: &str,
    offer: Offer,
    params: Value,
) -> Result<Value, RpcError> {
    let state = lobby(slots, conn)?;
    let p: FoldersListParams = match params {
        Value::Null => FoldersListParams::default(),
        params => parse(params)?,
    };
    if p.text.as_ref().is_some_and(|t| t.len() > MAX_TEXT) {
        return Err(crate::places::invalid("text"));
    }
    let blank = |why| Listed {
        at: p.path.clone().unwrap_or_else(|| "~".into()),
        root: root_as_spelled(p.path.as_deref().unwrap_or("~")),
        why: Some(why),
        ..Listed::default()
    };
    let listed = match offer {
        Offer::Off => return Err(refused(PlacesRefusal::Off)),
        Offer::Known => blank(FoldersWhy::Off),
        Offer::All => {
            let p = p.clone();
            match in_time(&READS, move || listing(&p, &state, look)).await {
                Some(listed) => listed?,
                None => blank(FoldersWhy::Slow),
            }
        }
    };
    answer(FoldersListResult::from(listed))
}

/// [`FoldersListResult::root`] when no disk was asked where the folder is.
fn root_as_spelled(path: &str) -> String {
    if path.starts_with('~') {
        return "~".into();
    }
    let home = std::env::home_dir().unwrap_or_default();
    let root = root(Path::new(path), &home, &disks());
    root.map_or_else(|| "/".into(), |r| tilde(&r, &home))
}

fn listing(p: &FoldersListParams, state: &Path, look: Look) -> Result<Listed, RpcError> {
    let machine = Machine::here().ok_or_else(|| refused(PlacesRefusal::Home))?;
    machine.list(p, state, look)
}

/// `places/open`: the folder is a project of the list, on top. It gives no trust (R3).
pub async fn open(
    slots: &Slots,
    conn: &str,
    offer: Offer,
    params: Value,
) -> Result<Value, RpcError> {
    let state = lobby(slots, conn)?;
    let p: PlacesOpenParams = parse(params)?;
    let folder = chosen(slots, offer, p.path).await?;
    let (folder_, off) = (folder.clone(), p.off);
    let (project, had) =
        apart(move || projects::add(&state, &folder_, off).map_err(of_the_list)).await?;
    if !had {
        say(slots, &folder);
    }
    slots.broadcast(Control::SessionsChanged);
    answer(PlacesOpenResult { id: project.id })
}

/// `places/found` (§5.4): the folder of a gone project is there now, and its chats go with it.
pub async fn found(
    slots: &Slots,
    conn: &str,
    offer: Offer,
    params: Value,
) -> Result<Value, RpcError> {
    let state = lobby(slots, conn)?;
    let p: PlacesFoundParams = parse(params)?;
    id(&p.id, "id")?;
    let folder = chosen(slots, offer, p.path).await?;
    let (host, folder_) = (slots.clone(), folder.clone());
    apart(move || {
        projects::found(&state, &p.id, &folder_).map_err(of_the_list)?;
        // The chats are settled by a list; what fails here is done by the page's next one.
        let _ = read(host.host(), &state);
        Ok(())
    })
    .await?;
    say(slots, &folder);
    slots.broadcast(Control::SessionsChanged);
    answer(Empty {})
}

async fn chosen(slots: &Slots, offer: Offer, path: String) -> Result<PathBuf, RpcError> {
    if offer == Offer::Off {
        return Err(refused(PlacesRefusal::Off));
    }
    let host = slots.clone();
    let known = apart(move || {
        let host = host.host();
        let heads = (host.chats.list(host.store()))
            .map_err(|_| failed("the chats cannot be listed".into()))?;
        Ok(heads.into_iter().filter_map(|h| h.project).collect())
    })
    .await?;
    let judged = in_time(&READS, move || {
        let machine = Machine::here().ok_or(PlacesRefusal::Home)?;
        machine.chosen(&path, offer == Offer::All, &known)
    });
    match judged.await {
        Some(folder) => folder.map_err(refused),
        None => Err(failed("that folder does not answer: try again".into())),
    }
}

/// R14: the person at the terminal of `hae serve` sees what a page opened.
fn say(slots: &Slots, folder: &Path) {
    let home = std::env::home_dir().unwrap_or_default();
    let home = home.canonicalize().unwrap_or(home);
    let folder = visible(&tilde(folder, &home));
    let line = format!("opened {folder} as a project, from the page");
    slots.host().settings().say(line);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(home: &Path, disks: Vec<PathBuf>) -> Machine {
        let keys = hae_config::places::key_places(home);
        Machine {
            home: home.to_owned(),
            disks,
            judge: Judge::of(home, &keys, &[]),
        }
    }

    fn ask(machine: &Machine, path: &str) -> Result<Listed, RpcError> {
        let state = tempfile::tempdir().unwrap();
        let p = FoldersListParams {
            path: Some(path.into()),
            text: None,
        };
        machine.list(&p, state.path(), look)
    }

    #[test]
    fn folders_list_stops_at_its_limits() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let full = home.join("full");
        std::fs::create_dir(&full).unwrap();
        for i in 0..MAX_NAMES + 40 {
            std::fs::create_dir(full.join(format!("d{i:05}"))).unwrap();
        }
        let machine = machine(&home, Vec::new());
        let list = ask(&machine, "~/full").unwrap();
        assert_eq!((list.names.len(), list.more, list.many), (200, 40, false));
        assert_eq!(list.names[0].name, "d00000");
        // A farm of links, each of which is looked up.
        for i in 0..MAX_ENTRIES {
            std::os::unix::fs::symlink(home.join("full/d00000"), full.join(format!("f{i}")))
                .unwrap();
        }
        let started = std::time::Instant::now();
        let list = ask(&machine, "~/full").unwrap();
        assert!(list.many && list.names.len() <= MAX_NAMES);
        assert!(started.elapsed() < WAIT, "{:?}", started.elapsed());
        assert_eq!(look(&full).unwrap().entries.len(), MAX_ENTRIES);
    }

    #[test]
    fn a_disk_is_listed_and_a_link_beside_it_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let (home, disks) = (base.join("home/ana"), base.join("disks"));
        for dir in ["Archive/scans", ".hidden/x", "big/home/bo"] {
            std::fs::create_dir_all(disks.join(dir)).unwrap();
        }
        std::fs::create_dir_all(home.join("code")).unwrap();
        std::os::unix::fs::symlink("/", disks.join("Macintosh HD")).unwrap();
        std::os::unix::fs::symlink(disks.join("Archive"), disks.join("Old")).unwrap();
        let here = machine(&home, vec![disks.clone()]);
        let paths = |l: Listed| -> Vec<String> { l.names.into_iter().map(|n| n.path).collect() };
        let disk = |name: &str| disks.join(name).display().to_string();
        assert_eq!(
            paths(ask(&here, "/").unwrap()),
            ["~".to_owned(), disk("Archive"), disk("big")]
        );
        let archive = ask(&here, &disk("Archive")).unwrap();
        assert_eq!(
            (&archive.at, &archive.root),
            (&disk("Archive"), &disk("Archive"))
        );
        assert_eq!(paths(archive), [disk("Archive/scans")]);
        let none = HashSet::new();
        for (path, why) in [
            (disk(".hidden/x"), PlacesRefusal::Hidden),
            (disk(""), PlacesRefusal::Outside),
            (base.display().to_string(), PlacesRefusal::Home),
        ] {
            assert!(ask(&here, &path).is_err(), "{path}");
            assert_eq!(here.chosen(&path, true, &none), Err(why), "{path}");
        }
        // The disk that holds the home has the homes of others too.
        let there = machine(&disks.join("big/home/ana"), vec![disks.clone()]);
        assert!(ask(&there, &disk("big/home/bo")).is_err());
        assert!(!paths(ask(&there, "/").unwrap()).contains(&disk("big")));
    }

    /// R16: two reads that never return, and the engine goes on; the chooser says "slow".
    #[tokio::test]
    async fn a_dead_disk_does_not_hold_the_engine() {
        let dead: Look = |_| {
            loop {
                std::thread::park();
            }
        };
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let reads = Arc::new(Semaphore::new(2));
        let read = |look: Look| {
            let (home, reads) = (home.clone(), reads.clone());
            async move {
                let p = FoldersListParams::default();
                let work = move || {
                    let machine = machine(&home, Vec::new());
                    machine.list(&p, &home.join("state"), look).unwrap().names
                };
                in_time(&reads, work).await
            }
        };
        assert!(read(look).await.is_some());
        let started = std::time::Instant::now();
        let mut beats = 0;
        let mut beat = tokio::time::interval(Duration::from_millis(50));
        let two = async { tokio::join!(read(dead), read(dead)) };
        tokio::pin!(two);
        let ended = loop {
            tokio::select! {
                ended = &mut two => break ended,
                _ = beat.tick() => beats += 1,
            }
        };
        assert_eq!(ended, (None, None));
        assert!(beats > 10, "nothing else ran: {beats}");
        // Both places are taken: a disk that answers has to wait too, and no longer.
        assert!(read(look).await.is_none());
        assert!(started.elapsed() < WAIT * 3, "{:?}", started.elapsed());
    }
}
