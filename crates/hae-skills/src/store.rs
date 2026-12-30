//! The store `<data_dir>/skills-hub/`: one folder per installed skill, `lock.json` (provenance
//! of each, in the Hermes lock shape), `audit.log` (one line per action, append only) and
//! `.quarantine/` (where a fetched skill is written and checked before it moves in).
//!
//! Fail closed: nothing here makes a skill loadable. The loader skips this folder
//! (`hae-config/src/skills.rs`); approval is the trust package TR4's.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::bundle::{self, Bundle};
use crate::fetch::Fetched;
use crate::source::Parsed;

pub const STORE_DIR: &str = "skills-hub";
const LOCK: &str = "lock.json";
const AUDIT: &str = "audit.log";
const QUARANTINE: &str = ".quarantine";
/// What `list` and `inspect` say about every installed skill: a trust item (TR4), approved on the
/// `/trust` (or `/skills`) screen for its content; `hae trust list` shows remembered ones.
pub const STATUS: &str = "installed: approve it with /trust";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Lock {
    pub version: u32,
    pub installed: BTreeMap<String, LockEntry>,
}

/// Provenance of one installed skill (TR4 hashes `source`, `content_hash`, `trust_level`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockEntry {
    pub name: String,
    /// `local`, `github`, `url`, `official`, `skills-sh`.
    pub source: String,
    /// As typed; `check` and `update` parse it again.
    pub identifier: String,
    /// `github:owner/repo@<commit>/path`, the URL, or the canonical local path.
    pub resolved: String,
    pub commit: Option<String>,
    /// `official`, `community` or `local`.
    pub trust_level: String,
    /// The scanner's verdict at install or update (`clean`, `info`, `warn`, `dangerous`; SK6);
    /// `not scanned` in a lock written before SK6. A record, never an approval.
    pub scan_verdict: String,
    /// `sha256:<64 hex>` over the kept files ([`Bundle::content_hash`]).
    pub content_hash: String,
    /// Relative to the store.
    pub install_path: String,
    pub files: Vec<FileRecord>,
    pub skipped: Vec<String>,
    pub license: Option<String>,
    pub installed_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// Marked executable at the source (never applied on disk).
    pub executable: bool,
    /// `python`, `shell`, … for a file that can run.
    pub language: Option<String>,
}

pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            root: data_dir.join(STORE_DIR),
        }
    }

    pub fn lock(&self) -> Result<Lock> {
        let path = self.root.join(LOCK);
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| {
                format!(
                    "{} is not a valid lock file; fix or remove it",
                    path.display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Lock {
                version: 1,
                installed: BTreeMap::new(),
            }),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    fn save(&self, lock: &Lock) -> Result<()> {
        let tmp = self.root.join(format!("{LOCK}.tmp"));
        std::fs::write(&tmp, serde_json::to_vec_pretty(lock)?)?;
        std::fs::rename(&tmp, self.root.join(LOCK))?;
        Ok(())
    }

    fn audit(&self, action: &str, entry: &LockEntry) -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join(AUDIT))?;
        writeln!(
            file,
            "{} {action} {} {}:{} {} {}",
            now(),
            entry.name,
            entry.source,
            entry.trust_level,
            entry.scan_verdict.replace(' ', "-"),
            entry.content_hash
        )?;
        Ok(())
    }

    fn ensure_root(&self) -> Result<()> {
        std::fs::create_dir_all(self.root.join(QUARANTINE))
            .with_context(|| format!("cannot create {}", self.root.display()))
    }

    /// Writes `bundle` under a fresh quarantine folder and runs the real loader on it. Returns
    /// the folder and the skill's name; the caller moves or deletes it.
    fn stage(&self, bundle: &Bundle, default_name: &str) -> Result<(Quarantine, String)> {
        self.ensure_root()?;
        let unique = format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let outer = self.root.join(QUARANTINE).join(unique);
        std::fs::create_dir(&outer)?;
        let quarantine = Quarantine(outer.clone());
        let fallback = if hae_config_name(default_name) {
            default_name
        } else {
            "skill"
        };
        let dir = outer.join(fallback);
        std::fs::create_dir(&dir)?;
        for file in &bundle.files {
            // Paths passed `check_path`: relative, no `..`, no links exist in a fresh folder.
            let target = dir.join(&file.path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?
                .write_all(&file.bytes)?;
        }
        let (skill, warnings) = hae_config::read_skill_dir(&dir);
        let Some(skill) = skill else {
            let shown = dir.display().to_string();
            let why: Vec<String> = warnings
                .iter()
                .map(|w| w.replace(&shown, "skill"))
                .collect();
            bail!("the skill does not load: {}", why.join("; "));
        };
        Ok((quarantine, skill.name))
    }

    /// The name [`Store::install`] would give `fetched`, after the same checks of the loader;
    /// nothing is kept (the page shows its plan with it).
    pub fn name_of(&self, parsed: &Parsed, fetched: &Fetched) -> Result<String> {
        Ok(self.stage(&fetched.bundle, &parsed.default_name())?.1)
    }

    /// Installs a fetched skill, recording `scan_verdict`. Refuses a name already installed or a
    /// folder in the way.
    pub fn install(
        &self,
        parsed: &Parsed,
        fetched: &Fetched,
        scan_verdict: &str,
    ) -> Result<LockEntry> {
        let (quarantine, name) = self.stage(&fetched.bundle, &parsed.default_name())?;
        let mut lock = self.lock()?;
        if lock.installed.contains_key(&name) {
            bail!(
                "{name} is already installed; use `hae skills update {name}` or uninstall it first"
            );
        }
        let target = self.root.join(&name);
        if std::fs::symlink_metadata(&target).is_ok() {
            bail!(
                "{} exists but is not in the lock; remove it first",
                target.display()
            );
        }
        let staged = quarantine.0.join(staged_name(&quarantine.0)?);
        std::fs::rename(&staged, &target)?;
        let now = now();
        let mut entry = entry(&name, parsed, fetched, now.clone(), now);
        entry.scan_verdict = scan_verdict.to_owned();
        lock.installed.insert(name, entry.clone());
        self.save(&lock)?;
        self.audit("INSTALL", &entry)?;
        Ok(entry)
    }

    /// Replaces an installed skill with `fetched`; the old folder is removed only after the new
    /// one is in place and the lock is written.
    pub fn replace(
        &self,
        old: &LockEntry,
        parsed: &Parsed,
        fetched: &Fetched,
        scan_verdict: &str,
    ) -> Result<LockEntry> {
        let (quarantine, name) = self.stage(&fetched.bundle, &parsed.default_name())?;
        if name != old.name {
            bail!("the new version is named {name}, not {}; refused", old.name);
        }
        let target = self.installed_dir(old)?;
        let retired = quarantine.0.join(".old");
        let staged = quarantine.0.join(staged_name(&quarantine.0)?);
        std::fs::rename(&target, &retired)?;
        if let Err(e) = std::fs::rename(&staged, &target) {
            let _ = std::fs::rename(&retired, &target);
            return Err(e.into());
        }
        let mut entry = entry(&name, parsed, fetched, old.installed_at.clone(), now());
        entry.scan_verdict = scan_verdict.to_owned();
        let mut lock = self.lock()?;
        lock.installed.insert(name, entry.clone());
        self.save(&lock)?;
        self.audit("UPDATE", &entry)?;
        Ok(entry)
    }

    pub fn uninstall(&self, name: &str) -> Result<LockEntry> {
        let mut lock = self.lock()?;
        let entry = lock
            .installed
            .remove(name)
            .with_context(|| format!("{name} is not installed"))?;
        let dir = self.installed_dir(&entry)?;
        std::fs::remove_dir_all(&dir)?;
        self.save(&lock)?;
        self.audit("UNINSTALL", &entry)?;
        Ok(entry)
    }

    /// The folder of an entry, refused unless it is a real folder directly in the store.
    pub fn installed_dir(&self, entry: &LockEntry) -> Result<PathBuf> {
        let rel = Path::new(&entry.install_path);
        let simple = rel.components().count() == 1
            && matches!(
                rel.components().next(),
                Some(std::path::Component::Normal(_))
            );
        let dir = self.root.join(rel);
        let real_dir = std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
        if !simple || !real_dir {
            bail!("{}: not a folder in the store; refused", dir.display());
        }
        Ok(dir)
    }

    /// The installed files again, through the same rules (`None` when they no longer pass).
    pub fn local_hash(&self, entry: &LockEntry) -> Result<String> {
        Ok(bundle::read_dir(&self.installed_dir(entry)?)?.content_hash())
    }
}

/// The one folder a quarantine holds besides `.old`.
fn staged_name(outer: &Path) -> Result<std::ffi::OsString> {
    std::fs::read_dir(outer)?
        .flatten()
        .map(|e| e.file_name())
        .find(|n| n != ".old")
        .context("the quarantine folder is empty")
}

fn hae_config_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.split('-').all(|part| {
            !part.is_empty() && part.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9'))
        })
}

fn entry(
    name: &str,
    parsed: &Parsed,
    fetched: &Fetched,
    installed: String,
    updated: String,
) -> LockEntry {
    let license = fetched
        .bundle
        .files
        .iter()
        .find(|f| f.path == "SKILL.md")
        .and_then(|f| {
            let text = String::from_utf8_lossy(&f.bytes);
            let (front, _) = hae_config::frontmatter::parse(&text).ok()?;
            front.get("license")?.as_str().map(str::to_owned)
        });
    LockEntry {
        name: name.to_owned(),
        source: parsed.kind.to_owned(),
        identifier: parsed.identifier.clone(),
        resolved: fetched.resolved.clone(),
        commit: fetched.commit.clone(),
        trust_level: parsed.trust_level().to_owned(),
        scan_verdict: "not scanned".to_owned(),
        content_hash: fetched.bundle.content_hash(),
        install_path: name.to_owned(),
        files: records(&fetched.bundle),
        skipped: {
            let mut skipped = fetched.bundle.skipped.clone();
            skipped.sort();
            skipped
        },
        license,
        installed_at: installed,
        updated_at: updated,
    }
}

pub fn records(bundle: &Bundle) -> Vec<FileRecord> {
    let mut files: Vec<FileRecord> = bundle
        .files
        .iter()
        .map(|f| FileRecord {
            path: f.path.clone(),
            size: f.bytes.len() as u64,
            sha256: bundle::sha256(&f.bytes),
            executable: f.executable,
            language: bundle::language(f).map(str::to_owned),
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

/// Removes its folder when dropped (after a move, only what is left).
struct Quarantine(PathBuf);

impl Drop for Quarantine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Now (UTC) as `YYYY-MM-DDTHH:MM:SSZ` (Hinnant's civil-from-days).
pub fn now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let rest = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}
