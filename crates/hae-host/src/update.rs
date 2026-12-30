//! The update notice and the one-act update (docs/design/UPDATE.md, package UP1). The only file that names the two
//! addresses of §2, and the only one that asks them.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use hae_config::keys::{date, now};
use hae_protocol::visible;
use reqwest::{Client, Method, StatusCode, header};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

/// The address of a release's page, before its version: the only redirect that is an answer (§2), and "What changed".
const RELEASE: &str = "https://github.com/rpribau/Haecceity/releases/tag/v";
const AGENT: &str = "Haecceity";
const DAY: u64 = 86_400;
/// A lock older than this is of a program that died: an installer has ten minutes.
const LOCK_AGE: Duration = Duration::from_secs(15 * 60);
const INSTALLER_MAY_TAKE: Duration = Duration::from_secs(10 * 60);
/// macOS checks a new program at its first start, for seconds.
const PROGRAM_MAY_TAKE: Duration = Duration::from_secs(60);
const STAMP_BYTES: u64 = 1024;
const LOCATION_BYTES: usize = 200;
const INSTALLER_BYTES: usize = 256 * 1024;
/// What is kept of the installer's words.
pub const LINES: usize = 20;
const LINE_CHARS: usize = 200;

/// §8, the first start.
pub const FIRST_START: &str = "Once a day Haecceity asks GitHub whether a new version is out. Nothing about you or your \
                           work is sent (GitHub sees your network address, as any site does), and nothing is installed \
                           unless you ask. Switch it off in Settings (`update.check`) or with `HAE_NO_UPDATE_CHECK=1`.";

/// Where the newest version and the installers are asked for.
#[derive(Debug, Clone)]
struct Addresses {
    /// The repository's page, without a last `/`.
    web: String,
    /// The repository's files, without a last `/`.
    raw: String,
    /// A test's loopback address.
    test: bool,
}

impl Addresses {
    /// U3 `[U23]`: `None` for a program built any other way than by the release workflow. A debug build has no real
    /// address at all, whatever its environment held when it was built: only a test's, and only on loopback.
    #[cfg(debug_assertions)]
    fn of_this_program() -> Option<Self> {
        Self::loopback(&std::env::var("HAE_UPDATE_TEST_BASE").ok()?)
    }

    #[cfg(not(debug_assertions))]
    fn of_this_program() -> Option<Self> {
        (option_env!("HAE_RELEASE") == Some("1")).then(|| Self {
            web: "https://github.com/rpribau/Haecceity".to_owned(),
            raw: "https://raw.githubusercontent.com/rpribau/Haecceity".to_owned(),
            test: false,
        })
    }

    /// `http://127.0.0.1:<port>` and nothing else.
    #[cfg(debug_assertions)]
    fn loopback(base: &str) -> Option<Self> {
        let port = base.strip_prefix("http://127.0.0.1:")?;
        let plain = port.bytes().all(|b| b.is_ascii_digit());
        (plain && port.parse::<u16>().is_ok_and(|p| p != 0)).then(|| Self {
            web: format!("{base}/rpribau/Haecceity"),
            raw: format!("{base}/rpribau/Haecceity"),
            test: true,
        })
    }
}

/// A published version: three numbers and nothing else (§4), so a pre-release is none `[U24]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Version([u64; 3]);

impl Version {
    fn read(text: &str) -> Option<Self> {
        if text.len() > 32 {
            return None;
        }
        let mut parts = text.split('.').map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            let plain = digits && (part == "0" || !part.starts_with('0'));
            plain.then(|| part.parse().ok()).flatten()
        });
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(numbers))
    }

    /// Whether this one is newer than `running`, which may be a pre-release: `0.3.2-dev` is below `0.3.2`.
    fn is_above(self, running: &str) -> bool {
        let release = running.split('+').next().unwrap_or_default();
        let (numbers, pre) = match release.split_once('-') {
            Some((numbers, _)) => (numbers, true),
            None => (release, false),
        };
        Self::read(numbers).is_some_and(|r| self > r || (self == r && pre))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// The page of a version this module read, for "What changed": built here, never taken from an answer (S6).
pub fn release_page(version: &str) -> Option<String> {
    Version::read(version).map(|v| format!("{RELEASE}{v}"))
}

/// `<state>/update.json` (§7.3). Hostile: where the isolation is off a command can write it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stamp {
    v: u32,
    /// The last attempt, or the start that said the first sentence: it spaces the requests.
    checked_at: u64,
    /// The last attempt; `None`: never asked.
    #[serde(default)]
    tried_at: Option<u64>,
    /// The last answer that was read `[U28]`.
    answered_at: Option<u64>,
    latest: Option<String>,
    told: bool,
}

/// Held while one program asks or installs; removed with it.
#[derive(Debug)]
struct Lock(PathBuf);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Why a person who asked got no update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Nothing is newer.
    UpToDate,
    /// `[U27]`: the program was already replaced under this process.
    Restart,
    /// Another program checks or installs.
    Running,
    /// The fixed reason (§8); never text of an answer.
    CouldNotCheck(&'static str),
    /// The installer of this version could not be fetched or started.
    NoInstaller(String),
}

const NO_ANSWER: &str = "no answer from GitHub";
const UNEXPECTED: &str = "GitHub answered something unexpected";
const TOO_MANY: &str = "too many requests from this network, try later";
const NO_STATE: &str = "Haecceity's own folder cannot be written";

/// The update of the running program; its folder of state holds the stamp and the lock.
#[derive(Debug, Clone)]
pub struct Updates {
    at: Addresses,
    state: PathBuf,
    running: String,
    off: Option<&'static str>,
}

impl Updates {
    /// `None`: this program is not a release (U3), so it asks nothing and is never replaced. `check` is the person's
    /// `update.check`.
    pub fn here(state: &Path, check: bool) -> Option<Self> {
        Some(Self {
            at: Addresses::of_this_program()?,
            state: state.to_owned(),
            running: env!("CARGO_PKG_VERSION").to_owned(),
            off: why_off(check, |name| std::env::var_os(name)),
        })
    }

    /// A test's: `running` as the running version, `base` as the only address, the check on.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn at(base: &str, state: &Path, running: &str) -> Option<Self> {
        Some(Self {
            at: Addresses::loopback(base)?,
            state: state.to_owned(),
            running: running.to_owned(),
            off: None,
        })
    }

    pub fn running(&self) -> &str {
        &self.running
    }

    /// Whether the check is switched off, by the setting or by a variable.
    pub fn is_off(&self) -> bool {
        self.off.is_some()
    }

    /// The newer version the stamp knows; `None` too while the check is off. Asks nothing.
    pub fn known(&self) -> Option<String> {
        if self.off.is_some() {
            return None;
        }
        self.newer(&self.stamp()?)
    }

    /// U4: whether this is the start that says the first sentence ([`FIRST_START`]); it is marked as said, and the
    /// first request is a day away.
    pub fn tell(&self) -> bool {
        if self.off.is_some() {
            return false;
        }
        let stamp = self.stamp().unwrap_or_default();
        !stamp.told
            && self.write(&Stamp {
                checked_at: now(),
                told: true,
                ..stamp
            })
    }

    /// What a terminal says at its start (§8).
    pub fn start_lines(&self) -> Vec<String> {
        let first = self.tell().then(|| FIRST_START.to_owned());
        let known = self.known().map(|v| self.out(&v));
        first.into_iter().chain(known).collect()
    }

    /// The one line about a newer version, in a terminal.
    pub fn out(&self, version: &str) -> String {
        format!(
            "Haecceity {version} is out (you have {}). To update: hae update",
            self.running
        )
    }

    /// The row of `hae doctor`.
    pub fn doctor(&self) -> String {
        if let Some(why) = self.off {
            return format!("off ({why})");
        }
        let stamp = self.stamp().unwrap_or_default();
        if let Some(version) = self.newer(&stamp) {
            return format!("{version} is out: run hae update");
        }
        match (stamp.tried_at, stamp.answered_at) {
            (None, _) => "not checked yet".to_owned(),
            (Some(tried), Some(answered)) if answered >= tried => {
                format!(
                    "{} is the newest version (checked {})",
                    self.running,
                    date(answered)
                )
            }
            (Some(tried), _) => format!("could not check (last tried {})", date(tried)),
        }
    }

    /// The question of §3, for a person's front end once it runs: at most one in 24 hours for the account. What it
    /// finds is shown at the next start; an error is silence.
    pub async fn check_daily(&self) {
        if self.off.is_some() || !self.due() {
            return;
        }
        let Ok(_lock) = self.lock() else { return };
        // Another start may have asked before this one had the lock.
        if self.due()
            && let Err(why) = self.ask().await
        {
            tracing::debug!(?why, "no answer about a newer version");
        }
    }

    /// `hae update --check`: the person asks. `None`: nothing is newer.
    pub async fn check_now(&self) -> Result<Option<String>, Refused> {
        let _lock = self.lock()?;
        let latest = self.ask().await?;
        Ok(latest.is_above(&self.running).then(|| latest.to_string()))
    }

    /// Steps 2 to 5 of §5.1: the installer of the newest release runs when this returns. Only on a person's act (S1).
    pub async fn install(&self) -> Result<Installing, Refused> {
        // On Linux the path of a replaced program ends in ` (deleted)`, which is no file.
        let program = this_program().ok_or(Refused::Restart)?;
        if version_of(&program, "hae").await.as_deref() != Some(&self.running) {
            return Err(Refused::Restart);
        }
        let folder = program.parent().ok_or(Refused::Restart)?.to_owned();
        let lock = self.lock()?;
        let latest = self.ask().await?;
        // T140-002: nothing newer, but the desktop app was left behind by an update that stopped between its two
        // programs: this version's own installer finishes it.
        let (version, behind) = if latest.is_above(&self.running) {
            (latest.to_string(), None)
        } else {
            let behind = older_app(&program, &self.running).await;
            (self.running.clone(), Some(behind.ok_or(Refused::UpToDate)?))
        };
        let no_installer = || Refused::NoInstaller(version.clone());
        let script = self.installer(&version).await.ok_or_else(no_installer)?;
        let mut command = tokio::process::Command::new("/bin/sh");
        command
            .arg("-s")
            .current_dir("/")
            .env_clear()
            .envs(self.environment(&version, &folder))
            .process_group(0);
        let (child, tree, lines) = start(command, script).map_err(|_| no_installer())?;
        Ok(Installing {
            behind,
            running: self.running.clone(),
            version,
            folder,
            child,
            tree,
            lines,
            _lock: lock,
        })
    }

    /// T140-002: the version of the desktop app beside this `hae` (or in the bundle that starts it) when it is not
    /// this one. Starts the app's program, so it is for a person's question.
    pub async fn app_behind(&self) -> Option<String> {
        older_app(&this_program()?, &self.running).await
    }

    /// The install line, pinned to the running version (T140-002).
    pub fn install_line(&self) -> String {
        format!(
            "curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh \
             | HAE_VERSION={} sh",
            self.running
        )
    }

    /// §5.1 step 5, S4 `[U22]`: all the installer gets.
    fn environment(&self, version: &str, folder: &Path) -> Vec<(&'static str, OsString)> {
        let mut env = Vec::new();
        for name in [
            "HOME",
            "XDG_DATA_HOME",
            "TMPDIR",
            "https_proxy",
            "HTTPS_PROXY",
            "all_proxy",
            "ALL_PROXY",
            "no_proxy",
            "NO_PROXY",
        ] {
            env.extend(std::env::var_os(name).map(|value| (name, value)));
        }
        // T140-001: never the install folder, nor any other a command of the agent can write.
        let mut path = OsString::from("/usr/bin:/bin:/usr/sbin:/sbin");
        if self.at.test {
            // The stand-in `curl` of a test.
            path = std::env::var_os("PATH").unwrap_or_default();
        }
        env.push(("PATH", path));
        env.push(("LC_ALL", "C".into()));
        env.push(("HAE_VERSION", version.into()));
        env.push(("HAE_INSTALL_DIR", folder.into()));
        if folder.join("hae-app").symlink_metadata().is_err() {
            env.push(("HAE_NO_APP", "1".into()));
        }
        env
    }

    fn newer(&self, stamp: &Stamp) -> Option<String> {
        let latest = Version::read(stamp.latest.as_deref()?)?;
        latest.is_above(&self.running).then(|| latest.to_string())
    }

    /// More than a day after the last attempt of a person who was told; a time that is more than a day ahead of the
    /// clock counts as old.
    fn due(&self) -> bool {
        self.stamp()
            .is_some_and(|s| s.told && now().abs_diff(s.checked_at) > DAY)
    }

    fn file(&self) -> PathBuf {
        self.state.join("update.json")
    }

    /// The stamp, read strictly: anything else than what [`Self::write`] writes is no stamp.
    fn stamp(&self) -> Option<Stamp> {
        use hae_config::opened::{open_regular, read_at_most};
        let path = self.file();
        if path.is_symlink() {
            return None;
        }
        let (file, _) = open_regular(&path).ok()?;
        let bytes = read_at_most(&file, STAMP_BYTES + 1).ok()?;
        if bytes.len() as u64 > STAMP_BYTES {
            return None;
        }
        let stamp: Stamp = serde_json::from_slice(&bytes).ok()?;
        let strict = (stamp.latest.as_deref()).is_none_or(|v| Version::read(v).is_some());
        (stamp.v == 1 && strict).then_some(stamp)
    }

    /// `false`: not written, so nothing may count on it.
    fn write(&self, stamp: &Stamp) -> bool {
        let next = (self.state).join(format!(".update.json.{}.tmp", std::process::id()));
        let written = || {
            std::fs::create_dir_all(&self.state)?;
            let _ = std::fs::remove_file(&next);
            let text = serde_json::to_string(&Stamp {
                v: 1,
                ..stamp.clone()
            })?;
            std::fs::File::create_new(&next)?.write_all(text.as_bytes())?;
            std::fs::rename(&next, self.file())
        };
        let written = written();
        if written.is_err() {
            let _ = std::fs::remove_file(&next);
        }
        written.is_ok()
    }

    /// The lock holds its program's process number. It is no lock once that process is gone, or once it is older than
    /// [`LOCK_AGE`] (a number can be given again, and a lock of an older `hae` holds none).
    fn lock(&self) -> Result<Lock, Refused> {
        use hae_config::opened::{open_regular, read_at_most};
        let path = self.state.join("update.lock");
        let old = path.symlink_metadata().and_then(|m| m.modified());
        let aged = old.is_ok_and(|at| match SystemTime::now().duration_since(at) {
            Ok(age) => age > LOCK_AGE,
            Err(ahead) => ahead.duration() > LOCK_AGE,
        });
        let dead = || {
            let bytes = read_at_most(&open_regular(&path).ok()?.0, 16).ok()?;
            let pid = std::str::from_utf8(&bytes).ok()?.parse().ok()?;
            Some(!hae_config::tree::alive(pid))
        };
        if aged || dead() == Some(true) {
            let _ = std::fs::remove_file(&path);
        }
        let made =
            std::fs::create_dir_all(&self.state).and_then(|()| std::fs::File::create_new(&path));
        match made {
            Ok(mut file) => {
                let lock = Lock(path);
                // Not written: the lock still holds, by its age.
                let _ = write!(file, "{}", std::process::id());
                Ok(lock)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Refused::Running),
            Err(_) => Err(Refused::CouldNotCheck(NO_STATE)),
        }
    }

    /// One question, by whoever holds the lock. The attempt is written before it, so a failed one counts too.
    async fn ask(&self) -> Result<Version, Refused> {
        let mut stamp = self.stamp().unwrap_or_default();
        stamp.checked_at = now();
        stamp.tried_at = Some(stamp.checked_at);
        if !self.write(&stamp) {
            return Err(Refused::CouldNotCheck(NO_STATE));
        }
        let latest = self.latest().await.map_err(Refused::CouldNotCheck)?;
        // Never before the attempt, also when the clock was set back meanwhile.
        stamp.answered_at = stamp.tried_at.max(Some(now()));
        stamp.latest = Some(latest.to_string());
        self.write(&stamp);
        Ok(latest)
    }

    fn client(&self, may_take: Duration) -> Option<Client> {
        let builder = Client::builder()
            .user_agent(AGENT)
            .redirect(reqwest::redirect::Policy::none())
            .https_only(!self.at.test)
            .connect_timeout(Duration::from_secs(5))
            .timeout(may_take);
        let builder = hae_provider::direct_if_local(builder, &self.at.web);
        hae_provider::build_client_for_an_update(builder).ok()
    }

    /// §2: the newest release, from one header of one answer. Everything else is a fixed reason (§4).
    async fn latest(&self) -> Result<Version, &'static str> {
        let client = self.client(Duration::from_secs(10)).ok_or(NO_ANSWER)?;
        let request = client.request(Method::HEAD, format!("{}/releases/latest", self.at.web));
        let answer = request.send().await.map_err(|_| NO_ANSWER)?;
        let status = answer.status();
        if matches!(
            status,
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
        ) {
            return Err(TOO_MANY);
        }
        let to = (answer.headers().get(header::LOCATION))
            .filter(|to| status.is_redirection() && to.len() <= LOCATION_BYTES)
            .and_then(|to| to.to_str().ok()?.strip_prefix(RELEASE));
        to.and_then(Version::read).ok_or(UNEXPECTED)
    }

    /// U8 `[U25]`: the installer of that release, in memory only.
    /// `version` is a [`Version`] that was read, or this program's own.
    async fn installer(&self, version: &str) -> Option<Vec<u8>> {
        let client = self.client(Duration::from_secs(30))?;
        // `[U31]`: the tag's full name, so a branch named like it is never read.
        let url = format!("{}/refs/tags/v{version}/install.sh", self.at.raw);
        let mut answer = client.get(url).send().await.ok()?;
        if answer.status() != StatusCode::OK {
            return None;
        }
        let mut script = Vec::new();
        while let Some(piece) = answer.chunk().await.ok()? {
            script.extend_from_slice(&piece);
            if script.len() > INSTALLER_BYTES {
                return None;
            }
        }
        Some(script)
    }
}

/// Lines 2 and 3 of §3: why this process asks nothing, in the words of `hae doctor`.
fn why_off(check: bool, var: impl Fn(&str) -> Option<OsString>) -> Option<&'static str> {
    let set = |name: &str| var(name).is_some_and(|v| !v.is_empty());
    if var(hae_config::UNDER_SESSION).is_some() {
        Some("a Haecceity session started this command")
    } else if !check {
        Some("update.check")
    } else if set("HAE_NO_UPDATE_CHECK") {
        Some("HAE_NO_UPDATE_CHECK")
    } else {
        set("CI").then_some("CI")
    }
}

/// The real file of the running program.
fn this_program() -> Option<PathBuf> {
    std::env::current_exe().and_then(|p| p.canonicalize()).ok()
}

/// The version of a desktop app of `program` that answers another one than `running`: the program beside it, and on
/// macOS the one in `~/Applications/Haecceity.app`, when that app starts this `program`. An app that does not answer is
/// not counted: nothing says an installer would help it.
async fn older_app(program: &Path, running: &str) -> Option<String> {
    let mut apps = vec![program.with_file_name("hae-app")];
    if cfg!(target_os = "macos")
        && let Some(home) = std::env::home_dir()
    {
        let contents = home.join("Applications/Haecceity.app/Contents");
        let engine = hae_config::opened::read_no_link(&contents.join("Resources/engine-path"));
        let starts = engine.ok().and_then(|bytes| {
            let path = PathBuf::from(OsString::from_vec(bytes.trim_ascii_end().to_vec()));
            path.canonicalize().ok()
        });
        if starts.as_deref() == Some(program) {
            apps.push(contents.join("MacOS/hae-app"));
        }
    }
    for app in apps {
        if app.is_file()
            && let Some(version) = version_of(&app, "hae-app").await
            && version != running
        {
            return Some(visible(&version).chars().take(32).collect());
        }
    }
    None
}

/// The version `<program> --version` answers, when its first line is exactly `<name> <version>` `[U30]`.
async fn version_of(program: &Path, name: &str) -> Option<String> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .current_dir("/")
        .env_clear()
        .envs(std::env::var_os("HOME").map(|home| ("HOME", home)))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(PROGRAM_MAY_TAKE, command.output());
    let output = output.await.ok()?.ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let first = text.lines().next()?;
    let version = first.strip_prefix(name)?.strip_prefix(' ')?;
    Some(version.to_owned())
}

type Lines = tokio::sync::mpsc::UnboundedReceiver<String>;

/// Starts `command` with `script` as its input; both its outputs are one pipe, read line by line.
fn start(
    mut command: tokio::process::Command,
    script: Vec<u8>,
) -> std::io::Result<(tokio::process::Child, hae_config::tree::Running, Lines)> {
    let (reader, writer) = std::io::pipe()?;
    command
        .stdin(Stdio::piped())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    let mut child = command.spawn()?;
    let tree = hae_config::tree::Running::new(child.id());
    // Our copies of the pipe's other end go with it.
    drop(command);
    if let Some(mut stdin) = child.stdin.take() {
        tokio::spawn(async move {
            // A script that ended early closes it: its own end says why.
            let _ = stdin.write_all(&script).await;
        });
    }
    let (say, lines) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(reader);
        let mut line = Vec::new();
        while let Ok(1..) = (&mut reader).take(4096).read_until(b'\n', &mut line) {
            let text = String::from_utf8_lossy(&line);
            let shown: String = (visible(text.trim_end()).chars())
                .take(LINE_CHARS)
                .collect();
            if say.send(shown).is_err() {
                return;
            }
            line.clear();
        }
    });
    Ok((child, tree, lines))
}

/// An installer that runs. Dropped before its end (the program is quitting), it is stopped, and its own trap cleans up.
#[derive(Debug)]
pub struct Installing {
    /// T140-002: the old desktop app this run finishes; `None`: an update to a newer version.
    behind: Option<String>,
    running: String,
    version: String,
    folder: PathBuf,
    child: tokio::process::Child,
    tree: hae_config::tree::Running,
    lines: Lines,
    _lock: Lock,
}

/// How an update ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// The new program is in its place and answers its version.
    pub ok: bool,
    pub version: String,
    /// The installer's last words, at most [`LINES`], safe to show.
    pub lines: Vec<String>,
}

impl Installing {
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The version of the desktop app left behind, when this run only finishes it.
    pub fn finishes(&self) -> Option<&str> {
        self.behind.as_deref()
    }

    /// Waits for the installer, giving each line to `say` as it comes, then step 6 of §5.1.
    pub async fn finish(mut self, mut say: impl FnMut(&str)) -> Ended {
        let mut last = VecDeque::new();
        let folder = self.folder.display().to_string();
        let mut heard = |line: String| {
            // T140-001: the installer's `PATH` has no install folder, so it says this at every update.
            if line.starts_with(&format!("hae-install: {folder} is not on your PATH."))
                || (line.starts_with("  export ") && line.contains(&folder))
            {
                return;
            }
            say(&line);
            if last.len() == LINES {
                last.pop_front();
            }
            last.push_back(line);
        };
        let wait = async {
            loop {
                tokio::select! {
                    biased;
                    Some(line) = self.lines.recv() => heard(line),
                    ended = self.child.wait() => return ended,
                }
            }
        };
        if tokio::time::timeout(INSTALLER_MAY_TAKE, wait).await.is_ok() {
            // Whatever it left behind is stopped too.
            if let Some(tree) = self.tree.ended() {
                hae_config::tree::stop_detached(tree);
            }
        } else if let Some(stopping) = self.tree.stop() {
            let _ = tokio::task::spawn_blocking(move || stopping.join()).await;
        }
        // Its last lines, which may come after its end.
        while let Ok(Some(line)) =
            tokio::time::timeout(Duration::from_secs(1), self.lines.recv()).await
        {
            heard(line);
        }
        // Not its exit code: it says 0 when only the desktop app could not be written, and the program is the proof.
        let program = self.folder.join("hae");
        let proof = version_of(&program, "hae").await;
        // T140-002: a run that only finishes the desktop app is proven by the app.
        let left = self.behind.is_some() && older_app(&program, &self.running).await.is_some();
        Ended {
            ok: proof.as_ref() == Some(&self.version) && !left,
            version: self.version,
            lines: last.into(),
        }
    }
}

/// The last line of `hae --version`, for a person (§8): from the stamp. `check` is asked only when there is a line.
pub fn version_line(state: &Path, check: impl FnOnce() -> bool) -> Option<String> {
    let version = Updates::here(state, true)?.known()?;
    check().then(|| format!("update: {version} is out. Run `hae update`."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_strictly() {
        for good in ["0.0.0", "0.3.3", "10.20.30", "18446744073709551615.0.0"] {
            assert_eq!(Version::read(good).unwrap().to_string(), good);
        }
        for bad in [
            "",
            "0.3",
            "0.3.3.1",
            "v0.3.3",
            "0.3.3-prerelease-1",
            "0.3.3+1",
            "0.03.3",
            "00.3.3",
            "0..3",
            ".3.3",
            "0.3.",
            " 0.3.3",
            "0.3.3\n",
            "0.3.3/../../x",
            "0.3.+3",
            "0.3.٣",
            "0.3.x",
            "0.3.$(id)",
            "18446744073709551616.0.0",
            "111111111111.111111111111.1111111",
            "\u{1b}[2J0.3.3",
        ] {
            assert_eq!(Version::read(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_prerelease_is_told_of_the_stable_release_above_it() {
        let above = |latest: &str, running: &str| Version::read(latest).unwrap().is_above(running);
        for running in [
            "0.3.2-prerelease-1",
            "0.3.2-prerelease-10",
            "0.3.2-dev",
            "0.3.2-rc+7",
            "0.3.1",
        ] {
            assert!(above("0.3.2", running), "{running}");
            assert!(!above("0.3.0", running), "{running}");
        }
        assert!(!above("0.3.1", "0.3.2-prerelease-1"));
        // The same one, an older one, and numbers that are no text.
        for (latest, running) in [
            ("0.3.2", "0.3.2"),
            ("0.3.2", "0.3.2+build"),
            ("0.3.9", "0.3.10"),
            ("9.9.9", "x"),
        ] {
            assert!(!above(latest, running), "{latest} {running}");
        }
        assert!(above("0.3.10", "0.3.9"));
    }

    #[test]
    fn the_check_is_off_by_setting_by_variable_and_in_ci() {
        let off = |check, vars: &[(&str, &str)]| {
            why_off(check, |name| {
                vars.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| (*v).into())
            })
        };
        assert_eq!(off(true, &[]), None);
        assert_eq!(off(true, &[("CI", ""), ("HAE_NO_UPDATE_CHECK", "")]), None);
        assert_eq!(off(false, &[]), Some("update.check"));
        for value in ["1", "0", "false"] {
            assert_eq!(
                off(true, &[("HAE_NO_UPDATE_CHECK", value)]),
                Some("HAE_NO_UPDATE_CHECK")
            );
        }
        assert_eq!(off(true, &[("CI", "true")]), Some("CI"));
        assert!(off(true, &[(hae_config::UNDER_SESSION, "")]).is_some());
    }

    /// S4 `[U22]`: exactly the list of §5.1, with a release's `PATH`. What the installer then sees is in the test of the
    /// same name in `crates/hae/tests/update.rs`.
    #[test]
    fn the_installer_gets_only_the_listed_environment() {
        let updates = Updates {
            at: Addresses {
                web: String::new(),
                raw: String::new(),
                test: false,
            },
            state: PathBuf::new(),
            running: "0.3.2".to_owned(),
            off: None,
        };
        let env = |folder: &Path| -> std::collections::BTreeMap<_, _> {
            updates.environment("0.3.3", folder).into_iter().collect()
        };
        let dir = tempfile::tempdir().unwrap();
        let with = env(dir.path());
        let from_ours = [
            "HOME",
            "XDG_DATA_HOME",
            "TMPDIR",
            "https_proxy",
            "HTTPS_PROXY",
            "all_proxy",
            "ALL_PROXY",
            "no_proxy",
            "NO_PROXY",
        ];
        for (name, value) in &with {
            let want: OsString = match *name {
                "PATH" => "/usr/bin:/bin:/usr/sbin:/sbin".into(),
                "LC_ALL" => "C".into(),
                "HAE_VERSION" => "0.3.3".into(),
                "HAE_INSTALL_DIR" => dir.path().into(),
                "HAE_NO_APP" => "1".into(),
                name => {
                    assert!(from_ours.contains(&name), "{name}");
                    std::env::var_os(name).unwrap()
                }
            };
            assert_eq!(*value, want, "{name}");
        }
        assert!(with.contains_key("HOME") && with.contains_key("HAE_NO_APP"));
        std::fs::write(dir.path().join("hae-app"), "").unwrap();
        assert!(!env(dir.path()).contains_key("HAE_NO_APP"));
    }

    /// T140-001 (test-UP3): `[U22]` keeps every folder a command of the agent can write off the installer's `PATH`, so
    /// that no program a command left runs as the person. Each folder on it must be a system folder or a `no_write` row
    /// of the model's policy. The install folder, last, is neither: only `hae`, `hae-app` and `.hae-install` in it are
    /// rows, so a tool `install.sh` finds in none of the four folders before it is a file of the agent's.
    #[test]
    fn t140_001_no_folder_of_the_installers_path_is_one_a_command_can_write() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let folder = home.join(".local/bin");
        std::fs::create_dir_all(&folder).unwrap();
        let (model, _) = hae_core::isolation::policies(
            &home.join(".local/share/hae"),
            &home.join(".local/state/hae"),
            &home.join(".config/hae"),
            Some(&home),
        );
        let updates = Updates {
            at: Addresses {
                web: String::new(),
                raw: String::new(),
                test: false,
            },
            state: PathBuf::new(),
            running: "0.3.2".to_owned(),
            off: None,
        };
        let env: std::collections::BTreeMap<_, _> =
            updates.environment("0.3.3", &folder).into_iter().collect();
        for entry in env["PATH"].to_str().unwrap().split(':') {
            let system = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].contains(&entry);
            let closed = (model.no_write.iter()).any(|row| Path::new(entry).starts_with(row));
            assert!(
                system || closed,
                "{entry} is on the installer's PATH, and a command of the agent can write it"
            );
        }
    }

    #[test]
    fn the_page_of_a_release_is_built_from_a_checked_version() {
        assert_eq!(release_page("0.3.3"), Some(format!("{RELEASE}0.3.3")));
        assert_eq!(release_page("0.3.3/../../evil"), None);
    }
}
