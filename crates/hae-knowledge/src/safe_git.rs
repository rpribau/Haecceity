//! The one builder of every `git` command Haecceity runs on a repository it does not own (T49-001):
//! the knowledge build and identity reads, `/diff`, `/review`, `/security-review` and the team
//! clone, and the environment of every plan-mode `bash` child ([`Scope::Person`]: the person's
//! git, run read-only). One decision ([`prepare`]) for all of them: the check reads the
//! repository git is then pinned to, never a guess at git's discovery (T49-009).
//!
//! No repository or system config that names a program takes effect, as a class:
//!
//! - the repository's own config (`config`, `config.worktree`, a linked worktree's common
//!   directory) is read before git runs; any key off [`SAFE_CONFIG`] (data only) and off the keys
//!   this builder overrides ([`NEUTRALISED`]) refuses the command: filters, diff and merge
//!   drivers, textconv, `diff.external`, aliases, `include`/`includeIf`, credential helpers,
//!   `core.sshCommand`, `core.gitProxy`, `core.askPass`, `core.attributesFile`,
//!   `remote.*.uploadpack`/`receivepack`/`vcs`, `uploadpack.*`, `core.alternateRefsCommand`,
//!   `interactive.diffFilter`, `difftool`/`mergetool`, `protocol.*`, `safe.*`, and every key git
//!   adds later; each submodule's own config is read the same way (T49-013);
//! - the system config is never read (`GIT_CONFIG_NOSYSTEM`, `GIT_ATTR_NOSYSTEM`); with
//!   [`Scope::Isolated`] neither is the global one (`GIT_CONFIG_GLOBAL=/dev/null`) and the
//!   environment is cleared to `PATH`; [`Scope::Team`] does not read it either (T134-005: a list
//!   of keys switched off cannot cover what a config file can name), but takes the few network
//!   settings of [`PERSONS_NETWORK`] out of it, and keeps the environment without the inherited
//!   `GIT_*` variables that move git to another repository or inject config;
//! - every program key with a fixed name is overridden at command scope ([`OVERRIDES`], as `-c`
//!   arguments and through `GIT_CONFIG_COUNT`, both of which outrank every file; git ≥
//!   [`MIN_GIT`], checked once): pager, fsmonitor, hooks, editors, signature verification and
//!   signing, auto-gc; `--no-pager`;
//! - the repository is decided here ([`locate`]) and pinned (`--git-dir`, `--work-tree`,
//!   `GIT_DIR`, `GIT_WORK_TREE`, `GIT_CEILING_DIRECTORIES`): a folder laid out as a repository,
//!   a `.git` git would skip, or a nested repository is never used behind the check.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use hae_config::child::Class;

/// Whose configuration besides the command line git reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Nothing: no system or global config, an environment of `PATH` only. Every read of a
    /// project's repository.
    Isolated,
    /// The person's environment, no global or system config: the team clone's local commands. The
    /// team clone is a repository Haecceity made under its data folder. Only the folder
    /// itself is a repository (no climbing: `clone` runs in the clone's parent). It cannot read
    /// the forge sign-in ([`Class::TeamGit`]).
    Team,
    /// [`Scope::Team`] for the commands that reach the remote: with [`PERSONS_NETWORK`] of the
    /// person's global config. Apart, since reading it costs a process and a sync runs many commands.
    TeamRemote,
    /// [`Scope::TeamRemote`] for the commands that answer a forge with the sign-in: an address is
    /// rewritten to `https://` only, so no `ssh` and no hook of a local repository runs beside it.
    TeamSignedIn,
    /// The person's own `git` in plan mode (`bash`): their global config and environment, no
    /// system config, the repository pinned and the overrides set through the environment
    /// ([`prepare`]'s `env`; a shell takes no `-c`).
    Person,
}

/// Repository config keys that hold data only (T40-004, T49-013): they name no program, read no
/// file outside the repository and lead to no other repository. `*` is any key of the section;
/// `section.sub` names one subsection. The ordinary layouts git writes itself are here: a
/// submodule (`submodule.*`), a sparse checkout, a partial clone (`remote.*.promisor`,
/// `partialclonefilter`, `extensions.partialclone`), reftable (`extensions.refstorage`),
/// worktrees, and the common settings (`rerere`, `fetch`, `merge.conflictstyle`,
/// `maintenance`, `gc`, …). Anything not listed, here or in [`NEUTRALISED`], refuses with its
/// name (a key git adds later included).
pub const SAFE_CONFIG: &[(&str, &str)] = &[
    ("core", "repositoryformatversion"),
    ("core", "filemode"),
    ("core", "bare"),
    ("core", "logallrefupdates"),
    ("core", "ignorecase"),
    ("core", "precomposeunicode"),
    ("core", "symlinks"),
    ("core", "autocrlf"),
    ("core", "eol"),
    ("core", "safecrlf"),
    ("core", "quotepath"),
    ("core", "checkstat"),
    ("core", "trustctime"),
    ("core", "abbrev"),
    ("core", "sparsecheckout"),
    ("core", "sparsecheckoutcone"),
    ("core", "untrackedcache"),
    ("core", "splitindex"),
    ("core", "commitgraph"),
    ("core", "multipackindex"),
    ("core", "preloadindex"),
    ("core", "fscache"),
    ("core", "longpaths"),
    ("core", "compression"),
    ("core", "loosecompression"),
    ("core", "bigfilethreshold"),
    ("core", "whitespace"),
    ("core", "warnambiguousrefs"),
    ("core", "sharedrepository"),
    ("core", "commentchar"),
    ("core", "filesreflocktimeout"),
    ("core", "packedrefstimeout"),
    ("remote", "url"),
    ("remote", "pushurl"),
    ("remote", "fetch"),
    ("remote", "push"),
    ("remote", "tagopt"),
    ("remote", "prune"),
    ("remote", "prunetags"),
    ("remote", "mirror"),
    ("remote", "gh-resolved"),
    ("remote", "promisor"),
    ("remote", "partialclonefilter"),
    ("remote", "skipdefaultupdate"),
    ("remote", "skipfetchall"),
    ("remote", "followremotehead"),
    ("branch", "*"),
    ("user", "*"),
    ("pull", "*"),
    ("push", "*"),
    ("lfs", "*"),
    ("init", "defaultbranch"),
    ("extensions", "worktreeconfig"),
    ("extensions", "objectformat"),
    ("extensions", "refstorage"),
    ("extensions", "partialclone"),
    ("extensions", "preciousobjects"),
    ("extensions", "noop"),
    ("submodule", "url"),
    ("submodule", "active"),
    ("submodule", "path"),
    ("submodule", "branch"),
    ("submodule", "ignore"),
    ("submodule", "shallow"),
    ("submodule", "fetchrecursesubmodules"),
    ("rerere", "*"),
    ("fetch", "*"),
    ("merge", "conflictstyle"),
    ("merge", "ff"),
    ("merge", "log"),
    ("merge", "renames"),
    ("merge", "renamelimit"),
    ("merge", "directoryrenames"),
    ("merge", "autostash"),
    ("maintenance", "*"),
    ("gc", "*"),
    ("index", "*"),
    ("feature", "*"),
    ("pack", "*"),
    ("repack", "*"),
    ("status", "*"),
    ("color", "*"),
    ("column", "*"),
    ("advice", "*"),
    ("rebase", "autosquash"),
    ("rebase", "autostash"),
    ("rebase", "updaterefs"),
    ("checkout", "defaultremote"),
    ("worktree", "guessremote"),
    ("tag", "sort"),
    ("transfer", "fsckobjects"),
    ("commit", "cleanup"),
    ("commit", "verbose"),
    ("commit", "status"),
    ("diff", "algorithm"),
    ("diff", "renames"),
    ("diff", "renamelimit"),
    ("diff", "colormoved"),
    ("diff", "mnemonicprefix"),
    ("diff", "noprefix"),
    ("diff", "submodule"),
    ("diff", "ignoresubmodules"),
    // A named diff driver's data; its `textconv` is [`NAMED_PROGRAMS`], its `command` refused.
    ("diff", "xfuncname"),
    ("diff", "funcname"),
    ("diff", "wordregex"),
    ("diff", "binary"),
    ("merge", "name"),
    ("merge", "recursive"),
    ("diff", "indentheuristic"),
    ("diff", "context"),
];

/// Repository keys that may run a program but that every command of this builder switches off
/// ([`OVERRIDES`], `--no-pager`), so a repository that sets them still gets its git commands:
/// they are neutralised, not refused.
pub const NEUTRALISED: &[(&str, &str)] = &[
    ("core", "pager"),
    ("core", "fsmonitor"),
    ("core", "hookspath"),
    ("pager", "*"),
    ("log", "*"),
    ("gpg", "*"),
    ("commit", "gpgsign"),
    ("tag", "gpgsign"),
    ("merge", "verifysignatures"),
];

/// Command-scope settings on every command: each program key git reads under a fixed name, and
/// submodules left alone (`git status`/`diff` would otherwise run git in each of them).
pub const OVERRIDES: &[(&str, &str)] = &[
    ("core.fsmonitor", "false"),
    ("core.hooksPath", "/dev/null"),
    ("core.pager", "cat"),
    ("core.editor", "false"),
    ("sequence.editor", "false"),
    ("log.showSignature", "false"),
    ("gpg.program", "false"),
    ("gpg.openpgp.program", "false"),
    ("gpg.x509.program", "false"),
    ("gpg.ssh.program", "false"),
    ("gpg.ssh.defaultKeyCommand", "false"),
    ("commit.gpgSign", "false"),
    ("tag.gpgSign", "false"),
    ("merge.verifySignatures", "false"),
    ("submodule.recurse", "false"),
    ("diff.ignoreSubmodules", "all"),
    ("status.submoduleSummary", "false"),
    ("safe.bareRepository", "explicit"),
    ("gc.auto", "0"),
    ("maintenance.auto", "false"),
    ("core.quotePath", "false"),
    // git-lfs's filter runs nothing: an empty command is no filter, and `required` off so git
    // does not stop on it (a changed LFS file may show as modified).
    ("filter.lfs.clean", ""),
    ("filter.lfs.smudge", ""),
    ("filter.lfs.process", ""),
    ("filter.lfs.required", "false"),
];

/// [`Scope::Isolated`] only: the person's helpers are not wanted for a read of a project.
const ISOLATED_OVERRIDES: &[(&str, &str)] = &[
    ("credential.helper", ""),
    ("core.askPass", ""),
    ("protocol.allow", "never"),
];

/// [`Scope::Team`] only (T48-020): the team clone's credentials are Haecceity's askpass alone; the
/// empty value resets the list, so the person's helpers neither answer nor store the forge token.
const TEAM_OVERRIDES: &[(&str, &str)] = &[
    ("credential.helper", ""),
    // R5 (T58-003): a forge never tells git where to go; the private root stays with one host.
    ("http.followRedirects", "false"),
    // T134-005: git reads its default attributes file without any config, and copies its templates
    // (hooks, a config) into a new clone; a global ignore could leave a team file out of a commit.
    ("core.attributesFile", "/dev/null"),
    ("core.excludesFile", "/dev/null"),
    ("init.templateDir", ""),
];

/// T134-005: what the team clone takes from the person's global git config (section, key; also per
/// address, `http.<url>.<key>`): data that says how to reach the forge. None names a program, and
/// none turns the certificate check off (`http.sslVerify` is not here). Of `url.<base>.insteadOf`
/// see [`persons_network`]. The bool: the value is a file, taken only as a path (a `pkcs11:` name
/// makes the TLS library load a module).
const PERSONS_NETWORK: &[(&str, &str, bool)] = &[
    ("http", "proxy", false),
    ("http", "proxyauthmethod", false),
    ("http", "proxysslcainfo", true),
    ("http", "proxysslcert", true),
    ("http", "proxysslkey", true),
    ("http", "sslcainfo", true),
    ("http", "sslcapath", true),
    ("http", "sslcert", true),
    ("http", "sslkey", true),
    ("http", "sslbackend", false),
    ("http", "schannelcheckrevoke", false),
    ("http", "schannelusesslcainfo", false),
    ("http", "pinnedpubkey", false),
    ("http", "version", false),
    ("http", "postbuffer", false),
    ("url", "insteadof", false),
    ("url", "pushinsteadof", false),
];

/// [`PERSONS_NETWORK`] in the person's global config and what it includes, in git's order, as git
/// itself lists it (`git config` runs no program). With the sign-in, an address is rewritten to
/// another `https://` one only: git's askpass answers for the one host, but `ssh` runs what
/// `~/.ssh/config` names and a local repository its own hooks.
fn persons_network(scope: Scope) -> Result<Vec<(String, String)>, String> {
    let mut command = hae_config::child::std_command_as("git", Class::TeamGit);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .args(["--no-pager", "config", "--list", "-z", "--show-origin"])
        .args(["--show-scope", "--includes"])
        .current_dir(std::env::temp_dir())
        // No repository, whatever a command left in the temporary folder.
        .env("GIT_DIR", "/nonexistent")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null());
    let out = (command.output()).map_err(|e| format!("git cannot list your git config ({e})"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git does not read your git config: {}", why.trim()));
    }
    let entries = entries(&out.stdout).into_iter();
    Ok(entries
        .filter(|(from, e)| from == "global" && network(e, scope))
        .map(|(_, e)| (e.name(), e.value))
        .collect())
}

/// Whether the team clone's git in `scope` takes this key of the person's.
fn network(e: &Entry, scope: Scope) -> bool {
    let path = e.value.starts_with('~') || Path::new(&e.value).is_absolute();
    let listed = PERSONS_NETWORK
        .iter()
        .any(|(s, k, file)| *s == e.section && *k == e.key && (!file || path));
    let https = || (e.sub.as_deref()).is_some_and(|base| base.starts_with("https://"));
    listed && (e.section != "url" || scope == Scope::TeamRemote || https())
}

/// The oldest git Haecceity runs (T49-010): 2.31 is the first that reads `GIT_CONFIG_COUNT`, the
/// only form the overrides can take for a `git` a shell starts ([`Scope::Person`]). Commands
/// built here pass them as `-c` as well, which every git reads. Checked once per process
/// ([`git_version`]); below it every builder refuses, with the version named.
pub const MIN_GIT: (u32, u32) = (2, 31);

/// `Ok` when the `git` on `PATH` is [`MIN_GIT`] or newer; asked once per process.
pub fn git_version() -> Result<(), String> {
    static CHECKED: OnceLock<Result<(), String>> = OnceLock::new();
    CHECKED
        .get_or_init(|| {
            let out = hae_config::child::std_command("git")
                .arg("--version")
                .current_dir(std::env::temp_dir())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .map_err(|e| format!("git cannot run here ({e})"))?;
            let text = String::from_utf8_lossy(&out.stdout);
            let found = parse_version(&text)
                .ok_or_else(|| format!("`git --version` said {:?}", text.trim()))?;
            if found < MIN_GIT {
                return Err(format!(
                    "git {}.{} is older than {}.{}, the oldest git hae runs on a \
                     repository it does not own; update git",
                    found.0, found.1, MIN_GIT.0, MIN_GIT.1
                ));
            }
            Ok(())
        })
        .clone()
}

/// `(major, minor)` of `git version 2.39.3 (Apple Git-146)` and the like.
fn parse_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text
        .trim()
        .strip_prefix("git version ")?
        .split(|c: char| !c.is_ascii_digit());
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// The repository every command for a folder uses, decided here and pinned with `--git-dir`,
/// `--work-tree` and `GIT_DIR`/`GIT_WORK_TREE` (T49-009): git's own discovery never runs, so a
/// `.git` git would skip, a folder laid out as a repository or a nested repository is never
/// taken behind the check's back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The folder holding `.git`: the work tree.
    pub top: PathBuf,
    /// The repository folder: `.git` itself, or where a `.git` file points.
    pub git_dir: PathBuf,
}

/// The repository for `dir`: the nearest folder at or above it holding a `.git` (a folder, a
/// file `gitdir: <path>`, anything else that exists is refused), `climb: false` only `dir`
/// itself. `Ok(None)`: no `.git`, so no repository (git is then pinned to the missing
/// `<dir>/.git` and fails, whatever the folders around hold).
pub fn locate(dir: &Path, climb: bool) -> Result<Option<Repository>, String> {
    locate_as(dir, climb, Class::Model)
}

/// [`locate`], reading the repository's config with a child of `class` (T60: the team clone is
/// unreadable to a `Model` child, so the team's own checks read it as `EngineGit`).
fn locate_as(dir: &Path, climb: bool, class: Class) -> Result<Option<Repository>, String> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let mut folders = dir.ancestors();
    let found = if climb {
        folders.find(|d| d.join(".git").symlink_metadata().is_ok())
    } else {
        folders
            .next()
            .filter(|d| d.join(".git").symlink_metadata().is_ok())
    };
    let Some(top) = found else {
        return Ok(None);
    };
    let dot = top.join(".git");
    let meta = dot
        .symlink_metadata()
        .map_err(|e| format!("{} cannot be read ({e})", dot.display()))?;
    let named = if meta.is_file() {
        let Some(path) = std::fs::read_to_string(&dot)
            .ok()
            .and_then(|t| Some(t.strip_prefix("gitdir:")?.trim().to_owned()))
        else {
            return Err(format!("{} cannot be read", dot.display()));
        };
        top.join(path)
    } else {
        dot.clone()
    };
    let git_dir = named
        .canonicalize()
        .map_err(|_| format!("{} names a repository that is not there", dot.display()))?;
    let top = top.to_path_buf();
    // T49-011: the object store read must be the project's, or one git itself linked here.
    if !git_dir.starts_with(&top) && !linked_by_git(&dot, &git_dir, &top, class) {
        return Err(format!(
            "`.git` names a repository outside the project ({}); hae reads only a \
             repository inside it, or a worktree or submodule git linked to it",
            git_dir.display()
        ));
    }
    let common = match std::fs::read_to_string(git_dir.join("commondir")) {
        Err(_) => None,
        Ok(text) => {
            let common = git_dir.join(text.trim()).canonicalize().ok();
            // Only a worktree git made: `<common>/worktrees/<name>` is this git directory.
            match common {
                Some(common) if git_dir.parent() == Some(common.join("worktrees").as_path()) => {
                    Some(common)
                }
                _ => {
                    return Err(format!(
                        "{}/commondir names another repository, and this is not a worktree of it",
                        git_dir.display()
                    ));
                }
            }
        }
    };
    let roots: Vec<&Path> = [
        Some(top.as_path()),
        Some(git_dir.as_path()),
        common.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let within = |p: &Path| roots.iter().any(|r| p.starts_with(r));
    if let Some(worktree) = config_value(&git_dir.join("config"), "core", "worktree", class)
        .or_else(|| config_value(&git_dir.join("config.worktree"), "core", "worktree", class))
        && git_dir.join(&worktree).canonicalize().ok().as_deref() != Some(top.as_path())
    {
        return Err(format!(
            "the repository's core.worktree ({worktree}) is not the project's folder"
        ));
    }
    for dir in [Some(&git_dir), common.as_ref()].into_iter().flatten() {
        // T49-020: git follows an alternate's own alternates; so does this walk, to the end
        // (git stops at five levels; a deeper chain is refused here, not cut).
        let mut stores = vec![(dir.join("objects"), 0)];
        while let Some((objects, depth)) = stores.pop() {
            let Ok(text) = std::fs::read_to_string(objects.join("info/alternates")) else {
                continue;
            };
            for line in text.lines().map(str::trim) {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let real = objects.join(line).canonicalize();
                let Some(real) = real.ok().filter(|r| within(r)) else {
                    return Err(format!(
                        "the repository borrows objects from outside the project ({line})"
                    ));
                };
                if depth >= 5 {
                    return Err(format!(
                        "the repository's alternates go deeper than git reads ({line})"
                    ));
                }
                if let Some(link) = link_out(&real, &within) {
                    return Err(format!(
                        "{} is a link out of the project's repository",
                        link.display()
                    ));
                }
                stores.push((real, depth + 1));
            }
        }
        if let Some(link) = link_out(dir, &within) {
            return Err(format!(
                "{} is a link out of the project's repository",
                link.display()
            ));
        }
    }
    Ok(Some(Repository { top, git_dir }))
}

/// Whether a `.git` file's repository outside the project is one git linked to it (T49-011): a
/// worktree (`<git dir>/gitdir` names this `.git` and a `commondir` leads to the main repository)
/// or a submodule (the module's `core.worktree` is this folder). The other repository says so,
/// and a folder that only names it cannot write there.
fn linked_by_git(dot: &Path, git_dir: &Path, top: &Path, class: Class) -> bool {
    let dot = dot.canonicalize().ok();
    let back = std::fs::read_to_string(git_dir.join("gitdir"))
        .ok()
        .and_then(|t| git_dir.join(t.trim()).canonicalize().ok());
    let worktree = dot.is_some() && back == dot && git_dir.join("commondir").is_file();
    let submodule = config_value(&git_dir.join("config"), "core", "worktree", class)
        .and_then(|w| git_dir.join(w).canonicalize().ok())
        .is_some_and(|w| w == top);
    worktree || submodule
}

/// The first symbolic link under `dir` whose target is not `within` (a planted
/// `objects/pack/…` or `refs/heads/…` that reads another repository on the disk). Links that
/// point nowhere read nothing and pass.
fn link_out(dir: &Path, within: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut todo = vec![dir.to_path_buf()];
    while let Some(next) = todo.pop() {
        let Ok(read) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in read.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_symlink() {
                if let Ok(real) = path.canonicalize()
                    && !within(&real)
                {
                    return Some(path);
                }
            } else if kind.is_dir() {
                todo.push(path);
            }
        }
    }
    None
}

/// What a git command for a folder carries, from [`prepare`]: the arguments before the
/// subcommand and the environment (`None`: removed).
#[derive(Debug, Clone, Default)]
pub struct Prepared {
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, Option<OsString>)>,
}

/// The one decision behind every git Haecceity starts in a folder it does not own (T49-001,
/// T49-009, T49-010): the git version, the repository ([`locate`], pinned), its config checked
/// ([`repository_runs_program`]'s rule), and the overrides as `-c` arguments and as
/// `GIT_CONFIG_COUNT`. `Err` says why git does not run.
pub fn prepare(dir: &Path, scope: Scope, also: &[(&str, &str)]) -> Result<Prepared, String> {
    git_version()?;
    let allowed: Vec<(&str, &str)> = NEUTRALISED.iter().chain(also).copied().collect();
    let class = class_of(scope);
    let remote = matches!(scope, Scope::TeamRemote | Scope::TeamSignedIn);
    let team = remote || scope == Scope::Team;
    let repository = locate_as(dir, !team, class)?;
    let named = match &repository {
        Some(found) => config_check(found, &allowed, class).map_err(|key| {
            format!(
                "the repository's git config sets `{key}`, which can run a program; \
                 hae does not run git here"
            )
        })?,
        None => Vec::new(),
    };
    let mut out = Prepared::default();
    if scope != Scope::Isolated {
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text.starts_with("GIT_") && !TEAM_INHERITED.contains(&text.as_ref()) {
                out.env.push((name, None));
            }
        }
    }
    if scope != Scope::Person {
        out.env
            .push(("GIT_CONFIG_GLOBAL".into(), Some("/dev/null".into())));
    }
    let fixed = match scope {
        Scope::Isolated => [OVERRIDES, ISOLATED_OVERRIDES].concat(),
        Scope::Team | Scope::TeamRemote | Scope::TeamSignedIn => {
            [OVERRIDES, TEAM_OVERRIDES].concat()
        }
        Scope::Person => OVERRIDES.to_vec(),
    };
    // T49-016: every named filter, textconv and merge driver the repository defines, by the
    // exact name git listed.
    let settings: Vec<(&str, &str)> = fixed
        .into_iter()
        .chain(named.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .collect();
    // T49-012: what a commit id names is the object itself, never a replacement.
    for (k, v) in [
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_ATTR_NOSYSTEM", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
    ] {
        out.env.push((k.into(), Some(v.into())));
    }
    // In the environment only: a proxy's address may hold a password, and `ps` shows arguments.
    let network = match remote {
        true => persons_network(scope)?,
        false => Vec::new(),
    };
    let count = settings.len() + network.len();
    out.env
        .push(("GIT_CONFIG_COUNT".into(), Some(count.to_string().into())));
    out.args.push("--no-pager".into());
    out.args.push("--no-replace-objects".into());
    for (key, value) in &settings {
        out.args.push("-c".into());
        out.args.push(format!("{key}={value}").into());
    }
    let network = network.iter().map(|(k, v)| (k.as_str(), v.as_str()));
    for (i, (key, value)) in settings.iter().copied().chain(network).enumerate() {
        out.env
            .push((format!("GIT_CONFIG_KEY_{i}").into(), Some(key.into())));
        out.env
            .push((format!("GIT_CONFIG_VALUE_{i}").into(), Some(value.into())));
    }
    let pinned = match (&repository, scope) {
        (Some(found), _) => Some((found.git_dir.clone(), Some(found.top.clone()))),
        // The team clone's parent folder (`clone` makes the repository): no pin, no climbing.
        (None, _) if team => None,
        (None, _) => Some((dir.join(".git"), None)),
    };
    if let Some((git_dir, top)) = pinned {
        let mut flag = OsString::from("--git-dir=");
        flag.push(&git_dir);
        out.args.push(flag);
        out.env.push(("GIT_DIR".into(), Some(git_dir.into())));
        if let Some(top) = top {
            let mut flag = OsString::from("--work-tree=");
            flag.push(&top);
            out.args.push(flag);
            out.env.push(("GIT_WORK_TREE".into(), Some(top.into())));
        }
    }
    let base = repository.as_ref().map_or(dir, |r| r.top.as_path());
    if let Some(parent) = base.parent() {
        out.env
            .push(("GIT_CEILING_DIRECTORIES".into(), Some(parent.into())));
    }
    Ok(out)
}

/// SB0: whose git and the askpass it runs may read the forge sign-in, only the signed-in one's.
fn class_of(scope: Scope) -> Class {
    match scope {
        Scope::Team | Scope::TeamRemote => Class::TeamGit,
        Scope::TeamSignedIn => Class::EngineGit,
        Scope::Isolated | Scope::Person => Class::Model,
    }
}

/// `git` in `dir` as Haecceity runs it on a repository it does not own: [`prepare`]'s arguments
/// and environment (with [`Scope::Isolated`], on a cleared environment). `Err` says why git
/// does not run. `also` adds keys the caller switches off itself (`/diff`: `diff.*`, with
/// `--no-ext-diff --no-textconv`). The caller adds the subcommand and its arguments; stdin is
/// null, stdout and stderr piped.
pub fn command(dir: &Path, scope: Scope, also: &[(&str, &str)]) -> Result<Command, String> {
    command_with("git", dir, scope, also)
}

/// [`command`] with another program in place of `git` (tests: a fake git).
pub fn command_with(
    program: &str,
    dir: &Path,
    scope: Scope,
    also: &[(&str, &str)],
) -> Result<Command, String> {
    let prepared = prepare(dir, scope, also)?;
    let mut command = hae_config::child::std_command_as(program, class_of(scope));
    command.current_dir(dir);
    if scope == Scope::Isolated {
        command.env_clear();
        for keep in ["PATH", "SYSTEMROOT", "SystemRoot"] {
            if let Some(v) = std::env::var_os(keep) {
                command.env(keep, v);
            }
        }
    }
    for (name, value) in prepared.env {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command
        .args(prepared.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(command)
}

/// `GIT_*` variables the team clone keeps: the person's credentials (§5.2), from the environment
/// `hae` was started in, which no command can write. Everything else `GIT_*` is removed (another
/// repository, index or object store, a pager, an external diff, injected config).
const TEAM_INHERITED: &[&str] = &[
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "GIT_SSH_VARIANT",
    "GIT_ASKPASS",
];

/// The first reason `git` run from `dir` could run a program its repository names (T40-004),
/// for the repository [`locate`] decides (the one every builder pins): a config key off
/// [`SAFE_CONFIG`] and `allowed` in the repository's `config` or `config.worktree` (a linked
/// worktree's and its common directory's), submodules (each has its own config), or a config or
/// `.git` file it cannot read. `None` outside a repository. The person's global and system
/// configs are not read here.
pub fn repository_runs_program(dir: &Path, allowed: &[(&str, &str)]) -> Option<String> {
    match locate(dir, true) {
        Err(why) => Some(why),
        Ok(None) => None,
        Ok(Some(found)) => config_runs_program(&found, allowed),
    }
}

/// The git settings and hooks of the project at `dir` that would make the **person's** own git start a
/// program, by name, for the question before a terminal opens there (TERMINAL-PANE.md D7): the
/// check above, every key of it and not the first, less what only switches on something of git's
/// own or the person's (signing, `log.*`, a yes or no). Also the one hook `git status` starts
/// (T124-003), and the same of every repository the index holds, which `git status` enters.
/// `.git`: a repository, or a config file, hae does not read, so nobody can say.
pub fn programs_named(dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    named_in(dir, true, 0, &mut names);
    names.sort();
    names.dedup();
    names
}

/// The hook a `git status` that refreshes the index runs. The others do not run at a prompt, and
/// naming them would ask in every project that has a pre-commit hook.
const PROMPT_HOOK: &str = "post-index-change";

fn named_in(dir: &Path, climb: bool, depth: u8, names: &mut Vec<String>) {
    let found = match locate(dir, climb) {
        Err(_) => return names.push(".git".into()),
        Ok(None) => return,
        Ok(Some(found)) => found,
    };
    for path in config_files(&found.git_dir) {
        // Beside each config, a submodule's too.
        if path
            .parent()
            .is_some_and(|d| runs(&d.join("hooks").join(PROMPT_HOOK)))
        {
            names.push(format!("hooks/{PROMPT_HOOK}"));
        }
        if !path.exists() {
            continue;
        }
        let Ok(entries) = listed(&path, None, Class::Model) else {
            names.push(".git".to_owned());
            continue;
        };
        names.extend(
            entries
                .iter()
                .filter(|e| starts_program(e))
                .map(Entry::name),
        );
    }
    // A repository in the index keeps its own settings and hooks when its `.git` is a folder.
    let Some(nested) = gitlinks(&found) else {
        return names.push(".git".into());
    };
    for path in nested {
        let path = found.top.join(path);
        if !path.join(".git").exists() {
            continue;
        }
        if depth == 8 {
            return names.push(".git".into());
        }
        named_in(&path, false, depth + 1, names);
    }
}

/// Whether git would run the file as a hook.
fn runs(hook: &Path) -> bool {
    let Ok(meta) = hook.metadata() else {
        return false;
    };
    #[cfg(unix)]
    let runs = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let runs = true;
    meta.is_file() && runs
}

/// The folders of the repositories the index of `found` holds (mode 160000); `None` when git does
/// not list it. `ls-files` writes nothing, and the two programs it could start are switched off.
fn gitlinks(found: &Repository) -> Option<Vec<PathBuf>> {
    if !found.git_dir.join("index").exists() {
        return Some(Vec::new());
    }
    let mut command = hae_config::child::std_command_as("git", Class::Model);
    command
        .args(["--no-pager", "-c", "core.fsmonitor=false"])
        .args(["-c", "core.hooksPath=/dev/null", "--git-dir"])
        .arg(&found.git_dir)
        .arg("--work-tree")
        .arg(&found.top)
        .args(["ls-files", "--stage", "-z"])
        .current_dir(&found.top)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    if let Some(v) = std::env::var_os("PATH") {
        command.env("PATH", v);
    }
    let out = command.output().ok().filter(|o| o.status.success())?;
    // `<mode> <object> <stage>\t<path>`; a path that is not UTF-8 is read as git wrote it.
    let entries = out.stdout.split(|b| *b == 0);
    let paths = entries.filter_map(|e| {
        let at = e.iter().position(|b| *b == b'\t')?;
        e.starts_with(b"160000 ").then(|| path_of(&e[at + 1..]))
    });
    Some(paths.collect())
}

#[cfg(unix)]
fn path_of(bytes: &[u8]) -> PathBuf {
    let name: &std::ffi::OsStr = std::os::unix::ffi::OsStrExt::from_bytes(bytes);
    name.into()
}

#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

/// Whether the person's git may start a program for this key of a repository's config.
fn starts_program(e: &Entry) -> bool {
    let yes_or_no = matches!(
        e.value.to_ascii_lowercase().as_str(),
        "" | "true" | "false" | "yes" | "no" | "on" | "off" | "1" | "0"
    );
    match (e.section.as_str(), e.key.as_str()) {
        // A folder may be called `1` or `true` (T124-003); only no folder names no hook.
        ("core", "hookspath") => !matches!(e.value.as_str(), "" | "/dev/null"),
        // An empty value names nothing; `core.fsmonitor = true` is git's own watcher.
        ("core", "fsmonitor" | "pager") | ("pager", _) => !yes_or_no,
        ("core", "worktree") | ("log", _) | ("gpg", "format" | "mintrustlevel") => false,
        ("commit" | "tag", "gpgsign") | ("merge", "verifysignatures") => false,
        ("filter", "required") | ("diff", "cachetextconv") => false,
        ("filter", "clean" | "smudge" | "process") => !e.value.is_empty(),
        ("alias", _) => e.value.trim_start().starts_with('!'),
        _ => {
            e.sub.is_some()
                && NAMED_PROGRAMS
                    .iter()
                    .any(|(s, k, _)| *s == e.section && *k == e.key)
                || classify(std::slice::from_ref(e), &[]).is_err()
        }
    }
}

fn config_runs_program(found: &Repository, allowed: &[(&str, &str)]) -> Option<String> {
    config_check(found, allowed, Class::Model).err()
}

/// [`classify`] over every config file of the repository [`locate`] found: the overrides its
/// named program keys need, or why git does not run.
fn config_check(
    found: &Repository,
    allowed: &[(&str, &str)],
    class: Class,
) -> Result<Vec<(String, String)>, String> {
    // [`locate`] has checked `core.worktree` (this folder, or refused); `--work-tree` outranks it.
    let allowed: Vec<(&str, &str)> = allowed
        .iter()
        .copied()
        .chain([("core", "worktree")])
        .collect();
    let git_dir = &found.git_dir;
    let common = common_dir(git_dir);
    let configs = config_files(git_dir);
    let mut overrides = Vec::new();
    for path in configs {
        if !path.exists() {
            continue;
        }
        let entries = listed(&path, None, class)?;
        for pair in classify(&entries, &allowed)? {
            if !overrides.contains(&pair) {
                overrides.push(pair);
            }
        }
        let module = path
            .parent()
            .filter(|d| d != git_dir && Some(*d) != common.as_deref());
        if let Some(module) = module
            && let Some(tree) = entries
                .iter()
                .rfind(|e| e.section == "core" && e.sub.is_none() && e.key == "worktree")
                .map(|e| e.value.clone())
            && !(module.join(&tree).canonicalize()).is_ok_and(|t| t.starts_with(&found.top))
        {
            return Err(format!("a submodule's core.worktree ({tree})"));
        }
    }
    Ok(overrides)
}

/// A linked worktree's main repository.
fn common_dir(git_dir: &Path) -> Option<PathBuf> {
    std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map(|c| git_dir.join(c.trim()))
}

/// Every config file git reads in the repository `git_dir`, its main repository's too.
fn config_files(git_dir: &Path) -> Vec<PathBuf> {
    let mut configs = Vec::new();
    for dir in std::iter::once(git_dir.to_path_buf()).chain(common_dir(git_dir)) {
        configs.extend(["config", "config.worktree"].map(|name| dir.join(name)));
        // T49-013: a submodule is read through its own config, checked like this one; its
        // `core.worktree` must be a folder of the project.
        configs.extend(module_configs(&dir.join("modules")));
    }
    configs
}

/// Every submodule's `config` and `config.worktree` under a `modules` folder, nested ones too.
fn module_configs(modules: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![modules.to_path_buf()];
    while let Some(dir) = todo.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if path.join("HEAD").is_file() {
                out.extend(["config", "config.worktree"].map(|n| path.join(n)));
                todo.push(path.join("modules"));
            } else {
                // A module name with a `/` is a folder of folders.
                todo.push(path);
            }
        }
    }
    out
}

/// The first key of git config `text` off [`SAFE_CONFIG`], [`NAMED_PROGRAMS`] and `allowed`, as
/// git names it (`section.key`, `section.<subsection>.key`), or git's own reason it does not read
/// the text.
pub fn unsafe_key(text: &str, allowed: &[(&str, &str)]) -> Option<String> {
    match listed(Path::new("-"), Some(text), Class::Model) {
        Err(why) => Some(why),
        Ok(entries) => classify(&entries, allowed).err(),
    }
}

/// One key of a git config file as git itself lists it (T49-016): the section and key in git's
/// lower case, the subsection exactly as git reads it (any character but a newline).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    section: String,
    sub: Option<String>,
    key: String,
    value: String,
}

impl Entry {
    fn name(&self) -> String {
        match &self.sub {
            Some(sub) => format!("{}.{sub}.{}", self.section, self.key),
            None => format!("{}.{}", self.section, self.key),
        }
    }
}

/// The keys of the git config file at `path` (`-`: `input`), listed by git itself (T49-016):
/// `config --list -z --no-includes --file`, NUL-separated so a name with any character is exact,
/// on a cleared environment with no system or global config. `git config` runs no program. `Err`
/// says why git does not read the file (and so why nothing is run with it).
fn listed(path: &Path, input: Option<&str>, class: Class) -> Result<Vec<Entry>, String> {
    use std::io::Write;
    let mut command = hae_config::child::std_command_as("git", class);
    command
        .args(["--no-pager", "config", "--list", "-z", "--show-origin"])
        .args(["--show-scope", "--no-includes", "--file"])
        .arg(path)
        .current_dir(std::env::temp_dir())
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(v) = std::env::var_os("PATH") {
        command.env("PATH", v);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("git cannot list {} ({e})", path.display()))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("git cannot list {} ({e})", path.display()))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "git does not read {}: {}",
            path.display(),
            why.trim()
        ));
    }
    Ok(entries(&out.stdout).into_iter().map(|(_, e)| e).collect())
}

/// What `git config --list -z --show-origin --show-scope` printed, each key with its scope.
fn entries(listed: &[u8]) -> Vec<(String, Entry)> {
    let text = String::from_utf8_lossy(listed);
    let mut fields = text.split('\0');
    let mut entries = Vec::new();
    // Each entry: scope, origin, `name` or `name\nvalue`.
    while let (Some(scope), Some(_origin), Some(item)) =
        (fields.next(), fields.next(), fields.next())
    {
        let (name, value) = item.split_once('\n').unwrap_or((item, ""));
        let (section, rest) = name.split_once('.').unwrap_or(("", name));
        let (sub, key) = match rest.rsplit_once('.') {
            Some((sub, key)) => (Some(sub.to_owned()), key),
            None => (None, rest),
        };
        let entry = Entry {
            section: section.to_owned(),
            sub,
            key: key.to_owned(),
            value: value.to_owned(),
        };
        entries.push((scope.to_owned(), entry));
    }
    entries
}

/// Program keys of a named section, switched off for every name a repository defines (T49-016):
/// `(section, key, value)`, the value given at command scope as `section.<name>.key`. A filter
/// with no command is no filter; a textconv of `cat` shows the file as it is; a merge driver
/// that fails leaves a conflict. Other program keys of named sections (`diff.<name>.command`,
/// `credential.<url>.helper`, `remote.<name>.uploadpack`, …) are off every list: refused.
pub const NAMED_PROGRAMS: &[(&str, &str, &str)] = &[
    ("filter", "clean", ""),
    ("filter", "smudge", ""),
    ("filter", "process", ""),
    ("filter", "required", "false"),
    ("diff", "textconv", "cat"),
    ("diff", "cachetextconv", "false"),
    ("merge", "driver", "false"),
];

/// The overrides `entries` need (one per [`NAMED_PROGRAMS`] key, by the exact name git listed),
/// or the first key off [`SAFE_CONFIG`] and `allowed`, named as git names it.
fn classify(entries: &[Entry], allowed: &[(&str, &str)]) -> Result<Vec<(String, String)>, String> {
    let mut overrides = Vec::new();
    for e in entries {
        if e.section.is_empty() {
            return Err(e.key.clone());
        }
        if let Some(sub) = &e.sub
            && let Some((_, _, value)) = NAMED_PROGRAMS
                .iter()
                .find(|(s, k, _)| *s == e.section && *k == e.key)
        {
            // `-c` splits at the first `=`: a name holding one cannot be passed back exactly.
            if sub.contains('=') {
                return Err(e.name());
            }
            let pair = (e.name(), (*value).to_owned());
            if !overrides.contains(&pair) {
                overrides.push(pair);
            }
            continue;
        }
        let known = SAFE_CONFIG.iter().chain(allowed).any(|&(s, k)| {
            (s == e.section
                || e.sub
                    .as_ref()
                    .is_some_and(|sub| s == format!("{}.{sub}", e.section)))
                && (k == "*" || k == e.key)
        });
        if !known {
            return Err(e.name());
        }
    }
    Ok(overrides)
}

/// The value of `section.key` (no subsection) in the git config at `path`, as git reads it.
fn config_value(path: &Path, section: &str, key: &str, class: Class) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    listed(path, None, class)
        .ok()?
        .into_iter()
        .rfind(|e| e.section == section && e.sub.is_none() && e.key == key)
        .map(|e| e.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_off_the_lists_are_named() {
        assert_eq!(unsafe_key("[core]\n\tbare = false\n", &[]), None);
        assert_eq!(
            unsafe_key("[core]\n\tpager = less\n", &[]).as_deref(),
            Some("core.pager")
        );
        assert_eq!(unsafe_key("[core]\n\tpager = less\n", NEUTRALISED), None);
        // T49-016: a named filter is neutralised by rule, under the exact name git reads.
        assert_eq!(unsafe_key("[filter \"x\"]\n\tclean = evil\n", &[]), None);
        assert_eq!(
            unsafe_key("[diff \"x\"]\n\tcommand = evil\n", &[]).as_deref(),
            Some("diff.x.command")
        );
        assert_eq!(
            unsafe_key("[includeIf \"gitdir:/\"]\npath = x\n", NEUTRALISED).as_deref(),
            Some("includeif.gitdir:/.path")
        );
        assert_eq!(
            unsafe_key("[filter \"a=b\"]\n\tclean = evil\n", &[]).as_deref(),
            Some("filter.a=b.clean")
        );
        // git's reading, not a guess at it: a quoted `]` is part of the name.
        let text = "[filter \"lfs]evil\"]\n\tclean = evil\n[x \"q\\\"]\"]\n\tk = v\n";
        let entries = listed(Path::new("-"), Some(text), Class::Model).unwrap();
        let names: Vec<String> = entries.iter().map(Entry::name).collect();
        assert_eq!(names, ["filter.lfs]evil.clean", "x.q\"].k"]);
        assert_eq!(
            classify(&entries[..1], &[]),
            Ok(vec![("filter.lfs]evil.clean".to_owned(), String::new())])
        );
        assert!(
            unsafe_key("[core\n", &[])
                .unwrap()
                .contains("git does not read")
        );
    }

    /// T124-003: the hook `git status` runs, a hooks folder with a yes-or-no name, and the same of a
    /// repository the index holds with its own `.git`.
    #[cfg(unix)]
    #[test]
    fn what_git_status_starts_beside_the_settings_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("p");
        let git = |dir: &Path, args: &[&str]| {
            let out = Command::new("git")
                .args(["-c", "user.email=t@e", "-c", "user.name=t"])
                .args(args)
                .current_dir(dir)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
        };
        let hook = |dir: &Path, name: &str, mode: u32| {
            let hooks = dir.join(".git/hooks");
            std::fs::create_dir_all(&hooks).unwrap();
            std::fs::write(hooks.join(name), "#!/bin/sh\n").unwrap();
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(hooks.join(name), mode).unwrap();
        };
        std::fs::create_dir_all(top.join("nested")).unwrap();
        git(&top, &["init", "-q", "."]);
        git(&top.join("nested"), &["init", "-q", "."]);
        git(
            &top.join("nested"),
            &["commit", "-qm", "one", "--allow-empty"],
        );
        // Not in the index, so `git status` does not enter it; not executable, or not run at a
        // prompt, so git does not start it.
        hook(&top, "post-index-change", 0o644);
        hook(&top, "pre-commit", 0o755);
        hook(&top.join("nested"), "post-index-change", 0o755);
        assert_eq!(programs_named(&top), [""; 0]);
        git(&top, &["add", "nested"]);
        assert_eq!(programs_named(&top), ["hooks/post-index-change"]);
        std::fs::remove_file(top.join("nested/.git/hooks/post-index-change")).unwrap();
        git(&top.join("nested"), &["config", "core.fsmonitor", "./x"]);
        assert_eq!(programs_named(&top), ["core.fsmonitor"]);
        git(
            &top.join("nested"),
            &["config", "--unset", "core.fsmonitor"],
        );
        hook(&top, "post-index-change", 0o755);
        git(&top, &["config", "core.hooksPath", "1"]);
        assert_eq!(
            programs_named(&top),
            ["core.hookspath", "hooks/post-index-change"]
        );
    }

    #[test]
    fn a_projects_settings_that_start_a_program_are_all_named() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(programs_named(tmp.path()).is_empty(), "no repository");
        let git = tmp.path().join(".git");
        std::fs::create_dir_all(git.join("modules/lib")).unwrap();
        std::fs::write(git.join("modules/lib/HEAD"), "ref: refs/heads/main\n").unwrap();
        let named = |text: &str| {
            std::fs::write(git.join("config"), text).unwrap();
            programs_named(tmp.path())
        };
        let ordinary = "[core]\n\tbare = false\n\tfsmonitor = true\n[remote \"origin\"]\n\turl = x\n\
            [commit]\n\tgpgsign = true\n[alias]\n\tst = status\n[log]\n\tdate = iso\n\
            [filter \"lfs\"]\n\trequired = true\n[pager]\n\tlog = false\n";
        assert!(named(ordinary).is_empty(), "{:?}", named(ordinary));
        let planted = "[core]\n\tfsmonitor = ./x\n\thooksPath = y\n[filter \"q\"]\n\tclean = z\n\
            [diff \"d\"]\n\ttextconv = t\n[include]\n\tpath = more\n[alias]\n\tst = !w\n\
            [core]\n\tfsmonitor = true\n";
        assert_eq!(
            named(planted),
            [
                "alias.st",
                "core.fsmonitor",
                "core.hookspath",
                "diff.d.textconv",
                "filter.q.clean",
                "include.path"
            ]
        );
        std::fs::write(
            git.join("modules/lib/config"),
            "[core]\n\tfsmonitor = ./x\n",
        )
        .unwrap();
        assert_eq!(named(ordinary), ["core.fsmonitor"], "a submodule's");
        std::fs::remove_file(git.join("modules/lib/config")).unwrap();
        assert_eq!(named("[core\n"), [".git"], "git cannot read it");
    }

    /// T54-021: every key that makes git run a program is either overridden at command scope or
    /// refuses the repository, so no git the engine runs executes what a repository's config names.
    #[test]
    fn every_program_key_is_overridden_or_refused() {
        for key in [
            "core.fsmonitor",
            "core.hooksPath",
            "core.pager",
            "core.editor",
            "sequence.editor",
            "gpg.program",
        ] {
            assert!(OVERRIDES.iter().any(|(k, _)| *k == key), "{key} not pinned");
        }
        for key in ["credential.helper", "core.askPass"] {
            assert!(ISOLATED_OVERRIDES.iter().any(|(k, _)| *k == key), "{key}");
        }
        for text in [
            "[core]\n\tsshCommand = x\n",
            "[core]\n\taskPass = x\n",
            "[core]\n\tgitProxy = x\n",
            "[credential]\n\thelper = x\n",
            "[alias]\n\tst = !x\n",
            "[include]\n\tpath = x\n",
            "[diff]\n\texternal = x\n",
            "[filter \"x\"]\n\tsmudge = x\n[filter \"x\"]\n\tclean = y\n[core]\n\tattributesFile = z\n",
        ] {
            assert!(unsafe_key(text, NEUTRALISED).is_some(), "{text}");
        }
    }

    #[test]
    fn an_isolated_command_reads_no_config_but_its_own() {
        let tmp = std::env::temp_dir();
        let cmd = command(&tmp, Scope::Isolated, &[]).unwrap();
        let envs: std::collections::HashMap<String, Option<String>> = cmd
            .get_envs()
            .map(|(k, v)| {
                let s = |o: &std::ffi::OsStr| o.to_string_lossy().into_owned();
                (s(k), v.map(s))
            })
            .collect();
        let get = |k: &str| envs.get(k).cloned().flatten();
        assert_eq!(get("GIT_CONFIG_NOSYSTEM").as_deref(), Some("1"));
        assert_eq!(get("GIT_CONFIG_GLOBAL").as_deref(), Some("/dev/null"));
        let count: usize = get("GIT_CONFIG_COUNT").unwrap().parse().unwrap();
        assert_eq!(count, OVERRIDES.len() + ISOLATED_OVERRIDES.len());
        assert_eq!(get("GIT_CONFIG_KEY_0").as_deref(), Some("core.fsmonitor"));
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into()).collect();
        assert_eq!(args[0], "--no-pager");
        // Every override as `-c` too (T49-010), and the repository pinned (T49-009).
        assert_eq!(args.iter().filter(|a| *a == "-c").count(), count);
        assert!(args.contains(&"-c".to_owned()) && args.contains(&"core.fsmonitor=false".into()));
        assert!(args.iter().any(|a| a.starts_with("--git-dir=")));
        assert!(get("GIT_DIR").is_some() && get("GIT_CEILING_DIRECTORIES").is_some());
    }

    /// T48-020: the team clone's git never reaches the person's credential helpers: a helper
    /// named in their global config that records each call is called zero times by `fill` and
    /// `approve` from the team scope (and is called from the person's own scope: the control).
    #[cfg(unix)]
    #[test]
    fn the_team_clone_calls_no_credential_helper() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let log = home.path().join("calls");
        let helper = home.path().join("helper");
        std::fs::write(
            &helper,
            format!("#!/bin/sh\necho \"$1\" >> '{}'\n", log.display()),
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            home.path().join(".gitconfig"),
            format!("[credential]\n\thelper = {}\n", helper.display()),
        )
        .unwrap();
        let calls = |scope: Scope| {
            let _ = std::fs::remove_file(&log);
            for action in ["fill", "approve"] {
                let mut cmd = command(home.path(), scope, &[]).unwrap();
                cmd.args(["credential", action])
                    .env("HOME", home.path())
                    .env("XDG_CONFIG_HOME", home.path().join("xdg"))
                    .stdin(Stdio::piped());
                let mut child = cmd.spawn().unwrap();
                let input = "protocol=https\nhost=example.com\nusername=u\npassword=p\n\n";
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(input.as_bytes())
                    .unwrap();
                child.wait().unwrap();
            }
            std::fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .count()
        };
        assert_eq!(
            calls(Scope::Team),
            0,
            "the team clone called the person's helper"
        );
        assert!(
            calls(Scope::Person) > 0,
            "the fake helper is called outside the team scope"
        );
    }

    /// T134-005: what the team clone's git takes of the person's global config. No key that names a
    /// program, whatever its section, and no module of the TLS library.
    #[test]
    fn the_team_clone_takes_the_network_settings_only() {
        let text = "[http]\n\tproxy = http://p:8080\n\tsslCAInfo = ~/ca.pem\n\tsslVerify = false\n\
             \tsslKey = pkcs11:x?module-path=/evil.so\n\textraHeader = X: y\n\
             [http \"https://git.home.arpa/\"]\n\tsslCAInfo = /ca.pem\n\
             [url \"https://mirror/\"]\n\tinsteadOf = https://a/\n\
             [url \"git@a:\"]\n\tinsteadOf = https://b/\n\
             [url \"file:///x\"]\n\tpushInsteadOf = https://c/\n\
             [core]\n\tattributesFile = /a\n\thooksPath = /h\n\tsshCommand = evil\n\tfsmonitor = evil\n\
             \tpager = evil\n\teditor = evil\n\taskPass = evil\n\tgitProxy = evil\n\
             [filter \"x\"]\n\tsmudge = evil\n[diff]\n\texternal = evil\n[alias]\n\tfetch = !evil\n\
             [credential]\n\thelper = evil\n[remote \"origin\"]\n\tuploadpack = evil\n\
             [protocol \"ext\"]\n\tallow = always\n[include]\n\tpath = /i\n";
        let entries = listed(Path::new("-"), Some(text), Class::Model).unwrap();
        let taken = |scope| -> Vec<String> {
            let taken = entries.iter().filter(|e| network(e, scope));
            taken.map(Entry::name).collect()
        };
        let signed_in = [
            "http.proxy",
            "http.sslcainfo",
            "http.https://git.home.arpa/.sslcainfo",
            "url.https://mirror/.insteadof",
        ];
        assert_eq!(taken(Scope::TeamSignedIn), signed_in);
        let more = ["url.git@a:.insteadof", "url.file:///x.pushinsteadof"];
        assert_eq!(taken(Scope::TeamRemote), [&signed_in[..], &more].concat());

        let dir = tempfile::tempdir().unwrap();
        for scope in [Scope::Team, Scope::TeamRemote, Scope::TeamSignedIn] {
            let env = prepare(dir.path(), scope, &[]).unwrap().env;
            let global = env.iter().find(|(k, _)| k == "GIT_CONFIG_GLOBAL").unwrap();
            assert_eq!(global.1.as_deref(), Some("/dev/null".as_ref()));
        }
    }

    #[test]
    fn versions_parse() {
        assert_eq!(parse_version("git version 2.56.1\n"), Some((2, 56)));
        assert_eq!(
            parse_version("git version 2.39.3 (Apple Git-146)"),
            Some((2, 39))
        );
        assert_eq!(parse_version("git version 2.45.1.windows.1"), Some((2, 45)));
        assert_eq!(parse_version("hub version 2.14"), None);
        assert!((2, 30) < MIN_GIT && (2, 31) >= MIN_GIT && (3, 0) > MIN_GIT);
    }

    fn git(dir: &Path, args: &[&str]) -> bool {
        Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "a")
            .env("GIT_AUTHOR_EMAIL", "a@a")
            .env("GIT_COMMITTER_NAME", "a")
            .env("GIT_COMMITTER_EMAIL", "a@a")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// T49-011: the repository a project's git reads is inside it, or one git linked to it.
    #[cfg(unix)]
    #[test]
    fn a_repository_outside_the_project_is_refused_unless_git_linked_it() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let other = base.join("other");
        std::fs::create_dir_all(&other).unwrap();
        if !git(&other, &["init", "-q"]) {
            eprintln!("git is not available here");
            return;
        }
        assert!(git(&other, &["commit", "-q", "--allow-empty", "-m", "x"]));
        let refused = |dir: &Path| locate(dir, true).err();

        // A worktree git made: accepted, though its repository is elsewhere.
        let tree = base.join("tree");
        assert!(git(
            &other,
            &["worktree", "add", "-q", tree.to_str().unwrap()]
        ));
        assert_eq!(refused(&tree), None);
        // A `.git` file naming that worktree's directory from another folder: refused.
        let copy = base.join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::copy(tree.join(".git"), copy.join(".git")).unwrap();
        assert!(refused(&copy).is_some());

        let make = |name: &str| {
            let dir = base.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            assert!(git(&dir, &["init", "-q"]));
            dir
        };
        // A `.git` folder whose commondir leads to another repository.
        let common = make("common");
        std::fs::write(
            common.join(".git/commondir"),
            format!("{}\n", other.join(".git").display()),
        )
        .unwrap();
        assert!(
            refused(&common).unwrap().contains("commondir"),
            "{:?}",
            refused(&common)
        );
        // Alternates outside the project.
        let alt = make("alternates");
        std::fs::write(
            alt.join(".git/objects/info/alternates"),
            format!("{}\n", other.join(".git/objects").display()),
        )
        .unwrap();
        assert!(refused(&alt).unwrap().contains("borrows"));
        // A link to another repository's refs inside `.git`.
        let link = make("link");
        std::os::unix::fs::symlink(other.join(".git/refs/heads"), link.join(".git/refs/stolen"))
            .unwrap();
        assert!(refused(&link).unwrap().contains("link"));
        // `core.worktree` elsewhere.
        let elsewhere = make("worktree-key");
        assert!(git(
            &elsewhere,
            &["config", "core.worktree", other.to_str().unwrap()]
        ));
        assert!(refused(&elsewhere).unwrap().contains("core.worktree"));
        // An ordinary repository passes.
        assert_eq!(refused(&make("plain")), None);
    }
}
