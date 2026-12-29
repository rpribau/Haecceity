//! Git commits (§3.1, F13, F14) and the repository identity (KNOWLEDGE-CORE-2.md §4.2, TK1):
//! read-only commands only, built by [`crate::safe_git`] (T49-001: no system or global config,
//! a cleared environment, every fixed-name program key overridden, refused when the repository's
//! config names a program), a 2 s deadline (10 s for the identity, T132-002)
//! and a 4 MiB stdout cap. `git` absent, a non-zero exit (128: not a repository), a
//! timeout or unreadable output → nothing, no error. The author is kept only as 8 hex digits of
//! its SHA-256 (no names stored). No node holds an absolute path: a `Repository`'s `extra` holds
//! the normalised remote only, and a local remote or none is a hash (`repo:local/<16 hex>`).

use super::{ExtractConfig, cap, det_edge, det_node};
use crate::types::{Batch, Evidence, NodeKind, Relation};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) const DEADLINE: Duration = Duration::from_secs(2);
/// For all of the identity's commands together. Longer than [`DEADLINE`]: a busy machine must not read as "no
/// repository" (T132-002). Still a bound: a git that hangs is killed.
const IDENTITY_DEADLINE: Duration = Duration::from_secs(10);
pub(crate) const STDOUT_CAP: u64 = 4 * 1024 * 1024;
/// How long a git's output may stay open after it has exited (T88-001).
const OUTPUT_DRAIN: Duration = Duration::from_secs(10);
pub(crate) const COMMITS: u32 = 500;

/// The commits of the last [`COMMITS`] and their `touches` edges to walked files; the
/// repository's `Repository`, `Forge` and current `Branch` and every commit `in_repository`.
pub(crate) fn commits(cfg: &ExtractConfig, walked: &HashSet<&str>, batch: &mut Batch) {
    let Some(out) = run("git", &cfg.root, DEADLINE) else {
        return;
    };
    let commits = parse(&out);
    let repo = identity_with("git", &cfg.root, IDENTITY_DEADLINE);
    if let Some(id) = &repo {
        let newest = commits.iter().map(|c| c.time).max().unwrap_or(0);
        let mut ids = identity_batch(id, None, newest);
        batch.nodes.append(&mut ids.nodes);
        batch.edges.append(&mut ids.edges);
    }
    // Commits under one level-0 node (A-K6); its edges carry only the commit, as `touches`.
    if let Some(oldest) = commits.iter().map(|c| c.time).min() {
        batch.nodes.push(det_node(
            super::HISTORY,
            NodeKind::History,
            "History",
            "",
            "git",
            Evidence::default(),
            oldest,
            serde_json::json!({}),
        ));
    }
    for c in commits {
        let key = format!("commit:{}", c.sha);
        let evidence = Evidence {
            commit: Some(c.sha.clone()),
            ..Evidence::default()
        };
        let author = format!("{:x}", Sha256::digest(c.author.as_bytes()));
        let mut extra = serde_json::json!({ "author": &author[..8] });
        // T133-003: a file the walk skips (hidden, ignored, deleted) gets no `touches` edge, and
        // `team.redact` must still see its path.
        let other: Vec<&String> = (c.files.iter())
            .filter(|p| !walked.contains(p.as_str()))
            .collect();
        if !other.is_empty() {
            extra[crate::OTHER_FILES_KEY] = serde_json::json!(other);
        }
        batch.nodes.push(det_node(
            &key,
            NodeKind::Commit,
            &cap(&cfg.scrub(&c.subject), 100),
            &cap(&cfg.scrub(c.body.trim()), 300),
            "git",
            evidence.clone(),
            c.time,
            extra,
        ));
        batch.edges.push(det_edge(
            super::HISTORY,
            &key,
            Relation::Contains,
            "git",
            evidence.clone(),
            c.time,
        ));
        if let Some(id) = &repo {
            batch.edges.push(det_edge(
                &key,
                &id.repository,
                Relation::InRepository,
                "git",
                evidence.clone(),
                c.time,
            ));
        }
        for path in c.files.iter().filter(|p| walked.contains(p.as_str())) {
            let mut edge = det_edge(
                &key,
                &format!("file:{path}"),
                Relation::Touches,
                "git",
                evidence.clone(),
                c.time,
            );
            if let Some(blob) = c.blobs.get(path) {
                edge.extra = serde_json::json!({ crate::prov::BLOB_KEY: blob });
            }
            batch.edges.push(edge);
        }
    }
}

/// What git says about the project's repository (§4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// `repo:<repo id>`, or `repo:local/<16 hex>`: of the project hash without a remote, of the
    /// normalised remote for a local (`file`) one.
    pub repository: String,
    /// `<owner>/<name>`, or the root's folder name for a local repository.
    pub label: String,
    /// The normalised remote `<host>/<owner>/<name>` (`None` when local).
    pub remote: Option<String>,
    /// The current branch (`None` on a detached head).
    pub branch: Option<String>,
    pub head: Option<String>,
    /// `origin/HEAD`'s branch, when the clone knows it.
    pub default_branch: Option<String>,
    /// The branch the current one was made from ([`base_of`]).
    pub base: Option<String>,
}

impl Identity {
    /// `forge:<host>` of a non-local remote.
    pub fn forge(&self) -> Option<String> {
        let id = self.remote.as_deref()?;
        Some(format!("forge:{}", id.split('/').next()?))
    }

    /// `branch:<repo id>@<name>` of the current branch.
    pub fn branch_key(&self) -> Option<String> {
        let id = self.repository.strip_prefix("repo:")?;
        Some(format!("branch:{id}@{}", self.branch.as_deref()?))
    }
}

/// The project's [`Identity`], `None` outside a git repository (or `git` absent, or past the
/// deadline). At most seven commands, one 10 s deadline for all of them.
pub fn identity(root: &Path) -> Option<Identity> {
    identity_with("git", root, IDENTITY_DEADLINE)
}

/// git did not answer within the identity's deadline: nothing is known, not even "no repository".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slow;

/// [`identity`], telling a slow git from a folder that is no repository.
pub fn identity_or_slow(root: &Path) -> Result<Option<Identity>, Slow> {
    read_identity("git", root, IDENTITY_DEADLINE)
}

/// The folder of the repository `root` is a linked worktree of (`<folder>/.git/worktrees/<name>`,
/// checked by [`crate::safe_git::locate`]): without a remote it names them all (T107-014).
fn main_folder(root: &Path) -> Option<PathBuf> {
    let repo = crate::safe_git::locate(root, true).ok()??;
    let trees = repo.git_dir.parent()?;
    let common = trees.parent()?;
    let linked = trees.file_name()? == "worktrees" && common.file_name()? == ".git";
    (linked && repo.git_dir.join("commondir").is_file()).then(|| common.parent().map(Into::into))?
}

pub(crate) fn identity_with(program: &str, root: &Path, deadline: Duration) -> Option<Identity> {
    read_identity(program, root, deadline).ok().flatten()
}

fn read_identity(program: &str, root: &Path, deadline: Duration) -> Result<Option<Identity>, Slow> {
    let start = Instant::now();
    // Set once a command runs past the deadline. A remote lookup cut short must not fall through
    // to another remote: that would name a different repository, so the identity is nothing.
    let expired = Cell::new(false);
    let git = |args: &[&str]| {
        let out = deadline
            .checked_sub(start.elapsed())
            .and_then(|left| output(program, root, args, left));
        if start.elapsed() >= deadline {
            expired.set(true);
        }
        Some(out?.trim().to_owned()).filter(|s| !s.is_empty())
    };
    let branch = git(&["symbolic-ref", "--short", "-q", "HEAD"]);
    let head = git(&["rev-parse", "-q", "--verify", "HEAD"]);
    if branch.is_none() && head.is_none() {
        return if expired.get() { Err(Slow) } else { Ok(None) };
    }
    // `origin`, else the first remote that normalises; a name like an option is never passed.
    let remote = git(&["remote", "get-url", "origin"])
        .and_then(|url| crate::normalize_remote(&url))
        .or_else(|| {
            git(&["remote"])?
                .lines()
                .map(str::trim)
                .filter(|name| !name.is_empty() && !name.starts_with('-'))
                .find_map(|name| crate::normalize_remote(&git(&["remote", "get-url", name])?))
        });
    let folder = || {
        root.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    };
    let hex16 = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()))[..16].to_owned();
    let (repository, label, remote) = match remote {
        Some(id) if id.starts_with("file/") => {
            let name = id.rsplit('/').next().unwrap_or_default().to_owned();
            (format!("repo:local/{}", hex16(&id)), name, None)
        }
        Some(id) => {
            let label = id
                .split_once('/')
                .map_or(id.as_str(), |(_, p)| p)
                .to_owned();
            (format!("repo:{id}"), label, Some(id))
        }
        None => (
            format!(
                "repo:local/{}",
                crate::registry::project_hash(&main_folder(root).unwrap_or_else(|| root.into()))
            ),
            folder(),
            None,
        ),
    };
    let default_branch = git(&["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"])
        .map(|b| b.strip_prefix("origin/").unwrap_or(&b).to_owned());
    if expired.get() {
        return Err(Slow);
    }
    // After the check: a slow reflog costs the base, not the identity.
    let base = (branch.as_deref()).and_then(|b| base_of(b, default_branch.as_deref(), git));
    Ok(Some(Identity {
        repository,
        label: cap(&label, 100),
        remote,
        branch: branch.map(|b| cap(&b, 100)),
        head,
        default_branch,
        base,
    }))
}

/// T106-003: the branch `branch` was made from, as this clone's reflog says (`git switch -c`,
/// `git checkout -b`), else the default branch; none for the default branch itself, and none
/// when neither is known. A name only, never a guess from the commits.
fn base_of(
    branch: &str,
    default: Option<&str>,
    git: impl Fn(&[&str]) -> Option<String>,
) -> Option<String> {
    if default == Some(branch) {
        return None;
    }
    let log = |of: &str| git(&["log", "-g", "--format=%gs", of, "--"]);
    let made = log(&format!("refs/heads/{branch}")).and_then(|l| {
        let first = l.lines().last()?;
        Some(first.strip_prefix("branch: Created from ")?.to_owned())
    });
    let made = match made.as_deref() {
        // `git switch -c <branch>`: where HEAD was then.
        Some("HEAD") => log("HEAD").and_then(|l| {
            let to = format!(" to {branch}");
            (l.lines().rev())
                .find_map(|l| l.strip_prefix("checkout: moving from ")?.strip_suffix(&to))
                .map(str::to_owned)
        }),
        _ => made,
    };
    let made = made.map(|m| {
        let m = m.strip_prefix("refs/remotes/").unwrap_or(&m);
        let m = m.strip_prefix("refs/heads/").unwrap_or(m);
        m.strip_prefix("origin/").unwrap_or(m).to_owned()
    });
    // A commit id or an expression (`HEAD~2`) is no branch; the remote's own copy is no base.
    (made.filter(|m| m != branch && is_branch(m)))
        .or_else(|| default.map(str::to_owned))
        .map(|b| cap(&b, 100))
}

/// A name the reflog gives as a branch: not a commit id nor an expression (`HEAD~2`).
fn is_branch(name: &str) -> bool {
    name != "HEAD"
        && !(name.len() >= 7 && name.chars().all(|c| c.is_ascii_hexdigit()))
        && !name.contains(['~', '^', ':', '@', '{', ' '])
}

/// T109-002: where a chat's work ended, as its record says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ended {
    pub branch: Option<String>,
    /// As [`Identity::base`] is decided, for `branch`.
    pub base: Option<String>,
    pub head: Option<String>,
}

/// The branch the last of `commits` (the chat's, oldest first) was made on, as this folder's
/// reflog of HEAD says, and that commit. A commit it does not hold (made in another worktree, or
/// expired): the last of `commits` and the branch checked out now (`id`). No commit: `id` as it is.
pub fn ended_on(root: &Path, id: &Identity, commits: &[String]) -> Ended {
    let Some(last) = commits.last() else {
        return Ended {
            branch: id.branch.clone(),
            base: id.base.clone(),
            head: id.head.clone(),
        };
    };
    let git = |args: &[&str]| {
        Some(output("git", root, args, DEADLINE)?.trim().to_owned()).filter(|s| !s.is_empty())
    };
    let log =
        git(&["log", "-g", "-n", "5000", "--format=%H %gs", "HEAD", "--"]).unwrap_or_default();
    let lines = || log.lines().rev().filter_map(|l| l.split_once(' '));
    // `git switch` and `git branch -m` of the branch checked out: (the branch left, the one after).
    let moved = |entry: &str| -> Option<(String, String)> {
        let (from, to) = (entry.strip_prefix("checkout: moving from "))
            .or_else(|| entry.strip_prefix("Branch: renamed "))?
            .split_once(" to ")?;
        let name = |b: &str| b.strip_prefix("refs/heads/").unwrap_or(b).to_owned();
        Some((name(from), name(to)))
    };
    // Before the first move the branch was the one it left.
    let mut on = lines()
        .find_map(|(_, entry)| moved(entry))
        .map(|(from, _)| from)
        .or_else(|| id.branch.clone());
    let mut made: Option<(Option<String>, &str)> = None;
    for (sha, entry) in lines() {
        if let Some((from, to)) = moved(entry) {
            if let Some((branch, _)) = &mut made
                && entry.starts_with("Branch: ")
                && *branch == Some(from)
            {
                *branch = Some(to.clone());
            }
            on = Some(to);
        } else if (["commit", "cherry-pick", "revert", "rebase"].iter())
            .any(|verb| entry.starts_with(verb))
            || entry.contains("(pick)")
        {
            // Not a pull, a merge or a reset: those bring a commit made somewhere else.
            if commits.iter().any(|c| c == sha) {
                made = Some((on.clone(), sha));
            }
        }
    }
    let (branch, head) = made.unwrap_or((None, last));
    let branch = (branch.filter(|b| is_branch(b) && !b.starts_with("origin/")))
        .map(|b| cap(&b, 100))
        .or_else(|| id.branch.clone());
    Ended {
        base: (branch.as_deref()).and_then(|b| base_of(b, id.default_branch.as_deref(), git)),
        branch,
        head: Some(head.to_owned()),
    }
}

/// The `Repository`, `Forge` (`Repository hosted_on Forge`) and current `Branch` (`Branch
/// in_repository Repository`) nodes of `id`; with `session` (at its start), `Session works_on`
/// both (§4.2).
pub fn identity_batch(id: &Identity, session: Option<&str>, at: u64) -> Batch {
    let mut batch = Batch::default();
    let extra = match &id.remote {
        Some(remote) => serde_json::json!({ "remote": remote }),
        None => serde_json::json!({}),
    };
    batch.nodes.push(det_node(
        &id.repository,
        NodeKind::Repository,
        &id.label,
        "",
        "git",
        Evidence::default(),
        at,
        extra,
    ));
    if let Some(forge) = id.forge() {
        let host = forge.trim_start_matches("forge:");
        batch.nodes.push(det_node(
            &forge,
            NodeKind::Forge,
            host,
            "",
            "git",
            Evidence::default(),
            at,
            serde_json::json!({}),
        ));
        batch.edges.push(det_edge(
            &id.repository,
            &forge,
            Relation::HostedOn,
            "git",
            Evidence::default(),
            at,
        ));
    }
    let branch = id.branch_key();
    if let (Some(key), Some(name)) = (&branch, &id.branch) {
        let mut extra = serde_json::Map::new();
        for (k, v) in [("head", &id.head), ("base", &id.base)] {
            extra.extend(v.as_ref().map(|v| (k.to_owned(), v.as_str().into())));
        }
        let extra = serde_json::Value::Object(extra);
        batch.nodes.push(det_node(
            key,
            NodeKind::Branch,
            name,
            "",
            "git",
            Evidence::default(),
            at,
            extra,
        ));
        batch.edges.push(det_edge(
            key,
            &id.repository,
            Relation::InRepository,
            "git",
            Evidence::default(),
            at,
        ));
    }
    if let Some(session) = session {
        let ses = format!("ses:{session}");
        let evidence = Evidence {
            session: Some(session.to_owned()),
            ..Evidence::default()
        };
        for dst in std::iter::once(&id.repository).chain(&branch) {
            batch.edges.push(det_edge(
                &ses,
                dst,
                Relation::WorksOn,
                "git",
                evidence.clone(),
                at,
            ));
        }
        batch.session = Some(session.to_owned());
    }
    batch.sort();
    batch
}

/// The commit ids that prove a folder holds the same repository as a store (T49-004): the last
/// [`COMMITS`] of `HEAD` and its root commits, with replace refs off (every safe-git command).
/// Empty outside a repository, and for a repository with grafts or a shallow file (T49-012:
/// both rewrite which commits a history holds).
pub fn history(root: &Path) -> Vec<String> {
    let Ok(Some(repo)) = crate::safe_git::locate(root, true) else {
        return Vec::new();
    };
    let common = std::fs::read_to_string(repo.git_dir.join("commondir"))
        .map(|c| repo.git_dir.join(c.trim()))
        .unwrap_or_else(|_| repo.git_dir.clone());
    for dir in [&repo.git_dir, &common] {
        if dir.join("info/grafts").exists() || dir.join("shallow").exists() {
            return Vec::new();
        }
    }
    let commits = COMMITS.to_string();
    let mut out = Vec::new();
    for args in [
        &["rev-list", "-n", &commits, "HEAD"][..],
        &["rev-list", "--max-parents=0", "HEAD"],
    ] {
        if let Some(text) = output("git", root, args, DEADLINE) {
            out.extend(
                text.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned),
            );
        }
    }
    out
}

/// `git log` (the §3.1 command)'s stdout, or `None` (absent program, non-zero exit, timeout).
pub(crate) fn run(program: &str, root: &Path, deadline: Duration) -> Option<String> {
    let commits = COMMITS.to_string();
    let args = [
        "log",
        "--no-show-signature",
        "--format=%H%x00%at%x00%an%x00%s%x00%b%x1e",
        // CH2 (CHATS-IN-ONTOLOGY.md §4.1): each file's new blob, for `carried`. A merge's own
        // changes are not listed (`log` shows no diff of a merge without `-m`).
        "--raw",
        "--no-abbrev",
        "-n",
        &commits,
    ];
    output(program, root, &args, deadline)
}

/// `program <args>` in `root` as every git read here runs it: [`crate::safe_git`]'s isolated
/// command (T49-001), stderr dropped; `None` when the repository's config refuses it.
pub(crate) fn command(program: &str, root: &Path, args: &[&str]) -> Option<Command> {
    let mut command =
        match crate::safe_git::command_with(program, root, crate::safe_git::Scope::Isolated, &[]) {
            Ok(command) => command,
            Err(why) => {
                tracing::warn!("knowledge: git history and identity skipped: {why}");
                return None;
            }
        };
    command.args(args).stderr(Stdio::null());
    Some(command)
}

/// [`command`]'s stdout, capped at [`STDOUT_CAP`], or `None` (absent program, non-zero exit,
/// past `deadline`: the child is killed).
pub(crate) fn output(
    program: &str,
    root: &Path,
    args: &[&str],
    deadline: Duration,
) -> Option<String> {
    output_to(program, root, args, deadline, STDOUT_CAP)
}

/// [`output`] with another cap.
fn output_to(
    program: &str,
    root: &Path,
    args: &[&str],
    deadline: Duration,
    cap: u64,
) -> Option<String> {
    let mut child = command(program, root, args)?.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        // Past the cap the rest is drained so git does not block on a full pipe.
        let mut limited = stdout.take(cap);
        let _ = limited.read_to_end(&mut buf);
        let _ = std::io::copy(&mut limited.into_inner(), &mut std::io::sink());
        let _ = tx.send(buf);
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    // T88-001: a helper git started may hold the output open after git has exited; past
    // `OUTPUT_DRAIN` the answer is none, not a wait for ever.
    let buf = rx.recv_timeout(OUTPUT_DRAIN).ok()?;
    if !status?.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// TS1 (V0.3.1 §12.4): the people of this clone's history, for the Team start page.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Authors {
    /// At most [`AUTHORS_MAX`], by the last day then commits, newest first.
    pub people: Vec<Author>,
    /// Authors left out past [`AUTHORS_MAX`].
    pub more: u32,
    /// Commits read (at most [`AUTHOR_COMMITS`]).
    pub commits: u32,
    /// [`AUTHOR_COMMITS`] were read: older history was not.
    pub capped: bool,
    /// The clone is shallow: only its own commits are counted.
    pub shallow: bool,
}

/// One author as git writes the name (`%aN`, so `.mailmap` applies); never an e-mail address.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Author {
    /// At most [`AUTHOR_NAME_MAX`] characters, as written (hostile: shown through `visible`).
    pub name: String,
    pub commits: u32,
    /// The day of the last commit, `YYYY-MM-DD` (`%as`).
    pub last: String,
}

pub const AUTHORS_MAX: usize = 200;
pub const AUTHOR_COMMITS: u32 = 20_000;
pub const AUTHOR_NAME_MAX: usize = 100;
/// The one format `authors` reads: the name and the day. No `%ae`/`%aE` (a test checks).
pub(crate) const AUTHORS_FORMAT: &str = "--format=%aN%x00%as";

/// T59-005: a word of `name` that is an e-mail address (`x@y.z`, with or without `<>`) is kept
/// as its local part plus `@…`: people come by name, never by address. Only the address is
/// promised; any other free text in a name stays as written.
fn hide_address(name: &str) -> String {
    name.split(' ')
        .map(|w| match w.trim_matches(['<', '>']).split_once('@') {
            Some((local, domain))
                if !local.is_empty()
                    && domain
                        .split_once('.')
                        .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty()) =>
            {
                format!("{local}@…")
            }
            _ => w.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// TS1: the authors of `HEAD`'s history in `root` (no merges, the last [`AUTHOR_COMMITS`]), read
/// on this machine only; `None` outside a repository (or `git` absent, refused, past 2 s). A
/// repository with no commit yet is `Some` and empty.
pub fn authors(root: &Path) -> Option<Authors> {
    authors_with("git", root, DEADLINE)
}

pub(crate) fn authors_with(program: &str, root: &Path, deadline: Duration) -> Option<Authors> {
    let start = Instant::now();
    let left = || deadline.checked_sub(start.elapsed());
    let shallow = output(
        program,
        root,
        &["rev-parse", "--is-shallow-repository"],
        left()?,
    )?;
    let shallow = shallow.trim() == "true";
    let head = output(
        program,
        root,
        &["rev-parse", "-q", "--verify", "HEAD"],
        left()?,
    );
    if head.is_none() {
        return Some(Authors {
            shallow,
            ..Authors::default()
        });
    }
    let n = AUTHOR_COMMITS.to_string();
    let args = [
        "log",
        "--no-merges",
        "--no-show-signature",
        AUTHORS_FORMAT,
        "-n",
        &n,
        "HEAD",
        "--",
    ];
    let out = output(program, root, &args, left()?)?;
    let mut by: std::collections::HashMap<String, (u32, String)> = Default::default();
    let mut commits = 0u32;
    for line in out.split('\n').filter(|l| !l.is_empty()) {
        let Some((name, day)) = line.rsplit_once('\0') else {
            continue;
        };
        commits += 1;
        let name = hide_address(&cap(name, AUTHOR_NAME_MAX));
        let day = cap(day, 10);
        let e = by.entry(name).or_insert((0, String::new()));
        e.0 += 1;
        if day > e.1 {
            e.1 = day;
        }
    }
    let mut people: Vec<Author> = by
        .into_iter()
        .map(|(name, (commits, last))| Author {
            name,
            commits,
            last,
        })
        .collect();
    people.sort_by(|a, b| {
        (b.last.cmp(&a.last))
            .then(b.commits.cmp(&a.commits))
            .then(a.name.cmp(&b.name))
    });
    let more = people.len().saturating_sub(AUTHORS_MAX) as u32;
    people.truncate(AUTHORS_MAX);
    Some(Authors {
        people,
        more,
        commits,
        capped: commits >= AUTHOR_COMMITS,
        shallow,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Commit {
    pub sha: String,
    pub time: u64,
    pub author: String,
    pub subject: String,
    pub body: String,
    pub files: Vec<String>,
    /// CH2: the blob each file was left with (`--raw`); absent for a deletion.
    pub blobs: std::collections::BTreeMap<String, String>,
}

/// One `--raw` line, `:<mode> <mode> <old> <new> <status>\t<path>[\t<new path>]`: the path the
/// commit leaves and its new blob (`None` for a deletion's zero id).
fn raw_line(line: &str) -> Option<(&str, Option<&str>)> {
    let (meta, paths) = line.strip_prefix(':')?.split_once('\t')?;
    let new = meta.split_whitespace().nth(3)?;
    let path = paths.rsplit('\t').next()?;
    let blob = (new.len() >= 40
        && new.chars().all(|c| c.is_ascii_hexdigit())
        && new.chars().any(|c| c != '0'))
    .then_some(new);
    Some((path, blob))
}

/// CH2 (§3.3, `[A8]`): the git blob id of each of `paths` (project-relative, already checked to
/// be regular files inside the project) as `git hash-object --no-filters` gives it, through
/// [`crate::safe_git`]'s isolated command: nothing is written to the object store and no filter
/// of the repository runs. At most 64 paths; any failure (no repository, a refused config, past
/// the deadline) gives nothing.
pub fn blobs(root: &Path, paths: &[String]) -> std::collections::BTreeMap<String, String> {
    let paths: Vec<&str> = paths.iter().map(String::as_str).take(64).collect();
    if paths.is_empty() {
        return Default::default();
    }
    let mut args = vec!["hash-object", "--no-filters", "--"];
    args.extend(&paths);
    let Some(out) = output("git", root, &args, DEADLINE) else {
        return Default::default();
    };
    let ids: Vec<&str> = out.lines().map(str::trim).collect();
    if ids.len() != paths.len() || !ids.iter().all(|id| is_id(id)) {
        return Default::default();
    }
    paths
        .into_iter()
        .zip(ids)
        .map(|(p, id)| (p.to_owned(), id.to_owned()))
        .collect()
}

/// CH2: `HEAD`'s commit id, or `None` (no repository, no commit yet, refused).
pub fn head(root: &Path) -> Option<String> {
    output(
        "git",
        root,
        &["rev-parse", "-q", "--verify", "HEAD"],
        DEADLINE,
    )
    .map(|s| s.trim().to_owned())
    .filter(|s| is_id(s))
}

/// CH2 (§3.4 `head`, `[A6]`): the commits of `before..after` (all of `after`'s history when
/// `before` is `None`) whose committer time is at or after `since`, newest first, at most `max`.
pub fn made_between(
    root: &Path,
    before: Option<&str>,
    after: &str,
    since: u64,
    max: usize,
) -> Vec<String> {
    if !is_id(after) || before.is_some_and(|b| !is_id(b)) {
        return Vec::new();
    }
    let range = before.map_or_else(|| after.to_owned(), |b| format!("{b}..{after}"));
    let n = max.to_string();
    let args = [
        "log",
        "--no-show-signature",
        "--format=%H %ct",
        "-n",
        &n,
        &range,
    ];
    let Some(out) = output("git", root, &args, DEADLINE) else {
        return Vec::new();
    };
    out.lines()
        .filter_map(|l| l.split_once(' '))
        .filter(|(sha, t)| is_id(sha) && t.trim().parse::<u64>().is_ok_and(|t| t >= since))
        .map(|(sha, _)| sha.to_owned())
        .collect()
}

/// A larger diff of one path is not read for the chat's lines (AR1).
pub const ADDED_CAP: u64 = 256 * 1024;

/// AR1 (V0.3.2-PART-B.md §7.3): the runs of lines commit `sha` added to `path` (as its history
/// names it), and nothing of what was there before. `None`: git gave no answer (refused, past
/// `deadline`, no such commit). Past [`ADDED_CAP`]: no run at all, a part would say too little.
pub fn added_runs(
    root: &Path,
    sha: &str,
    path: &str,
    deadline: Duration,
) -> Option<Vec<Vec<String>>> {
    if !is_id(sha) || path.is_empty() || path.contains('\0') {
        return None;
    }
    // A path is a name, never a pattern (`:(glob)…`, `*`).
    let spec = format!(":(top,literal){path}");
    let args = [
        "show",
        "--no-show-signature",
        "--format=",
        "--unified=0",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        sha,
        "--",
        &spec,
    ];
    let out = output_to("git", root, &args, deadline, ADDED_CAP + 1)?;
    if out.len() as u64 > ADDED_CAP {
        return Some(Vec::new());
    }
    Some(added(&out))
}

/// The `+` lines of each hunk of a `--unified=0` diff. The header's counts say which lines are the
/// hunk's: a file's own text can look like a header.
fn added(diff: &str) -> Vec<Vec<String>> {
    let count = |side: &str| -> Option<u64> {
        side.split_once(',')
            .map_or(Some(1), |(_, n)| n.parse().ok())
    };
    let mut runs: Vec<Vec<String>> = Vec::new();
    let (mut old, mut new) = (0u64, 0u64);
    for line in diff.lines() {
        if old == 0 && new == 0 {
            let mut words = line.split(' ');
            if words.next() == Some("@@")
                && let (Some(a), Some(b)) = (words.next(), words.next())
                && let (Some(a), Some(b)) = (count(a), count(b))
            {
                (old, new) = (a, b);
                runs.push(Vec::new());
            }
        } else if let Some(text) = line.strip_prefix('+') {
            new = new.saturating_sub(1);
            runs.last_mut()
                .expect("a hunk is open")
                .push(text.to_owned());
        } else if line.starts_with('-') {
            old = old.saturating_sub(1);
        }
    }
    runs.retain(|r| !r.is_empty());
    runs
}

fn is_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Records end with `\x1e`; the file names of a commit follow its separator, before the next
/// record's `<sha>\0`.
pub(crate) fn parse(out: &str) -> Vec<Commit> {
    let mut commits: Vec<Commit> = Vec::new();
    for chunk in out.split('\x1e') {
        let header_start = match chunk.find('\0') {
            Some(i) => chunk[..i].rfind('\n').map_or(0, |n| n + 1),
            None => chunk.len(),
        };
        if let Some(last) = commits.last_mut() {
            for line in chunk[..header_start].lines().map(str::trim) {
                if line.is_empty() {
                    continue;
                }
                let (path, blob) = raw_line(line).unwrap_or((line, None));
                last.files.push(path.to_owned());
                if let Some(blob) = blob {
                    last.blobs.insert(path.to_owned(), blob.to_owned());
                }
            }
        }
        let header = &chunk[header_start..];
        let mut fields = header.splitn(5, '\0');
        let (Some(sha), Some(time), Some(author), Some(subject), Some(body)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        let sha = sha.trim();
        if sha.len() < 40 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        commits.push(Commit {
            sha: sha.to_owned(),
            time: time.trim().parse().unwrap_or(0),
            author: author.to_owned(),
            subject: subject.to_owned(),
            body: body.to_owned(),
            files: Vec::new(),
            blobs: Default::default(),
        });
    }
    commits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_records_and_their_files() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let out = format!(
            "{a}\x001700000000\x00Ann\x00first\x00body line\nmore\n\x1e\n\nsrc/x.rs\nREADME.md\n\
             {b}\x001700000100\x00Bob\x00second\x00\x1e\n\nsrc/y.rs\n"
        );
        let commits = parse(&out);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].sha, a);
        assert_eq!(commits[0].body, "body line\nmore\n");
        assert_eq!(commits[0].files, ["src/x.rs", "README.md"]);
        assert_eq!(commits[1].subject, "second");
        assert_eq!(commits[1].files, ["src/y.rs"]);
        assert!(parse("").is_empty());
        assert!(parse("garbage\x1e").is_empty());
    }

    #[test]
    fn raw_lines_give_each_file_its_new_blob() {
        let (a, b0, b1, z) = (
            "a".repeat(40),
            "1".repeat(40),
            "2".repeat(40),
            "0".repeat(40),
        );
        let out = format!(
            "{a}\x001700000000\x00Ann\x00first\x00\x1e\n\n\
             :100644 100644 {b0} {b1} M\tsrc/x.rs\n\
             :100644 100644 {b0} {b1} R100\told/y.rs\tnew/y.rs\n\
             :100644 000000 {b0} {z} D\tgone.rs\n"
        );
        let c = &parse(&out)[0];
        assert_eq!(c.files, ["src/x.rs", "new/y.rs", "gone.rs"]);
        assert_eq!(c.blobs.get("src/x.rs"), Some(&b1));
        assert_eq!(c.blobs.get("new/y.rs"), Some(&b1));
        assert_eq!(c.blobs.get("gone.rs"), None);
    }

    #[test]
    fn every_git_read_runs_stripped() {
        let cmd = command("git", Path::new("/"), &["remote", "get-url", "origin"]).unwrap();
        let envs: Vec<(String, Option<String>)> = cmd
            .get_envs()
            .map(|(k, v)| {
                let s = |o: &std::ffi::OsStr| o.to_string_lossy().into_owned();
                (s(k), v.map(s))
            })
            .collect();
        // The environment is cleared: only `PATH` and git's own settings reach the child.
        for (name, _) in &envs {
            assert!(
                name == "PATH"
                    || name.starts_with("GIT_")
                    || name.eq_ignore_ascii_case("SYSTEMROOT"),
                "{name}"
            );
        }
        for (name, value) in [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_TERMINAL_PROMPT", "0"),
        ] {
            assert!(envs.contains(&(name.into(), Some(value.into()))), "{name}");
        }
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into()).collect();
        assert_eq!(args.first().map(String::as_str), Some("--no-pager"));
        assert!(args.ends_with(&["remote".into(), "get-url".into(), "origin".into()]));
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_git_is_killed_at_the_deadline() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("git");
        std::fs::write(&fake, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = Instant::now();
        let fake = fake.to_str().unwrap();
        assert!(identity_with(fake, tmp.path(), Duration::from_millis(300)).is_none());
        // T132-002: said as slow, not as "no repository".
        assert_eq!(
            read_identity(fake, tmp.path(), Duration::from_millis(300)),
            Err(Slow)
        );
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_git_past_the_deadline_gives_no_identity() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("git");
        // `origin` hangs; the other remote would name a different repository.
        let script = "#!/bin/sh\nwhile :; do case \"$1\" in -c) shift 2 ;; -*) shift ;; *) break ;; esac; done\ncase \"$*\" in\n\
            'symbolic-ref --short -q HEAD') echo main ;;\n\
            'rev-parse -q --verify HEAD') echo abc123 ;;\n\
            'remote get-url origin') exec sleep 30 ;;\n\
            'remote') echo upstream ;;\n\
            'remote get-url upstream') echo git@github.com:Acme/billing.git ;;\n\
            *) exit 1 ;;\nesac\n";
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = Instant::now();
        let fake = fake.to_str().unwrap();
        assert!(identity_with(fake, tmp.path(), Duration::from_millis(500)).is_none());
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
    }

    /// T88-001: a helper that git started keeps the output open after git has exited. The read
    /// gives up after `OUTPUT_DRAIN` (10 s); it does not wait for the helper (30 s here).
    #[cfg(unix)]
    #[test]
    fn a_helper_that_keeps_the_output_open_does_not_hold_the_read() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("git");
        // The helper lives for 30 s, so it must hold no pipe but its own: macOS has no atomic
        // `pipe2`, so a pipe another test opens at that moment reaches this script open, and that
        // test's read would then wait out `OUTPUT_DRAIN` (seen in `identity_reads_what_git_says`).
        let script = "#!/bin/bash\nfor f in /dev/fd/*; do n=${f##*/}; \
                      [ \"$n\" -gt 2 ] && [ \"$n\" -lt 200 ] && eval \"exec $n>&-\"; done\n\
                      sleep 30 &\necho done\n";
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = Instant::now();
        let got = output(
            fake.to_str().unwrap(),
            tmp.path(),
            &["status"],
            Duration::from_secs(120),
        );
        assert_eq!(got, None);
        assert!(
            start.elapsed() < Duration::from_secs(25),
            "{:?}",
            start.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn identity_reads_what_git_says() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("git");
        // A fake git: answers by the subcommand after the hygiene arguments (`--no-pager`, `-c`,
        // `--git-dir`, `--work-tree`).
        let script = "#!/bin/sh\nwhile :; do case \"$1\" in -c) shift 2 ;; -*) shift ;; *) break ;; esac; done\ncase \"$*\" in\n\
            'symbolic-ref --short -q HEAD') echo feature/x ;;\n\
            'rev-parse -q --verify HEAD') echo abc123 ;;\n\
            'remote get-url origin') exit 2 ;;\n\
            'remote') printf -- '--evil\\nupstream\\n' ;;\n\
            'remote get-url upstream') echo git@GitHub.com:Acme/billing.git ;;\n\
            *) exit 1 ;;\nesac\n";
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Not the product deadline: this test checks what git says, and five fake shells under
        // machine load can outlast 2 s (the deadline itself is `a_git_past_the_deadline_…`).
        let generous = Duration::from_secs(30);
        let id = identity_with(fake.to_str().unwrap(), tmp.path(), generous).unwrap();
        assert_eq!(id.repository, "repo:github.com/Acme/billing");
        assert_eq!(id.label, "Acme/billing");
        assert_eq!(id.branch.as_deref(), Some("feature/x"));
        assert_eq!(id.head.as_deref(), Some("abc123"));
        assert_eq!(id.default_branch, None);
        assert_eq!(id.forge().as_deref(), Some("forge:github.com"));
        assert_eq!(
            id.branch_key().as_deref(),
            Some("branch:github.com/Acme/billing@feature/x")
        );
        let batch = identity_batch(&id, Some("s1"), 7);
        let edges: Vec<(&str, Relation, &str)> = (batch.edges.iter())
            .map(|e| (e.src_key.as_str(), e.relation, e.dst_key.as_str()))
            .collect();
        assert_eq!(
            edges,
            [
                (
                    "branch:github.com/Acme/billing@feature/x",
                    Relation::InRepository,
                    "repo:github.com/Acme/billing"
                ),
                (
                    "repo:github.com/Acme/billing",
                    Relation::HostedOn,
                    "forge:github.com"
                ),
                (
                    "ses:s1",
                    Relation::WorksOn,
                    "branch:github.com/Acme/billing@feature/x"
                ),
                ("ses:s1", Relation::WorksOn, "repo:github.com/Acme/billing"),
            ]
        );
        let repo = batch.nodes.iter().find(|n| n.kind == NodeKind::Repository);
        assert_eq!(
            repo.unwrap().extra,
            serde_json::json!({ "remote": "github.com/Acme/billing" })
        );
    }

    /// T106-003: a branch's base is the branch it was made from, else the default branch.
    #[test]
    fn a_branch_knows_what_it_was_made_from() {
        let tmp = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(tmp.path())
                .env("HOME", tmp.path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
        };
        let base = || {
            let id = identity_with("git", tmp.path(), Duration::from_secs(30)).unwrap();
            let batch = identity_batch(&id, None, 7);
            let branch = batch.nodes.iter().find(|n| n.kind == NodeKind::Branch);
            let of = branch.unwrap().extra.get("base").cloned();
            of.map(|b| b.as_str().unwrap().to_owned())
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        assert_eq!(base(), None, "main came from nothing");
        for (make, from) in [
            (&["switch", "-q", "-c", "feat/a"][..], Some("main")),
            (&["checkout", "-q", "-b", "feat/b"], Some("feat/a")),
            (&["switch", "-q", "-c", "fix/c", "main"], Some("main")),
            // a commit is no branch, and this clone knows no default one
            (&["switch", "-q", "-c", "fix/d", "HEAD~0"], None),
        ] {
            git(make);
            assert_eq!(base().as_deref(), from, "{make:?}");
        }
        git(&["update-ref", "refs/remotes/origin/main", "main"]);
        git(&[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ]);
        assert_eq!(base().as_deref(), Some("main"), "the default branch");
        git(&["switch", "-q", "-c", "fix/e", "--no-track", "origin/main"]);
        assert_eq!(base().as_deref(), Some("main"));
        git(&["switch", "-q", "main"]);
        assert_eq!(base(), None, "the default branch has none");
    }

    /// T109-002: a chat's work ended on the branch of its last commit, whatever is checked out.
    #[test]
    fn t109_002_a_chats_work_ended_where_its_last_commit_was_made() {
        let tmp = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(tmp.path())
                .env("HOME", tmp.path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let commit = |what: &str| {
            git(&["commit", "-q", "--allow-empty", "-m", what]);
            git(&["rev-parse", "HEAD"])
        };
        let ended = |commits: &[&String]| {
            let id = identity_with("git", tmp.path(), Duration::from_secs(30)).unwrap();
            let commits: Vec<String> = commits.iter().map(|c| (*c).clone()).collect();
            let e = ended_on(tmp.path(), &id, &commits);
            (e.branch.unwrap(), e.base, e.head.unwrap())
        };
        let on = |branch: &str, base: Option<&str>, head: &String| {
            (branch.to_owned(), base.map(str::to_owned), head.clone())
        };
        git(&["init", "-q", "-b", "main"]);
        let first = commit("one");
        assert_eq!(ended(&[&first]), on("main", None, &first), "never moved");
        git(&["switch", "-q", "-c", "14-order"]);
        assert_eq!(
            ended(&[]),
            on("14-order", Some("main"), &first),
            "no commit"
        );
        let a = commit("a");
        git(&["switch", "-q", "main"]);
        assert_eq!(ended(&[&a]), on("14-order", Some("main"), &a));
        // Merged since, and other work after it: neither moves the chat.
        git(&["merge", "-q", "--ff-only", "14-order"]);
        let other = commit("other");
        assert_eq!(ended(&[&a]), on("14-order", Some("main"), &a));
        // Two branches: the last commit's.
        git(&["switch", "-q", "-c", "15-tax"]);
        let b = commit("b");
        git(&["switch", "-q", "14-order"]);
        assert_eq!(ended(&[&a, &b]), on("15-tax", Some("main"), &b));
        // A branch renamed after it.
        git(&["switch", "-q", "15-tax"]);
        git(&["branch", "-m", "15-vat"]);
        assert_eq!(ended(&[&b]).0, "15-vat");
        // Made with no branch, and unknown to this folder's reflog: the one checked out.
        git(&["checkout", "-q", "--detach"]);
        let loose = commit("loose");
        git(&["switch", "-q", "14-order"]);
        assert_eq!(ended(&[&loose]), on("14-order", Some("main"), &loose));
        let unknown = "a".repeat(40);
        assert_eq!(ended(&[&unknown]), on("14-order", Some("main"), &unknown));
        assert_eq!(ended(&[&first, &other]).0, "main");
    }

    fn email(name: &str) -> String {
        let local: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(20)
            .collect();
        format!("{}@example.com", local.to_ascii_lowercase())
    }

    /// A repository in `dir` with one commit per `(name, day)`, oldest first.
    fn history_of(dir: &Path, commits: &[(&str, &str)]) {
        let git = |args: &[&str], name: &str, day: &str| {
            let out = std::process::Command::new("git")
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(dir)
                .env("HOME", dir)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", name)
                .env("GIT_AUTHOR_EMAIL", email(name))
                .env("GIT_COMMITTER_NAME", "c")
                .env("GIT_COMMITTER_EMAIL", "c@example.com")
                .env("GIT_AUTHOR_DATE", format!("{day}T12:00:00Z"))
                .env("GIT_COMMITTER_DATE", format!("{day}T12:00:00Z"))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-q", "-b", "main"], "x", "2026-01-01");
        for (name, day) in commits {
            git(&["commit", "-q", "--allow-empty", "-m", "c"], name, day);
        }
    }

    #[test]
    fn an_author_name_that_is_an_address_is_not_kept() {
        for (name, shown) in [
            ("ci@corp.example", "ci@…"),
            ("Ann <ann@corp.example>", "Ann ann@…"),
            ("Ann Lee", "Ann Lee"),
            ("a@b", "a@b"),
        ] {
            assert_eq!(hide_address(name), shown);
        }
        let tmp = tempfile::tempdir().unwrap();
        history_of(
            tmp.path(),
            &[("ci@corp.example", "2026-12-01"), ("Ann", "2026-12-02")],
        );
        let a = authors_with("git", tmp.path(), Duration::from_secs(30)).unwrap();
        let names: Vec<_> = a.people.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Ann", "ci@…"]);
        assert!(!format!("{a:?}").contains("corp.example"));
    }

    #[test]
    fn authors_of_a_history() {
        let generous = Duration::from_secs(30);
        let tmp = tempfile::tempdir().unwrap();
        // No commits yet: an empty list; not a repository: nothing.
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        history_of(&empty, &[]);
        assert_eq!(
            authors_with("git", &empty, generous),
            Some(Authors::default())
        );
        let none = tmp.path().join("none");
        std::fs::create_dir_all(&none).unwrap();
        assert_eq!(authors_with("git", &none, generous), None);
        // One author.
        let one = tmp.path().join("one");
        std::fs::create_dir_all(&one).unwrap();
        history_of(&one, &[("Ann", "2026-12-01"), ("Ann", "2026-12-19")]);
        let a = authors_with("git", &one, generous).unwrap();
        assert_eq!(
            a.people,
            [Author {
                name: "Ann".into(),
                commits: 2,
                last: "2026-12-19".into()
            }]
        );
        assert_eq!(
            (a.commits, a.more, a.capped, a.shallow),
            (2, 0, false, false)
        );
        // Forty, by the last day then commits; a `.mailmap` folds two spellings; a hostile name.
        let many = tmp.path().join("many");
        std::fs::create_dir_all(&many).unwrap();
        let names: Vec<String> = (0..40).map(|i| format!("Person {i:02}")).collect();
        let hostile = format!("Eve\u{202e}gnp.exe {}", "x".repeat(300));
        let mut commits: Vec<(&str, &str)> =
            names.iter().map(|n| (n.as_str(), "2026-11-01")).collect();
        commits.extend([
            ("Bob Old", "2026-12-02"),
            ("Bob", "2026-12-03"),
            (hostile.as_str(), "2026-12-04"),
            ("Person 07", "2026-11-01"),
        ]);
        history_of(&many, &commits);
        std::fs::write(
            many.join(".mailmap"),
            "Bob <bob@example.com> <bobold@example.com>\n",
        )
        .unwrap();
        let a = authors_with("git", &many, generous).unwrap();
        assert_eq!(a.people.len(), 42, "{:?}", a.people);
        assert!(a.people[0].name.starts_with("Eve\u{202e}"));
        assert_eq!(a.people[0].name.chars().count(), AUTHOR_NAME_MAX);
        assert_eq!((a.people[1].name.as_str(), a.people[1].commits), ("Bob", 2));
        assert_eq!(
            (a.people[2].name.as_str(), a.people[2].commits),
            ("Person 07", 2)
        );
        assert!(
            a.people
                .iter()
                .all(|p| !p.name.contains('\n') && !p.name.contains('@'))
        );
        let text = serde_json::to_string(&a).unwrap();
        assert!(!text.contains("example.com"), "{text}");
        // A shallow clone says so and counts only its own commits.
        let shallow = tmp.path().join("shallow");
        let out = std::process::Command::new("git")
            .args(["clone", "-q", "--depth", "1"])
            .arg(format!("file://{}", one.display()))
            .arg(&shallow)
            .env("HOME", tmp.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let a = authors_with("git", &shallow, generous).unwrap();
        assert!(a.shallow);
        assert_eq!(a.commits, 1);
    }

    /// The e-mail is never asked of git: no placeholder for it in the one format.
    #[test]
    fn the_authors_format_holds_no_email() {
        for p in ["%ae", "%aE", "%ce", "%cE", "%al", "%aL"] {
            assert!(!AUTHORS_FORMAT.contains(p), "{p}");
        }
    }

    #[test]
    fn absent_program_is_none() {
        let dir = std::env::temp_dir();
        assert!(run("/nonexistent/hae-no-git", &dir, DEADLINE).is_none());
    }
}
