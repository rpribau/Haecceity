//! Git commits (§3.1, F13, F14) and the repository identity (KNOWLEDGE-CORE-2.md §4.2, TK1):
//! read-only commands only, built by [`crate::safe_git`] (T49-001: no system or global config,
//! a cleared environment, every fixed-name program key overridden, refused when the repository's
//! config names a program), a 2 s deadline and a 4 MiB stdout cap. `git` absent, a non-zero exit (128: not a repository), a
//! timeout or unreadable output → nothing, no error. The author is kept only as 8 hex digits of
//! its SHA-256 (no names stored). No node holds an absolute path: a `Repository`'s `extra` holds
//! the normalised remote only, and a local remote or none is a hash (`repo:local/<16 hex>`).

use super::{ExtractConfig, cap, det_edge, det_node};
use crate::types::{Batch, Evidence, NodeKind, Relation};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) const DEADLINE: Duration = Duration::from_secs(2);
pub(crate) const STDOUT_CAP: u64 = 4 * 1024 * 1024;
pub(crate) const COMMITS: u32 = 500;

/// The commits of the last [`COMMITS`] and their `touches` edges to walked files; the
/// repository's `Repository`, `Forge` and current `Branch` and every commit `in_repository`.
pub(crate) fn commits(cfg: &ExtractConfig, walked: &HashSet<&str>, batch: &mut Batch) {
    let Some(out) = run("git", &cfg.root, DEADLINE) else {
        return;
    };
    let commits = parse(&out);
    let repo = identity_with("git", &cfg.root, DEADLINE);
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
        batch.nodes.push(det_node(
            &key,
            NodeKind::Commit,
            &cap(&cfg.scrub(&c.subject), 100),
            &cap(&cfg.scrub(c.body.trim()), 300),
            "git",
            evidence.clone(),
            c.time,
            serde_json::json!({ "author": &author[..8] }),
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
            batch.edges.push(det_edge(
                &key,
                &format!("file:{path}"),
                Relation::Touches,
                "git",
                evidence.clone(),
                c.time,
            ));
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
/// deadline). At most five commands, one 2 s deadline for all of them.
pub fn identity(root: &Path) -> Option<Identity> {
    identity_with("git", root, DEADLINE)
}

pub(crate) fn identity_with(program: &str, root: &Path, deadline: Duration) -> Option<Identity> {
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
        return None;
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
            format!("repo:local/{}", crate::registry::project_hash(root)),
            folder(),
            None,
        ),
    };
    let default_branch = git(&["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"])
        .map(|b| b.strip_prefix("origin/").unwrap_or(&b).to_owned());
    if expired.get() {
        return None;
    }
    Some(Identity {
        repository,
        label: cap(&label, 100),
        remote,
        branch: branch.map(|b| cap(&b, 100)),
        head,
        default_branch,
    })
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
        let extra = match &id.head {
            Some(head) => serde_json::json!({ "head": head }),
            None => serde_json::json!({}),
        };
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
        "--name-only",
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
    let mut child = command(program, root, args)?.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        // Past the cap the rest is drained so git does not block on a full pipe.
        let mut limited = stdout.take(STDOUT_CAP);
        let _ = limited.read_to_end(&mut buf);
        let _ = std::io::copy(&mut limited.into_inner(), &mut std::io::sink());
        buf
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
    let buf = reader.join().ok()?;
    if !status?.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Commit {
    pub sha: String,
    pub time: u64,
    pub author: String,
    pub subject: String,
    pub body: String,
    pub files: Vec<String>,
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
            last.files = chunk[..header_start]
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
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

    #[test]
    fn absent_program_is_none() {
        let dir = std::env::temp_dir();
        assert!(run("/nonexistent/hae-no-git", &dir, DEADLINE).is_none());
    }
}
