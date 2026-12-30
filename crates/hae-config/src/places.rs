//! The key places, the browsers' folders, and what each front end asks of them (SIDEBAR.md §3.3);
//! and the folder a chat with no folder has as its project (§3.1). Read by the tools' ask for a
//! folder, by the judge of a project folder and by the chooser: no fourth list. And which places have an
//! engine ([`Engines`], §2.2), which the window and `hae serve` both ask.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The two paths name one file or folder.
pub fn same_file(a: &Path, b: &Path) -> bool {
    matches!((id(a), id(b)), (Some(a), Some(b)) if a == b)
}

fn id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

/// The places under `home` that hold the person's keys, sign-ins, private stores and the files a
/// shell starts with, there or not (SIDEBAR.md §3.3, [S120]).
// shortcut: the places known here; a key kept elsewhere is not covered. Add a row when one is named.
pub fn key_places(home: &Path) -> Vec<PathBuf> {
    let above = |dir: Option<PathBuf>| dir.as_deref().and_then(Path::parent).map(Path::to_owned);
    key_places_in(
        home,
        above(crate::config_dir()).as_deref(),
        above(crate::data_dir()).as_deref(),
        cfg!(target_os = "macos"),
    )
}

/// [`key_places`] for the person's `XDG_CONFIG_HOME` and `XDG_DATA_HOME`, on either system.
pub fn key_places_in(
    home: &Path,
    config: Option<&Path>,
    data: Option<&Path>,
    macos: bool,
) -> Vec<PathBuf> {
    let under = |own: &str, moved: Option<&Path>, names: &[&str]| -> Vec<PathBuf> {
        (std::iter::once(home.join(own)).chain(moved.map(Path::to_owned)))
            .flat_map(|base| names.iter().map(move |n| base.join(n)).collect::<Vec<_>>())
            .collect()
    };
    let mut places = under(
        "",
        None,
        &[
            ".ssh",
            ".aws",
            ".gnupg",
            ".kube",
            ".docker",
            ".azure",
            ".password-store",
            ".netrc",
            ".npmrc",
            ".pypirc",
            ".git-credentials",
            ".cargo/credentials.toml",
            ".zshrc",
            ".zshenv",
            ".zprofile",
            ".zlogin",
            ".bashrc",
            ".bash_profile",
            ".bash_login",
            ".profile",
            ".pgpass",
            ".my.cnf",
            ".vault-token",
            ".boto",
            ".s3cfg",
            ".terraform.d/credentials.tfrc.json",
            ".gem/credentials",
            ".composer/auth.json",
            ".m2/settings.xml",
            ".gradle/gradle.properties",
            ".bash_history",
            ".zsh_history",
            ".oci",
            ".claude",
            ".claude.json",
            ".codex",
            ".hermes",
            ".gemini",
            ".ollama",
            ".fly",
            ".supabase",
            ".zsh_sessions",
            // T148-001: run by the default shells and frameworks besides the ones above.
            ".bash_aliases",
            ".bash_logout",
            ".zlogout",
            ".bashrc.d",
            ".oh-my-zsh/custom",
            // T148-002
            ".cache/huggingface",
            ".huggingface",
            ".kaggle",
            ".pulumi",
            ".railway",
            ".doppler",
            ".ethereum/keystore",
            ".bitcoin",
            ".electrum/wallets",
            ".copilot",
            ".cursor",
            ".continue",
        ],
    );
    places.extend(under(
        ".config",
        config,
        &[
            "gcloud",
            "gh",
            "op",
            "fish/config.fish",
            "git/credentials",
            "rclone",
            "sops",
            "doctl",
            "opencode",
            "fish/conf.d",
            "fish/functions",
            "tea",
            "glab-cli",
            "github-copilot",
            "hcloud",
            "stripe",
            "hub",
            "zsh",
            "configstore",
            "ngrok",
            "solana",
            "goose",
            "aichat",
        ],
    ));
    places.extend(under(".local/share", data, &["opencode", "fish"]));
    places.extend(if macos {
        under(
            "Library",
            None,
            &[
                "Keychains",
                "Cookies",
                "Accounts",
                "Mail",
                "Messages",
                "Group Containers",
                "Containers",
                "Application Support/com.apple.TCC",
                "Mobile Documents",
                "HTTPStorages",
                "Application Support/tea",
                "Application Support/Bitwarden",
                "Application Support/Telegram Desktop/tdata",
                "Application Support/Signal",
                "Application Support/Slack",
                "Application Support/discord/Local Storage",
                "Application Support/Exodus",
                "Application Support/io.datasette.llm",
                "Application Support/com.vercel.cli",
                "Application Support/ngrok",
                "Preferences/netlify",
            ],
        )
    } else {
        let mut linux = under(
            ".local/share",
            data,
            &[
                "keyrings",
                "kwalletd",
                "TelegramDesktop/tdata",
                "com.vercel.cli",
            ],
        );
        linux.push(home.join(".pki/nssdb"));
        linux.extend(under(
            ".config",
            config,
            &[
                "Bitwarden",
                "1Password",
                "autostart",
                "systemd/user",
                "Signal",
                "Slack",
                "discord/Local Storage",
                "Exodus",
                "io.datasette.llm",
            ],
        ));
        linux
    });
    places.sort();
    places.dedup();
    places
}

/// Haecceity's config, data and state folders.
pub fn own_places() -> Vec<PathBuf> {
    [crate::config_dir(), crate::data_dir(), crate::state_dir()]
        .into_iter()
        .flatten()
        .collect()
}

/// Every place a yes for a folder may never cover: [`key_places`], [`own_places`], [`browsers_in`]
/// and the config files that hold a key now.
pub fn guarded_places(home: &Path) -> Vec<PathBuf> {
    let mut places = key_places(home);
    places.extend(own_places());
    places.extend(browsers_in(
        home,
        crate::config_dir().as_deref(),
        cfg!(target_os = "macos"),
    ));
    places.extend(crate::child::secret_files());
    places
}

/// Why a folder is never open for a whole chat (SIDEBAR.md D9, R6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Once {
    /// The home folder itself.
    Home,
    /// A guarded place, or a folder in one.
    Keys,
    /// A folder above the home, or one that holds a guarded place.
    Holds,
    /// [S102] Its path would be read as a pattern (`*`, `?`, `\`) and cover other folders.
    Pattern,
}

impl Once {
    /// The value of an ask's `metadata.once`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Keys => "keys",
            Self::Holds => "holds",
            Self::Pattern => "pattern",
        }
    }

    /// A search of the whole folder would go through the person's private places ([S101]).
    pub fn is_private(self) -> bool {
        self != Self::Pattern
    }
}

/// Why `dir` may be allowed only once at a time; `None`: also for a whole chat.
pub fn once(dir: &Path) -> Option<Once> {
    match std::env::home_dir() {
        Some(home) => once_in(dir, &home, &guarded_places(&home)),
        // With no home nothing says what is private.
        None => Some(Once::Holds),
    }
}

/// [`once`] for the home `home` and the guarded `places`. A place is known by what it is on the
/// disk (the same file, so another case or a link of it too), one not made yet by its name.
pub fn once_in(dir: &Path, home: &Path, places: &[PathBuf]) -> Option<Once> {
    Guard::new(home, places).once(dir)
}

/// An edit of one of `files` reaches a guarded place: a yes given for something else never covers
/// it (T146-003). A place the project at `root` itself lies in is not one: there it is the project.
pub fn reaches_guarded(files: &[PathBuf], root: &Path) -> bool {
    let Some(home) = std::env::home_dir() else {
        return false;
    };
    let root = chain(root);
    let places: Vec<Chain> = (guarded_places(&home).iter())
        .map(|p| chain(p))
        .filter(|p| !under(&root, p))
        .collect();
    (files.iter().map(|f| chain(f))).any(|f| places.iter().any(|p| under(&f, p)))
}

/// T148-001: one of `files` is, as spelled or on the disk, under a file or folder directly in the
/// home whose name starts with a dot: no list names every file a program runs there. A project at
/// `root` that lies under such a folder is exempt inside itself.
pub fn reaches_hidden(files: &[PathBuf], root: &Path) -> bool {
    let Some(home) = std::env::home_dir() else {
        return false;
    };
    let homes = [disk_path(&home), home];
    let dot = |path: &Path| {
        homes.iter().any(|home| {
            let below = path.strip_prefix(home).ok();
            matches!(below.and_then(|b| b.components().next()),
                Some(std::path::Component::Normal(n)) if n.as_encoded_bytes().starts_with(b"."))
        })
    };
    let exempt = dot(&disk_path(root));
    let root = chain(root);
    files
        .iter()
        .any(|f| (dot(f) || dot(&disk_path(f))) && !(exempt && under(&chain(f), &root)))
}

/// The files and folders a shell runs at its start or end, under the home.
const START_FILES: &[&str] = &[
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".bashrc",
    ".bashrc.d",
    ".bash_aliases",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".profile",
    ".oh-my-zsh/custom",
    ".config/zsh",
    ".config/fish/config.fish",
    ".config/fish/conf.d",
    ".config/fish/functions",
];

/// One of `files` is one of [`START_FILES`].
pub fn reaches_start_file(files: &[PathBuf]) -> bool {
    let Some(home) = std::env::home_dir() else {
        return false;
    };
    let places: Vec<Chain> = (START_FILES.iter()).map(|p| chain(&home.join(p))).collect();
    (files.iter().map(|f| chain(f))).any(|f| places.iter().any(|p| under(&f, p)))
}

/// [`once_in`] for many folders: the home and the places are looked up once.
pub(crate) struct Guard {
    home: Chain,
    real_home: PathBuf,
    places: Vec<Chain>,
}

impl Guard {
    pub(crate) fn new(home: &Path, places: &[PathBuf]) -> Self {
        Self {
            home: chain(home),
            real_home: disk_path(home),
            places: places.iter().map(|p| chain(p)).collect(),
        }
    }

    pub(crate) fn once(&self, dir: &Path) -> Option<Once> {
        let dir_chain = chain(dir);
        if under(&dir_chain, &self.home) && under(&self.home, &dir_chain) {
            return Some(Once::Home);
        }
        if self.places.iter().any(|place| under(&dir_chain, place)) {
            return Some(Once::Keys);
        }
        if self.above_home(dir) || self.places.iter().any(|place| under(place, &dir_chain)) {
            return Some(Once::Holds);
        }
        crate::keys::real_path(dir)
            .to_string_lossy()
            .contains(['*', '?', '\\'])
            .then_some(Once::Pattern)
    }

    /// `dir` is the home or a folder above it, by any path the disk gives it (T146-001).
    pub(crate) fn above_home(&self, dir: &Path) -> bool {
        let dir = disk_path(dir);
        // macOS's data volume holds every account's home through firmlinks.
        let volume = cfg!(target_os = "macos")
            && ["/System", "/System/Volumes", DATA_VOLUME]
                .iter()
                .any(|v| dir == Path::new(v));
        volume
            || under(&self.home, &chain(&dir))
            // A second mount or a firmlink: `dir` holds the home under the names below some
            // ancestor of it.
            || (self.real_home.ancestors().skip(1)).any(|a| {
                (self.real_home.strip_prefix(a))
                    .is_ok_and(|below| same_file(&dir.join(below), &self.real_home))
            })
    }
}

/// `dir` is `place` or a folder in it, as [`once_in`] compares.
pub fn is_under(dir: &Path, place: &Path) -> bool {
    under(&chain(dir), &chain(place))
}

/// A path and each folder above it: what it is on the disk, and the names from it down to the path,
/// in lower case.
type Chain = Vec<(Option<(u64, u64)>, Vec<String>)>;

const DATA_VOLUME: &str = "/System/Volumes/Data";

/// `path` as the disk has it: links resolved, and on macOS a path through the data volume as the
/// one its firmlink gives (`/System/Volumes/Data/Users/x` is `/Users/x`).
pub fn disk_path(path: &Path) -> PathBuf {
    let real = crate::keys::real_path(path);
    if cfg!(target_os = "macos")
        && let Ok(rest) = real.strip_prefix(DATA_VOLUME)
        && let Some(first) = rest.components().next()
        && same_file(
            &Path::new(DATA_VOLUME).join(first),
            &Path::new("/").join(first),
        )
    {
        return Path::new("/").join(rest);
    }
    real
}

fn chain(path: &Path) -> Chain {
    let real = disk_path(path);
    real.ancestors()
        .map(|a| {
            let below = real.strip_prefix(a).unwrap_or(Path::new(""));
            let names = (below.components())
                .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
                .collect();
            (id(a), names)
        })
        .collect()
}

fn under(path: &Chain, place: &Chain) -> bool {
    let Some((base, below)) = place.iter().find(|(id, _)| id.is_some()) else {
        return false;
    };
    (path.iter()).any(|(id, names)| id == base && names.starts_with(below))
}

/// DESKTOP-APP.md §7, question 5 (the owner: yes): the folders where the person's browsers keep their
/// sign-ins and history. `config`: Haecceity's config folder, whose parent is the person's
/// `XDG_CONFIG_HOME`. A folder that is not there yet counts when the one above it is: a missing row
/// also keeps commands from making what is above it, which here belongs to other programs (`~/snap`).
/// A cache counts only when it is there.
// shortcut: the browsers and places known here; one started with `--user-data-dir`, or a browser not
// listed, is not covered.
pub fn browsers_in(home: &Path, config: Option<&Path>, macos: bool) -> Vec<PathBuf> {
    // Under `Application Support` or the config folder, and under the same name in the caches.
    let (bases, names, caches): (Vec<PathBuf>, &[&str], PathBuf) = if macos {
        (
            vec![home.join("Library/Application Support")],
            &[
                "Google/Chrome",
                "Google/Chrome Beta",
                "Google/Chrome Dev",
                "Google/Chrome Canary",
                "Chromium",
                "Firefox",
                "BraveSoftware",
                "Microsoft Edge",
                "Microsoft Edge Beta",
                "Microsoft Edge Dev",
                "Microsoft Edge Canary",
                "Arc",
                "Dia",
                "Comet",
                "com.openai.atlas",
                "Vivaldi",
                "com.operasoftware.Opera",
                "com.operasoftware.OperaGX",
                "Naver/Whale",
                "Orion",
                "zen",
                "librewolf",
                "Waterfox",
                "TorBrowser-Data",
                "com.apple.Safari",
            ],
            home.join("Library/Caches"),
        )
    } else {
        let mut bases = vec![home.join(".config")];
        bases.extend(config.and_then(Path::parent).map(Path::to_owned));
        (
            bases,
            &[
                "google-chrome",
                "google-chrome-beta",
                "google-chrome-unstable",
                "chromium",
                "mozilla",
                "BraveSoftware",
                "microsoft-edge",
                "microsoft-edge-beta",
                "microsoft-edge-dev",
                "vivaldi",
                "opera",
                "naver-whale",
                "zen",
                "librewolf",
                "epiphany",
            ],
            home.join(".cache"),
        )
    };
    let own: &[&str] = if macos {
        &[
            "Library/Safari",
            "Library/Cookies",
            "Library/Containers/com.apple.Safari",
            // T131-006: Orion's cookies, sites' data and cache, where every WebKit program keeps them.
            "Library/HTTPStorages/com.kagi.kagimacOS",
            "Library/HTTPStorages/com.kagi.kagimacOS.binarycookies",
            "Library/WebKit/com.kagi.kagimacOS",
            "Library/Caches/com.kagi.kagimacOS",
        ]
    } else {
        &[
            ".mozilla",
            ".zen",
            ".librewolf",
            ".waterfox",
            ".local/share/epiphany",
            "snap/firefox",
            "snap/chromium",
            "snap/brave",
            "snap/opera",
            "snap/vivaldi",
            ".var/app/org.mozilla.firefox",
            ".var/app/com.google.Chrome",
            ".var/app/org.chromium.Chromium",
            ".var/app/com.brave.Browser",
            ".var/app/com.microsoft.Edge",
            ".var/app/com.vivaldi.Vivaldi",
            ".var/app/com.opera.Opera",
            ".var/app/io.gitlab.librewolf-community",
            ".var/app/app.zen_browser.zen",
            ".var/app/org.gnome.Epiphany",
        ]
    };
    let mut folders: Vec<PathBuf> = (bases.iter())
        .flat_map(|base| names.iter().map(move |name| base.join(name)))
        .chain(own.iter().map(|name| home.join(name)))
        .filter(|dir| dir.exists() || dir.parent().is_some_and(Path::is_dir))
        .chain((names.iter().map(|name| caches.join(name))).filter(|dir| dir.exists()))
        .collect();
    folders.sort();
    folders.dedup();
    folders
}

/// The machine's own name, as a person knows it: hostile text, shown through `visible()`.
pub fn machine() -> String {
    let name = nix::unistd::gethostname().unwrap_or_default();
    let name = hae_protocol::visible(&name.to_string_lossy());
    match name.strip_suffix(".local").unwrap_or(&name) {
        "" => "this machine".to_owned(),
        name => name.to_owned(),
    }
}

/// `path` as a page gets it: the home written `~`, the disk's own characters.
pub fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// The folder a chat with no folder has as its project, in the data folder.
pub const NO_PROJECT: &str = "no-project";

/// `dir` is the folder of [`make_no_project`] of this account.
pub fn is_no_project(dir: &Path) -> bool {
    crate::data_dir().is_some_and(|data| same_file(dir, &data.join(NO_PROJECT)))
}

/// SIDEBAR.md §3.1, R4: `<data>/no-project`, made for this account alone and empty but for an empty
/// `.git`, which ends the search for a repository there. Anything else in it would speak as a
/// project's, so it is refused. A `.DS_Store`, which Finder leaves where a person looks and nothing
/// here reads, is let be: it is hidden, so the person could not find what to move away.
pub fn make_no_project(data: &Path) -> Result<PathBuf, String> {
    let dir = data.join(NO_PROJECT);
    let shown = hae_protocol::visible(&dir.display().to_string());
    let failed = |e: std::io::Error| format!("{shown}: {e}");
    let not_empty = || {
        Err(format!(
            "{shown} is not empty: Haecceity keeps it empty for chats with no folder. Move what \
             is in it away."
        ))
    };
    let git = dir.join(".git");
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    // Neither through a link: what it leads to is not ours.
    for folder in [&dir, &git] {
        if folder.symlink_metadata().is_err() {
            make.create(folder).map_err(failed)?;
        }
        if !folder.symlink_metadata().map_err(failed)?.is_dir() {
            return not_empty();
        }
    }
    let private = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    std::fs::set_permissions(&dir, private).map_err(failed)?;
    if std::fs::read_dir(&git).map_err(failed)?.next().is_some() {
        return not_empty();
    }
    for entry in std::fs::read_dir(&dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let finder =
            entry.file_name() == ".DS_Store" && entry.file_type().map_err(failed)?.is_file();
        if entry.file_name() != ".git" && !finder {
            return not_empty();
        }
    }
    Ok(dir)
}

/// D8: projects whose engines run at once under one window program or one `hae serve`, beside the
/// engine of the chats with no folder.
pub const PROJECTS_AT_ONCE: usize = 4;
/// D7: an engine that has been idle this long is ended.
pub const SLEEPS_AFTER: Duration = Duration::from_secs(60);
/// One idle for less than this makes no room for another place: what it was just sent may be on its way.
const SETTLED: Duration = Duration::from_secs(1);
/// The id of the place with no folder, which never sleeps.
pub const HOME: &str = "-";

/// How an engine ended that its parent did not end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Stopped,
    /// [S109] It is of another version than its parent.
    Version,
}

/// What a parent does with a line for a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Carry {
    Send,
    /// Start its engine for it, and end this other place's first.
    Start {
        end: Option<String>,
    },
    /// Keep the line until [`Engines::gone`], then ask again: its engine is being ended, and two never
    /// have one chat.
    Wait,
    /// As many run as may, and none is idle.
    Full,
    /// Not sent: only the person's **Start again** starts it.
    Ended(Ended),
}

/// Which places have an engine, for the two programs that start them (SIDEBAR.md §2.2, R21): the window
/// and `hae serve`. It starts and ends nothing itself. The caller has judged the ids already.
#[derive(Debug, Default)]
pub struct Engines {
    running: HashMap<String, Running>,
    ended: HashMap<String, Ended>,
}

#[derive(Debug, Default)]
struct Running {
    /// Since when nothing lives in it and no line was carried to it.
    idle: Option<Instant>,
    /// Its parent is ending it.
    ending: bool,
}

impl Engines {
    /// A line for `place` came.
    pub fn line(&mut self, place: &str, now: Instant) -> Carry {
        if let Some(engine) = self.running.get_mut(place) {
            if engine.ending {
                return Carry::Wait;
            }
            engine.idle = engine.idle.map(|_| now);
            return Carry::Send;
        }
        match self.ended.get(place) {
            Some(how) => Carry::Ended(*how),
            None => self.make_room(place, now),
        }
    }

    /// The person's **Start again**.
    pub fn start(&mut self, place: &str, now: Instant) -> Carry {
        let ended = self.ended.remove(place);
        let carry = self.line(place, now);
        if let (Carry::Full, Some(how)) = (&carry, ended) {
            self.ended.insert(place.to_owned(), how);
        }
        carry
    }

    fn make_room(&mut self, place: &str, now: Instant) -> Carry {
        let mut end = None;
        let projects = || (self.running.iter()).filter(|(id, e)| *id != HOME && !e.ending);
        if place != HOME && projects().count() >= PROJECTS_AT_ONCE {
            let idle = projects()
                .filter_map(|(id, e)| Some((e.idle?, id)))
                .filter(|(since, _)| now.saturating_duration_since(*since) >= SETTLED)
                .min();
            let Some((_, id)) = idle else {
                return Carry::Full;
            };
            end = Some(id.clone());
        }
        if let Some(engine) = end.as_ref().and_then(|id| self.running.get_mut(id)) {
            engine.ending = true;
        }
        self.running.insert(place.to_owned(), Running::default());
        Carry::Start { end }
    }

    /// The engine of `place` said `idle` or `busy`.
    pub fn said(&mut self, place: &str, idle: bool, now: Instant) {
        if let Some(engine) = self.running.get_mut(place) {
            engine.idle = idle.then_some(now);
        }
    }

    /// The places whose engines the caller ends now: idle for [`SLEEPS_AFTER`].
    pub fn sleepy(&mut self, now: Instant) -> Vec<String> {
        let mut places = Vec::new();
        for (id, engine) in &mut self.running {
            let since = engine.idle.filter(|_| id != HOME && !engine.ending);
            if since.is_some_and(|t| now.saturating_duration_since(t) >= SLEEPS_AFTER) {
                engine.ending = true;
                places.push(id.clone());
            }
        }
        places
    }

    /// The caller ends the engine of `place` now, whatever it says of itself: it runs on a folder that is
    /// not its place's any more. False: none runs, or it is being ended.
    pub fn end(&mut self, place: &str) -> bool {
        let engine = self.running.get_mut(place).filter(|e| !e.ending);
        engine.map(|e| e.ending = true).is_some()
    }

    /// The process of `place` is gone. `true`: its parent ended it, so its next line starts it again.
    pub fn gone(&mut self, place: &str, how: Ended) -> bool {
        let asked = self.running.remove(place).is_some_and(|e| e.ending);
        if !asked {
            self.ended.insert(place.to_owned(), how);
        }
        asked
    }
}
