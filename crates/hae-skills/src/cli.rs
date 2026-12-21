//! `hae skills …`. Every network access is one of these commands, typed by the user.
//! No command approves a skill: an installed skill stays `installed: approve it with /trust` and is not
//! offered to the model (the trust package TR4 adds approval).

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Subcommand;

use crate::fetch::{Fetched, Fetcher};
use crate::scan::{self, Scan};
use crate::source::{self, Parsed};
use crate::store::{self, LockEntry, Store};

#[derive(Debug, Subcommand)]
pub enum SkillsCommand {
    /// Fetch a skill into the store (quarantined, checked, recorded in the lock). It is NOT
    /// offered to the model: installed skills wait for approval.
    /// The skill is scanned first; a dangerous finding refuses the install.
    Install {
        /// `official/<category>/<name>`, `skills-sh/<owner>/<repo>/<skill>`,
        /// `owner/repo/path[@ref]`, `https://…/SKILL.md`, or a local folder (`./…`, `/…`, `~/…`).
        identifier: String,
        /// Install even when the scan finds something dangerous. The skill still waits for
        /// your approval on the /trust screen, which shows the findings.
        #[arg(long)]
        allow_dangerous: bool,
    },
    /// List the installed skills with source and status.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Show an installed skill's provenance and files, or fetch an identifier and show what
    /// installing it would bring (nothing is written).
    Inspect { target: String },
    /// Compare installed skills with their source: up to date, update available, or modified.
    Check { name: Option<String> },
    /// Fetch the newer version of an installed skill (all when no name is given). A skill edited
    /// in the store is not overwritten.
    /// The new version is scanned; a dangerous finding refuses it.
    Update {
        name: Option<String>,
        /// Update even when the scan of the new version finds something dangerous.
        #[arg(long)]
        allow_dangerous: bool,
    },
    /// Remove an installed skill and its lock entry.
    Uninstall { name: String },
    /// Search the official skills (`official/…`) by name and category.
    Search {
        #[arg(required = true, num_args = 1..)]
        query: Vec<String>,
    },
}

/// Runs `command` against the store under `data_dir`.
pub async fn run(command: SkillsCommand, data_dir: Option<&Path>) -> Result<ExitCode> {
    let data_dir =
        data_dir.context("cannot determine the data directory (set XDG_DATA_HOME or HOME)")?;
    let fetcher = Fetcher::new(Box::new(|line| eprintln!("hae skills: {line}")));
    let (code, out) = execute(command, &Store::new(data_dir), &fetcher).await?;
    print!("{out}");
    Ok(code)
}

/// The command's output; split from [`run`] so tests drive it with a mock fetcher.
pub(crate) async fn execute(
    command: SkillsCommand,
    store: &Store,
    fetcher: &Fetcher,
) -> Result<(ExitCode, String)> {
    let mut out = String::new();
    match command {
        SkillsCommand::Install {
            identifier,
            allow_dangerous,
        } => {
            let parsed = source::parse(&identifier)?;
            let fetched = fetcher.fetch(&parsed.source).await?;
            let scan = scan::scan_files(&fetched.bundle.files);
            if scan.dangerous() && !allow_dangerous {
                out.push_str(&preview(&parsed, &fetched, &scan));
                out.push_str(&format!("refused: {REFUSED}\n"));
                return Ok((ExitCode::FAILURE, out));
            }
            let entry = store.install(&parsed, &fetched, scan.verdict())?;
            out.push_str(&format!("installed {}\n", entry.name));
            out.push_str(&report(&entry, &scan));
        }
        SkillsCommand::List { json } => {
            let lock = store.lock()?;
            if json {
                let rows: Vec<_> = lock
                    .installed
                    .values()
                    .map(|e| {
                        serde_json::json!({
                            "name": e.name, "source": e.resolved, "trust_level": e.trust_level,
                            "status": store::STATUS, "content_hash": e.content_hash,
                            "scan_verdict": e.scan_verdict,
                            "installed_at": e.installed_at, "updated_at": e.updated_at,
                        })
                    })
                    .collect();
                out.push_str(&format!("{}\n", serde_json::to_string_pretty(&rows)?));
            } else if lock.installed.is_empty() {
                out.push_str("no skills installed\n");
            } else {
                for e in lock.installed.values() {
                    out.push_str(&format!(
                        "{}  {}  {}  scan: {}  {}\n",
                        e.name,
                        e.identifier,
                        e.trust_level,
                        e.scan_verdict,
                        store::STATUS
                    ));
                }
            }
        }
        SkillsCommand::Inspect { target } => {
            if let Some(entry) = store.lock()?.installed.get(&target) {
                // The files as they are in the store now, not as they were at install.
                let scan = match store.installed_dir(entry) {
                    Ok(dir) => scan::scan_dir(&dir),
                    Err(_) => Scan::default(),
                };
                out.push_str(&report(entry, &scan));
            } else {
                let parsed = source::parse(&target)?;
                let fetched = fetcher.fetch(&parsed.source).await?;
                let scan = scan::scan_files(&fetched.bundle.files);
                out.push_str(&preview(&parsed, &fetched, &scan));
            }
        }
        SkillsCommand::Check { name } => {
            let mut failed = false;
            for entry in selected(store, name.as_deref())? {
                let line = match status(store, fetcher, &entry).await {
                    Ok(Status::Modified) => "modified in the store".to_owned(),
                    Ok(Status::Current) => "up to date".to_owned(),
                    Ok(Status::Newer(_, label)) => format!("update available ({label})"),
                    Err(e) => {
                        failed = true;
                        format!("error: {e:#}")
                    }
                };
                out.push_str(&format!("{}  {line}\n", entry.name));
            }
            return Ok((exit(failed), out));
        }
        SkillsCommand::Update {
            name,
            allow_dangerous,
        } => {
            let mut failed = false;
            for entry in selected(store, name.as_deref())? {
                let line = match update(store, fetcher, &entry, allow_dangerous).await {
                    Ok(line) => line,
                    Err(e) => {
                        failed = true;
                        format!("error: {e:#}")
                    }
                };
                out.push_str(&format!("{}  {line}\n", entry.name));
            }
            return Ok((exit(failed), out));
        }
        SkillsCommand::Uninstall { name } => {
            let entry = store.uninstall(&name)?;
            out.push_str(&format!(
                "uninstalled {} ({})\n",
                entry.name, entry.resolved
            ));
        }
        SkillsCommand::Search { query } => {
            let words: Vec<String> = query.iter().map(|w| w.to_lowercase()).collect();
            let found: Vec<String> = fetcher
                .official_index(source::OFFICIAL_COMMIT)
                .await?
                .into_iter()
                .filter(|id| words.iter().all(|w| id.to_lowercase().contains(w.as_str())))
                .collect();
            if found.is_empty() {
                out.push_str("no official skill matches\n");
            }
            for id in found {
                out.push_str(&format!("{id}\n"));
            }
        }
    }
    Ok((ExitCode::SUCCESS, out))
}

fn exit(failed: bool) -> ExitCode {
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn selected(store: &Store, name: Option<&str>) -> Result<Vec<LockEntry>> {
    let lock = store.lock()?;
    match name {
        Some(name) => Ok(vec![
            lock.installed
                .get(name)
                .cloned()
                .with_context(|| format!("{name} is not installed"))?,
        ]),
        None => Ok(lock.installed.into_values().collect()),
    }
}

enum Status {
    Current,
    Modified,
    /// A different version upstream: what was fetched and a label.
    Newer(Box<(Parsed, Fetched)>, String),
}

/// Compares the store's files with the lock, then what the source serves now with the lock.
/// The source is always downloaded: files served for the commit already locked must hash to
/// the lock's value, or the source is refused as changed in place.
async fn status(store: &Store, fetcher: &Fetcher, entry: &LockEntry) -> Result<Status> {
    if store.local_hash(entry).ok().as_deref() != Some(entry.content_hash.as_str()) {
        return Ok(Status::Modified);
    }
    let parsed = source::parse(&entry.identifier)?;
    let fetched = fetcher.fetch(&parsed.source).await?;
    let hash = fetched.bundle.content_hash();
    if fetched.commit.is_some() && fetched.commit == entry.commit {
        if hash != entry.content_hash {
            bail!("the source's files for the locked commit differ from the lock; refused");
        }
        return Ok(Status::Current);
    }
    if hash == entry.content_hash {
        return Ok(Status::Current);
    }
    let label = match &fetched.commit {
        Some(commit) => format!("commit {}", &commit[..12]),
        None => format!("content {}", short(&hash)),
    };
    Ok(Status::Newer(Box::new((parsed, fetched)), label))
}

async fn update(
    store: &Store,
    fetcher: &Fetcher,
    entry: &LockEntry,
    allow_dangerous: bool,
) -> Result<String> {
    match status(store, fetcher, entry).await? {
        Status::Current => Ok("up to date".to_owned()),
        Status::Modified => {
            bail!("modified in the store; not overwritten (uninstall it and install it again)")
        }
        Status::Newer(fetched, label) => {
            let (parsed, fetched) = *fetched;
            let scan = scan::scan_files(&fetched.bundle.files);
            if scan.dangerous() && !allow_dangerous {
                bail!(
                    "{label} not installed: {REFUSED}\n{}",
                    findings(&scan).trim_end()
                );
            }
            let new = store.replace(entry, &parsed, &fetched, scan.verdict())?;
            Ok(format!(
                "updated to {label}: {}, scan: {}, {}\n{}",
                short(&new.content_hash),
                new.scan_verdict,
                store::STATUS,
                findings(&scan).trim_end()
            ))
        }
    }
}

fn short(hash: &str) -> String {
    let hex = hash.trim_start_matches("sha256:");
    format!("sha256:{}…", &hex[..hex.len().min(16)])
}

/// Why a dangerous scan stops `install` and `update`.
const REFUSED: &str = "the scan found something dangerous (above); pass --allow-dangerous to install it anyway, then decide on the /trust screen";

/// The scanner's findings, most severe first, after [`scan::NOTE`].
fn findings(scan: &Scan) -> String {
    let mut out = format!("  scan     {} ({})\n", scan.verdict(), scan::NOTE);
    for line in scan.lines() {
        out.push_str(&format!("    {line}\n"));
    }
    out
}

/// The provenance, scan findings and files of an installed skill.
fn report(e: &LockEntry, scan: &Scan) -> String {
    let mut out = format!(
        "  source   {}\n  trust    {} (scan at install: {})\n  license  {}\n  hash     {}\n  status   {}: not offered to the model until it is approved\n",
        e.resolved,
        e.trust_level,
        e.scan_verdict,
        e.license
            .as_deref()
            .map(|l| l.chars().filter(|c| !c.is_control()).collect::<String>())
            .unwrap_or_else(|| "not stated".to_owned()),
        e.content_hash,
        store::STATUS,
    );
    out.push_str(&findings(scan));
    out.push_str(&files(&e.files, &e.skipped));
    out
}

/// What installing would bring.
fn preview(parsed: &Parsed, fetched: &Fetched, scan: &Scan) -> String {
    let mut out = format!(
        "not installed: {}\n  source   {}\n  trust    {}\n  hash     {}\n",
        parsed.identifier,
        fetched.resolved,
        parsed.trust_level(),
        fetched.bundle.content_hash()
    );
    out.push_str(&findings(scan));
    out.push_str(&files(
        &store::records(&fetched.bundle),
        &fetched.bundle.skipped,
    ));
    out
}

fn files(files: &[store::FileRecord], skipped: &[String]) -> String {
    let total: u64 = files.iter().map(|f| f.size).sum();
    let mut out = format!("  files    {} ({total} bytes)\n", files.len());
    for f in files {
        let runs = match (&f.language, f.executable) {
            (Some(language), _) => format!("  [{language}]"),
            (None, true) => "  [executable]".to_owned(),
            (None, false) => String::new(),
        };
        out.push_str(&format!(
            "    {}  {} bytes  sha256 {}…{runs}\n",
            f.path,
            f.size,
            &f.sha256[..12]
        ));
    }
    for s in skipped {
        out.push_str(&format!("  skipped  {s}\n"));
    }
    out
}
