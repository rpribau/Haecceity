//! T54B (docs/design/notes/T54B.md §3 c): the children the engine starts to run a model's or a
//! config's code (`bash`, hooks, MCP and LSP servers, a command's `` !`cmd` ``, the Claude Code
//! CLI) have no controlling terminal, so they cannot type into the person's terminal (`TIOCSTI`)
//! or open `/dev/tty`. The `hae` binary registers itself ([`set_launcher`]) and starts each such
//! child as `hae __session <program> <args>…`, which calls `setsid` and then `exec`s the program:
//! the same pid, the leader of its own session and group. A `pre_exec` `setsid` would do the same
//! with one process less, but it makes std fork instead of `posix_spawn`, and on macOS a pipe made
//! by another thread meanwhile is not yet close-on-exec, so concurrent spawns leak descriptors
//! (a hang, a lost exec error: measured). Without a launcher (a library's own tests) a child gets
//! its own process group as before.

//!
//! SB0 (docs/design/SANDBOX-CHILDREN.md §4.1, §4.2): every launch also carries the isolation
//! decided for this process, `hae __session --iso=<off | policy> <program> <args>…`. The engine
//! decides once ([`set_isolation`]); a child started before that, or with the argument missing,
//! is refused by the launcher (exit 126), never started open.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The launcher's first argument (a hidden subcommand of `hae`).
pub const LAUNCH_ARG: &str = "__session";

/// The launcher's second argument, before its value: `off` or a [`Policy`] as JSON ([`encode`]).
pub const ISO_ARG: &str = "--iso=";

/// The launcher's exit code when the isolation was not decided or cannot be read.
pub const NOT_DECIDED: u8 = 126;

/// T104, Linux: what the launcher says when another program already answers this process's system
/// calls (the kernel allows one), which the start-up probe tells from any other failure.
pub const WATCHED: &str = "another program already answers the system calls of this process";

static LAUNCHER: OnceLock<PathBuf> = OnceLock::new();

/// This process's launcher: the running `hae` binary (`main` sets it once).
pub fn set_launcher(exe: PathBuf) {
    let _ = LAUNCHER.set(exe);
}

/// This process's launcher, once [`set_launcher`] ran (SB1: the start-up probe runs one child
/// through it exactly as a `Model` child is run).
pub fn launcher() -> Option<&'static Path> {
    LAUNCHER.get().map(PathBuf::as_path)
}

/// T144-001: closes every descriptor above stdio that this process was handed. macOS has no
/// `pipe2`: the standard library (and `openpty`, everywhere) makes a descriptor and marks it
/// close-on-exec a moment later, and a program another thread starts in between gets a copy. A
/// long-lived one would keep that pipe open, and its reader would never see the end. So whoever
/// lives long closes first: the launcher before its `exec`, and an engine as it starts.
///
/// Call it only before the process has opened anything of its own.
#[cfg(unix)]
pub fn close_inherited() {
    let fds: Vec<i32> = std::fs::read_dir("/dev/fd")
        .map(|dir| {
            dir.flatten()
                .filter_map(|e| e.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    for fd in fds.into_iter().filter(|fd| *fd > 2) {
        // The listing's own descriptor is already closed: EBADF, ignored.
        let _ = nix::unistd::close(fd);
    }
}

/// A place a [`Policy`] names. Paths are resolved (the engine's `isolation::policies`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Place {
    /// A folder and everything under it.
    Folder(PathBuf),
    /// One file.
    File(PathBuf),
    /// Every `<under>/<one folder>/<name>` (the team publishing keys, the team clones).
    Named { under: PathBuf, name: String },
}

/// T95-001: one rule for the content of the files it covers; the last rule that covers a file
/// decides. The names come from [`crate::read_rules`], the one definition of a `.env` file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EnvRule {
    pub files: EnvFiles,
    /// Read (and written, renamed, linked, removed) as any file; `false`: none of these.
    pub open: bool,
}

/// The files of an [`EnvRule`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EnvFiles {
    /// Every path the wildcard covers (`*` and `?`, as a permission rule's pattern), in any case.
    Named(String),
    /// One file, resolved.
    File(PathBuf),
}

/// Which `.env` files one `bash` command may read (T95-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvReads {
    /// These, which the person or their rules allowed for this command, and what every child may.
    Allowed(Vec<PathBuf>),
    /// All of them: yolo, where nothing asks.
    All,
}

/// Rule N (T67-002): the ports `hae serve` takes, which no child under a policy may connect to, on
/// any host, whichever `hae` started it: the token of a paired page is in a file of the browser's,
/// and with it a program is the page. Nor listen on: the browser would take what answers there for
/// the page. IANA has assigned none of them (list of 2026-12-28), and they
/// are below the ports a system gives out by itself. The same for every policy, so no field of it.
pub const SERVE_PORTS: std::ops::RangeInclusive<u16> = 29760..=29775;

/// What a child may not touch. Built once per process by `hae_core::isolation::policies`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Policy {
    /// Neither read nor written.
    pub no_read: Vec<Place>,
    /// T146-004: folders whose content is not read (nor written), but for what [`Policy::open`]
    /// names below them: the engine's own data and state, so a folder a later feature makes is
    /// closed with no edit. The `no_read` rows hold below an open folder too.
    #[serde(default)]
    pub closed: Vec<PathBuf>,
    /// The folders below a `closed` one that a command reads.
    #[serde(default)]
    pub open: Vec<PathBuf>,
    /// T95-001, T95-003: whose content is not read or changed, under any name a command gives the
    /// file. Listing them and making one stay possible. The built-in rules; each spawn adds its own ([`env_rules`]).
    #[serde(default)]
    pub env: Vec<EnvRule>,
    /// Read, never written (create, change, delete, rename).
    pub no_write: Vec<PathBuf>,
    /// Places below a `no_write` folder that stay writable (the team clone's git only).
    /// SB0: [`Place`], not a path, so a team's clone (`<team>/<id>/repo`) is one row.
    pub writable: Vec<Place>,
    /// Folders of sockets that run commands for whoever connects: no read, write or connect.
    pub brokers: Vec<PathBuf>,
    /// Folders that must keep their name: every ancestor of the places above up to `/`, as
    /// spelled and as resolved (M5).
    pub anchors: Vec<PathBuf>,
}

/// The programs that keep a terminal session and take commands for it over a socket or (`screen`) a
/// named pipe: whoever writes there types into the person's windows, outside every policy, and it
/// may be anywhere (`SCREENDIR`, `tmux -S`, `dtach -c`). T117-004: no child reaches one that runs
/// outside its own isolation, whenever it was started: the profile in `crates/hae/src/launch.rs`
/// (macOS), `crates/hae-isolation/src/linux/sessions.rs` (Linux). T134-004: a name is only the short
/// way. Both also know one of any name by what it holds: the other end of a terminal.
pub const MULTIPLEXERS: [&str; 7] = [
    "screen", "SCREEN", "tmux", "tmate", "zellij", "dtach", "abduco",
];

/// Which policy a child runs under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// A model's or a config's code: `bash` and its syntax check, hooks, `` !`cmd` ``, MCP and
    /// LSP servers, git on the project, the PDF extractor, the Claude Code CLI and its probe.
    /// The default of [`command`].
    Model,
    /// The team clone's git and its askpass: `Model` with the forge sign-in folder readable and
    /// writable and each team's clone folder writable.
    EngineGit,
    /// T134-005: git on the team clone where no sign-in is used (everything local, and an ssh
    /// remote, whose `ssh` reads the person's `~/.ssh/config`): `EngineGit` with the sign-in folder
    /// closed.
    TeamGit,
    /// No policy: the browser openers, and what the person named to run outside.
    Outside,
}

/// Why the isolation is not (fully) on. Each has one fixed sentence ([`Reason::sentence`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// `"isolation": {"children": "off"}` in the person's config.
    Disabled,
    /// `HAE_ISOLATION=off` in this process's environment.
    Env,
    /// Not built for this system (Windows; Linux on a processor other than x86_64 and aarch64).
    NotBuilt,
    /// This process already runs in a sandbox, which cannot sandbox again. Linux: in one that
    /// answers its system calls ([`WATCHED`]).
    AlreadySandboxed,
    /// macOS: `/usr/bin/sandbox-exec` is missing.
    NoSandboxExec,
    /// Linux: the kernel (its release) is older than 5.14, the first that hands a file over.
    OldKernel(String),
    /// Linux: the kernel, or the container it runs in, refuses seccomp user notification.
    NoSeccomp,
    /// Linux: `kernel.yama.ptrace_scope` is 2 or 3, so no process may read what its own child asks.
    NoPtrace,
    /// The process runs as root, whose children can undo the policy.
    Root,
    /// The start-up probe did not see the policy hold; the text says what failed.
    ProbeFailed(String),
}

impl Reason {
    /// The reason in a few words, for the start line and `hae doctor`.
    pub fn sentence(&self) -> String {
        match self {
            Self::Disabled => "turned off in your settings".into(),
            Self::Env => "turned off for this process (HAE_ISOLATION=off)".into(),
            Self::NotBuilt => "not built for this system".into(),
            Self::AlreadySandboxed if cfg!(target_os = "linux") => {
                "Haecceity already runs inside a sandbox, or WSL's mirrored networking is on".into()
            }
            Self::AlreadySandboxed => "Haecceity already runs inside a sandbox".into(),
            Self::NoSandboxExec => "/usr/bin/sandbox-exec is missing".into(),
            Self::OldKernel(release) => format!("Linux {release} is too old, it needs 5.14"),
            Self::NoSeccomp => {
                "this kernel or container does not allow seccomp user notification".into()
            }
            Self::NoPtrace => "kernel.yama.ptrace_scope is 2 or 3 on this system".into(),
            Self::Root => "Haecceity runs as root".into(),
            Self::ProbeFailed(why) => format!("the start-up check failed ({why})"),
        }
    }
}

/// The isolation of this process's children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Files and processes: the policy holds for every child.
    Full,
    /// Children cannot reach other processes; files are as without it. No system uses it now
    /// (T104: Linux has all of it or none).
    ProcessOnly(Reason),
    /// No policy: children run as before, behind the lexical gates.
    Off(Reason),
}

impl Mode {
    /// The start line every front end shows when the mode is not [`Mode::Full`].
    pub fn start_line(&self) -> Option<String> {
        match self {
            Self::Full => None,
            Self::ProcessOnly(why) => Some(format!(
                "isolation: partly on: {}. Commands the agent runs cannot reach other processes, \
                 but can read your stored keys and .env files.",
                why.sentence()
            )),
            Self::Off(why) => Some(format!(
                "isolation: off: {}. Commands the agent runs can read your stored keys and .env \
                 files and change Haecceity's settings; hae doctor says more.",
                why.sentence()
            )),
        }
    }
}

/// The decision and the launcher arguments of each class, made once.
struct Decided {
    mode: Mode,
    model: String,
    engine_git: String,
    team_git: String,
    /// The policies as decided, when on: [`set_secret_files`] adds rows to them later.
    policies: Option<[Policy; 3]>,
}

/// [`Class::TeamGit`]'s policy: the one folder `engine_git` may write besides the clones, the
/// sign-in, is neither read nor written.
pub fn without_sign_in(mut engine_git: Policy) -> Policy {
    let folder = |place: &Place| matches!(place, Place::Folder(_));
    let (sign_in, clones) = engine_git.writable.into_iter().partition(folder);
    engine_git.writable = clones;
    engine_git.no_read.extend::<Vec<Place>>(sign_in);
    engine_git
}

/// T90-003: config files that hold a secret, a `no_read` row of every later child of both
/// classes while the isolation is on (the start's rows hold them too; this covers a key written
/// after the start). Not probed: the rows are the same kind as the start's `File` rows.
static SECRET_FILES: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// T90-003: the config files that hold a secret now (replaces the last list).
pub fn set_secret_files(files: Vec<PathBuf>) {
    *SECRET_FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = files;
}

/// The config files that hold a secret now ([`set_secret_files`]).
pub fn secret_files() -> Vec<PathBuf> {
    (SECRET_FILES.lock().unwrap_or_else(|e| e.into_inner())).clone()
}

/// T95-001: the person's own `read` rules (never a project's), which let every child read a
/// `.env` file they allow (`hae_core`'s `note_secret_files`, at each load).
static PERSON_READS: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());

/// The person's own `read` rules now (replaces the last list): absolute patterns or ones that
/// start with a wildcard, in order, and whether each allows.
pub fn set_person_reads(rules: Vec<(String, bool)>) {
    *PERSON_READS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = rules;
}

/// The built-in `read` rules as [`Policy::env`].
pub fn built_in_env_rules() -> Vec<EnvRule> {
    (crate::read_rules("").into_iter())
        .map(|(pattern, open)| EnvRule {
            files: EnvFiles::Named(pattern),
            open,
        })
        .collect()
}

/// What a [`Class::Model`] child adds to the built-in rules of its [`Policy::env`]: the target of
/// a `.env` link at the top of an open project (the content is the same, its name is not), the
/// person's rules, then what this one command was `allowed`.
fn env_rules(allowed: &[PathBuf]) -> Vec<EnvRule> {
    let named = |(pattern, open): (String, bool)| EnvRule {
        files: EnvFiles::Named(pattern),
        open,
    };
    let file = |path: PathBuf, open| EnvRule {
        files: EnvFiles::File(path),
        open,
    };
    let mut rules = Vec::new();
    let projects: Vec<PathBuf> = (PROJECTS.lock().unwrap_or_else(|e| e.into_inner()).iter())
        .flat_map(|(root, trees)| std::iter::once(root).chain(trees))
        .cloned()
        .collect();
    for root in &projects {
        // `~/sites/app.env.dev`: a folder's name above the project says nothing about its files.
        let folder = format!("{}/", root.display());
        if crate::guarded_read(&folder) {
            rules.push(named((format!("{folder}*"), true)));
            rules.extend(crate::read_rules(&folder).into_iter().map(named));
        }
    }
    // shortcut: links at the top of a project only; a deeper `.env` link to a file of another name
    // leaves that file readable by its own name. A walk per command when that must close.
    for entry in (projects.iter()).flat_map(|root| std::fs::read_dir(root).into_iter().flatten()) {
        let Ok(entry) = entry else { continue };
        if crate::guarded_read(&entry.file_name().to_string_lossy())
            && entry.file_type().is_ok_and(|t| t.is_symlink())
            && let Ok(target) = entry.path().canonicalize()
        {
            rules.push(file(target, false));
        }
    }
    let person = PERSON_READS.lock().unwrap_or_else(|e| e.into_inner());
    for (pattern, open) in person.iter().cloned() {
        // A rule that asks or denies closes only the `.env` files among what it covers.
        if open || crate::guarded_read(&pattern) {
            rules.push(named((pattern, open)));
        } else if let Some(prefix) = pattern.strip_suffix('*') {
            rules.extend(crate::read_rules(prefix).into_iter().map(named));
        }
    }
    rules.extend(allowed.iter().cloned().map(|path| file(path, true)));
    // A name that is not UTF-8 cannot be written in the launcher's argument.
    rules.retain(|r| !matches!(&r.files, EnvFiles::File(path) if path.to_str().is_none()));
    rules
}

static ISOLATION: OnceLock<Decided> = OnceLock::new();

/// Once, by the front end, after the config is loaded (as [`set_launcher`]): `mode` and the two
/// policies of this process. A policy that cannot be written as the launcher's argument (a
/// folder name that is not UTF-8) makes the mode `Off(ProbeFailed)`. Later calls change nothing.
pub fn set_isolation(mode: Mode, model: Policy, engine_git: Policy) {
    let team_git = without_sign_in(engine_git.clone());
    let decided = match mode {
        Mode::Off(_) => Decided {
            mode,
            model: OFF.into(),
            engine_git: OFF.into(),
            team_git: OFF.into(),
            policies: None,
        },
        on => match (encode(&model), encode(&engine_git), encode(&team_git)) {
            (Some(model_arg), Some(git_arg), Some(team_arg)) => Decided {
                mode: on,
                model: model_arg,
                engine_git: git_arg,
                team_git: team_arg,
                policies: Some([model, engine_git, team_git]),
            },
            _ => Decided {
                mode: Mode::Off(Reason::ProbeFailed("a folder name is not UTF-8".into())),
                model: OFF.into(),
                engine_git: OFF.into(),
                team_git: OFF.into(),
                policies: None,
            },
        },
    };
    let _ = ISOLATION.set(decided);
}

/// The mode [`set_isolation`] decided; `None` before.
pub fn isolation() -> Option<&'static Mode> {
    ISOLATION.get().map(|d| &d.mode)
}

const OFF: &str = "off";

/// The launcher's view of its `--iso=` argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Iso {
    Off,
    Policy(Policy),
}

/// `policy` as the value of `--iso=`; `None` when a path is not UTF-8.
pub fn encode(policy: &Policy) -> Option<String> {
    serde_json::to_string(policy).ok()
}

/// The launcher's second argument read back: `None` when it is missing or unreadable.
pub fn decode(arg: &OsStr) -> Option<Iso> {
    let value = arg.to_str()?.strip_prefix(ISO_ARG)?;
    if value == OFF {
        return Some(Iso::Off);
    }
    serde_json::from_str(value).ok().map(Iso::Policy)
}

/// The `--iso=` argument of a child of `class`; `None` before [`set_isolation`] (the launcher
/// then refuses the child).
fn iso_arg(class: Class, reads: &EnvReads) -> Option<String> {
    let decided = ISOLATION.get()?;
    let value = match class {
        Class::Model => &decided.model,
        Class::EngineGit => &decided.engine_git,
        Class::TeamGit => &decided.team_git,
        Class::Outside => OFF,
    };
    // T90-003: a policy with rows (not the empty one of `ProcessOnly`) also hides the config
    // files that hold a secret now.
    let secret = SECRET_FILES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    // T95-001: and says which `.env` files this child reads after all.
    let (env, all) = match (class, reads) {
        (Class::Model, EnvReads::Allowed(files)) => (env_rules(files), false),
        (Class::Model, EnvReads::All) => (Vec::new(), true),
        _ => (Vec::new(), false),
    };
    let as_built = secret.is_empty() && env.is_empty() && !all;
    if let (Some([model, git, team]), false) = (&decided.policies, as_built) {
        let policy = match class {
            Class::Model => Some(model),
            Class::EngineGit => Some(git),
            Class::TeamGit => Some(team),
            Class::Outside => None,
        };
        if let Some(policy) = policy.filter(|p| !p.no_read.is_empty()) {
            let mut policy = policy.clone();
            if all {
                policy.env.clear();
            }
            policy.env.extend(env);
            for file in secret {
                let place = Place::File(file.canonicalize().unwrap_or(file));
                if !policy.no_read.contains(&place) {
                    policy.no_read.push(place);
                }
            }
            if let Some(arg) = encode(&policy) {
                return Some(format!("{ISO_ARG}{arg}"));
            }
        }
    }
    Some(format!("{ISO_ARG}{value}"))
}

/// The launcher and its arguments before `program`'s, when this process has a launcher. `[SA2]`
/// Once there is one, every child goes through it: a program the engine does not find is passed
/// as given and fails inside the launcher (exit 127), never started bare.
fn launched(
    program: &OsStr,
    class: Class,
    cwd: Option<&Path>,
    reads: &EnvReads,
) -> Option<(&'static PathBuf, Vec<OsString>, bool)> {
    let launcher = LAUNCHER.get()?;
    // T60-002, T84-003: a program [`outside_program`] refuses starts inside (the engine says so
    // at start, `isolation::outside_warnings`).
    let (class, outside) = match (class, ISOLATION.get().map(|d| &d.mode)) {
        (Class::Outside, Some(Mode::Full | Mode::ProcessOnly(_))) => {
            match outside_server(program) {
                Ok(path) => (class, Some(path.into_os_string())),
                Err(_) => (Class::Model, None),
            }
        }
        _ => (class, None),
    };
    let mut args = vec![OsString::from(LAUNCH_ARG)];
    args.extend(iso_arg(class, reads).map(OsString::from));
    let starts_outside = outside.is_some();
    args.push(
        outside.unwrap_or_else(|| found(program, cwd, None).unwrap_or_else(|| program.to_owned())),
    );
    Some((launcher, args, starts_outside))
}

/// T91-001: [`outside_program`] for a listed server's program: `git` starts inside too, since it
/// runs what the project's settings and hooks name (a listed hook that names `git` starts inside
/// as well, `hae_core::isolation`).
pub fn outside_server(program: &OsStr) -> Result<PathBuf, String> {
    if Path::new(program).file_name().is_some_and(|n| n == "git") {
        return Err(
            "git runs the programs the project's git settings and hooks name, which the \
                    agent can write"
                .into(),
        );
    }
    outside_program(program)
}

/// The system folders: the `PATH` of a child outside when nothing of the person's is left.
const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Every project this process loaded, with the worktrees seen of it. One seen once stays: a
/// command can delete git's record of a worktree.
static PROJECTS: Mutex<BTreeMap<PathBuf, BTreeSet<PathBuf>>> = Mutex::new(BTreeMap::new());

/// A folder a model's commands work in, and what it is now (`None`: missing).
type Workplace = (Option<FileId>, PathBuf);

/// The folders a model's commands work in, whose programs are never run outside (T84-003): each
/// project of this process (`loaded` is a new one, from [`crate::load`]), its worktrees and the
/// temporary folders.
pub(crate) fn workplaces(loaded: Option<&Path>) -> Vec<Workplace> {
    let mut known = PROJECTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(root) = loaded {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.into());
        known.entry(root).or_default();
    }
    for (root, trees) in known.iter_mut() {
        trees.extend(worktrees(root));
    }
    let temp = [
        std::env::temp_dir(),
        "/tmp".into(),
        "/var/tmp".into(),
        "/dev/shm".into(),
        // macOS: each account's own, also when `TMPDIR` names another.
        "/var/folders".into(),
    ];
    let temp = temp.into_iter().filter(|dir| dir.is_absolute());
    let known = (known.iter()).flat_map(|(root, trees)| std::iter::once(root).chain(trees));
    let places = known.cloned().chain(temp);
    places.map(|p| (file_id(&p), p)).collect()
}

/// The other working trees of `root`'s repository, as its git files say now. Those files are a
/// command's to write: a false one only takes more folders off the `PATH` of a child outside.
fn worktrees(root: &Path) -> Vec<PathBuf> {
    let line = |file: PathBuf| -> Option<String> {
        use std::io::Read;
        // Not a pipe a command left there, whose open would never return.
        std::fs::metadata(&file).ok().filter(|m| m.is_file())?;
        let mut text = String::new();
        let file = std::fs::File::open(file).ok()?;
        file.take(8192).read_to_string(&mut text).ok()?;
        Some(text.trim().to_owned())
    };
    let dot = root.join(".git");
    // A linked worktree's `.git` is a file: `gitdir: <common>/worktrees/<name>`.
    let git = line(dot.clone())
        .and_then(|text| Some(root.join(text.strip_prefix("gitdir:")?.trim())))
        .unwrap_or(dot);
    let common = line(git.join("commondir")).map_or(git.clone(), |text| git.join(text));
    let main = std::fs::canonicalize(&common)
        .ok()
        .filter(|common| common.ends_with(".git"));
    let linked = std::fs::read_dir(common.join("worktrees"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|tree| Some(tree.path().join(line(tree.path().join("gitdir"))?)));
    main.into_iter()
        .chain(linked)
        .filter_map(|dot| resolved(dot.parent()?))
        .collect()
}

/// `path` with its links followed, a dangling one too, and what does not exist kept as named.
/// `None`: a loop of links, or `..` after a missing folder.
// shortcut: 99 links and missing folders; a longer path is `None` too, which every caller refuses.
fn resolved(path: &Path) -> Option<PathBuf> {
    let (mut at, mut rest) = (path.to_owned(), PathBuf::new());
    for _ in 0..99 {
        if let Ok(real) = std::fs::canonicalize(&at) {
            return Some(real.join(rest));
        }
        let target = std::fs::read_link(&at);
        if target.is_err() {
            rest = Path::new(at.file_name()?).join(rest);
        }
        at.pop();
        at.extend(target);
    }
    None
}

/// Whether the absolute `path` leads into one of `places`; a missing one is judged by its nearest
/// existing folder.
fn leads_into(path: &Path, places: &[Workplace]) -> bool {
    let Some(real) = resolved(path) else {
        return true;
    };
    real.ancestors().any(|at| {
        let id = file_id(at);
        (places.iter()).any(|(place_id, place)| place == at || (id.is_some() && id == *place_id))
    })
}

/// What a path names whatever its spelling: another case, or macOS's `/System/Volumes/Data/…`.
#[cfg(unix)]
type FileId = (u64, u64);
#[cfg(not(unix))]
type FileId = PathBuf;

#[cfg(unix)]
fn file_id(path: &Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn file_id(path: &Path) -> Option<FileId> {
    std::fs::canonicalize(path).ok()
}

/// The `PATH` of a child that starts with no policy, and where its program is looked up when it
/// has no `/` (T84-003): the engine's, without its relative and empty entries and without every
/// entry that leads into one of the [`workplaces`], judged now. A caller that sets `PATH` itself
/// afterwards (the person's `environment` of a server) keeps its own.
///
/// A folder that stays may be one the person's account can write (Homebrew's, `~/.local/bin`).
/// [`outside_program`] refuses a program there; what a child outside then starts by name (a shell
/// from its `-c` line) it finds there itself: T84-003's known limit.
pub fn outside_path() -> OsString {
    let path = std::env::var_os("PATH").unwrap_or_default();
    kept_path(&path, &workplaces(None))
}

fn kept_path(path: &OsStr, places: &[Workplace]) -> OsString {
    let kept =
        std::env::split_paths(path).filter(|dir| dir.is_absolute() && !leads_into(dir, places));
    // Never an empty `PATH`: a shell reads it as the folder it is in.
    match std::env::join_paths(kept) {
        Ok(kept) if !kept.is_empty() => kept,
        _ => SYSTEM_PATH.into(),
    }
}

/// The file the bare name `program` is on [`outside_path`].
pub fn on_outside_path(program: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(&outside_path())
        .map(|dir| dir.join(program))
        .find(|p| is_executable(p))
}

/// The absolute path an outside item's `program` starts by, or why it cannot start with no policy
/// (T60-002, T84-003). One rule for both spellings: a bare name is looked up once, here, on
/// [`outside_path`] (`sh`, a hook's shell, is always the system's), a path must be absolute, and
/// then the program, the interpreter of a script, and every folder and link on the way to them
/// must be [`out_of_reach`] of the person's own commands: otherwise a command writes there and the
/// next start runs it with no policy. `env` is refused, as the program and as a script's
/// interpreter: it looks what it starts up on the child's `PATH`.
///
/// The path is as named, not a link's target: no link on it can change, and some programs read the
/// name they are started by.
// shortcut: only the first interpreter of a chain is read (not a script's interpreter's own
// interpreter), and a file is judged by what its permissions say now.
pub fn outside_program(program: &OsStr) -> Result<PathBuf, String> {
    let named = if program == "sh" {
        PathBuf::from("/bin/sh")
    } else if program.to_string_lossy().contains('/') {
        PathBuf::from(program)
    } else {
        on_outside_path(program).ok_or_else(|| {
            format!(
                "{} is in no folder of your PATH outside your projects and temporary folders",
                program.display()
            )
        })?
    };
    out_of_reach(&named)?;
    if named.ends_with("env") {
        return Err(format!(
            "{} looks up by name what it starts, and the agent could put another program there",
            named.display()
        ));
    }
    if let Some(head) = script_head(&named) {
        let interpreter = head.split_whitespace().next().unwrap_or_default();
        if interpreter.rsplit('/').next() == Some("env") {
            return Err(format!(
                "{} starts with #!{head}, and env finds its program on PATH",
                named.display()
            ));
        }
        out_of_reach(Path::new(interpreter))
            .map_err(|why| format!("{} starts with #!{head}, and {why}", named.display()))?;
    }
    Ok(named)
}

/// The line after `#!` of a file that starts with it.
fn script_head(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut head = [0u8; 256];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let line = head[..n].strip_prefix(b"#!")?;
    let line = line.split(|b| *b == b'\n').next()?;
    Some(String::from_utf8_lossy(line).trim().to_owned())
}

/// `path` is an absolute path to something, and neither that, nor a folder or link on the way to
/// it, is the person's commands' to replace.
fn out_of_reach(path: &Path) -> Result<(), String> {
    let named = path.display();
    if !path.is_absolute() {
        return Err(format!(
            "{named} is not an absolute path (name the program by its full path)"
        ));
    }
    // Missing, or a loop of links.
    std::fs::canonicalize(path).map_err(|e| format!("{named}: {e}"))?;
    #[cfg(unix)]
    {
        if let Some(at) = path.ancestors().find(|at| replaceable(at)) {
            let what = if at == path {
                &"it" as &dyn std::fmt::Display
            } else {
                &named
            };
            return Err(format!(
                "{} can be written by your own commands, so the agent could replace {what}",
                at.display()
            ));
        }
        // None of these links can change now, so what each says is where the way goes on.
        for link in path.ancestors() {
            if let (Some(dir), Ok(target)) = (link.parent(), std::fs::read_link(link)) {
                out_of_reach(&dir.join(target))
                    .map_err(|why| format!("{} is a link, and {why}", link.display()))?;
            }
        }
    }
    Ok(())
}

/// Whether the person's commands can write `path`, now or after a `chmod` of what is theirs.
#[cfg(unix)]
fn replaceable(path: &Path) -> bool {
    use nix::unistd::{AccessFlags, access, geteuid};
    use std::os::unix::fs::MetadataExt;
    access(path, AccessFlags::W_OK).is_ok()
        || std::fs::metadata(path).is_ok_and(|m| m.uid() == geteuid().as_raw())
}

/// `program` as a child the engine starts, of class [`Class::Model`]. Through the launcher
/// whenever there is one (T54-024: a program the engine cannot find, because the child's `PATH`
/// or folder differs, is the launcher's to fail to `exec`, never started bare); otherwise
/// `program` itself.
pub fn command(program: impl AsRef<OsStr>) -> tokio::process::Command {
    command_in_as(program, None, Class::Model)
}

/// [`command`] for a child the caller will start in `cwd`: a relative program (`./srv.sh`) is
/// looked for there, as `exec` will find it, not in the engine's folder.
pub fn command_in(program: impl AsRef<OsStr>, cwd: Option<&Path>) -> tokio::process::Command {
    command_in_as(program, cwd, Class::Model)
}

/// `program` as a child of `class`: through the launcher when there is one (the program found on
/// `PATH` when it has no `/`, else as given); otherwise `program` itself, so a library's own
/// tests start it as before.
pub fn command_as(program: impl AsRef<OsStr>, class: Class) -> tokio::process::Command {
    command_in_as(program, None, class)
}

/// [`command_as`] for a child the caller will start in `cwd` (as [`command_in`]).
pub fn command_in_as(
    program: impl AsRef<OsStr>,
    cwd: Option<&Path>,
    class: Class,
) -> tokio::process::Command {
    let reads = EnvReads::Allowed(Vec::new());
    std_command_in(program.as_ref(), cwd, class, &reads).into()
}

/// [`command`] for a `bash` command, which reads the `.env` files `reads` names (T95-001).
pub fn command_reading(program: impl AsRef<OsStr>, reads: &EnvReads) -> tokio::process::Command {
    std_command_in(program.as_ref(), None, Class::Model, reads).into()
}

/// [`command`] as a `std::process::Command`, for the engine's synchronous children (probes, openers,
/// `git`). T54-017: every child the engine starts goes through the launcher, except one that must
/// keep the terminal on purpose (none today).
pub fn std_command(program: impl AsRef<OsStr>) -> std::process::Command {
    std_command_as(program, Class::Model)
}

/// [`command_as`] as a `std::process::Command`.
pub fn std_command_as(program: impl AsRef<OsStr>, class: Class) -> std::process::Command {
    std_command_in(
        program.as_ref(),
        None,
        class,
        &EnvReads::Allowed(Vec::new()),
    )
}

fn std_command_in(
    program: &OsStr,
    cwd: Option<&Path>,
    class: Class,
    reads: &EnvReads,
) -> std::process::Command {
    let mut cmd = match launched(program, class, cwd, reads) {
        Some((launcher, args, outside)) => {
            let mut cmd = std::process::Command::new(launcher);
            cmd.args(args);
            if outside {
                cmd.env("PATH", outside_path());
            }
            cmd
        }
        None => std::process::Command::new(program),
    };
    if class == Class::Model
        && let Some(file) = git_attributes(reads)
    {
        // After what the environment already sets this way.
        let count = std::env::var(GIT_CONFIG_COUNT).ok();
        let at: usize = count.and_then(|n| n.parse().ok()).unwrap_or(0);
        for (name, value) in git_attributes_env(at, &file) {
            cmd.env(name, value);
        }
    }
    cmd
}

/// How many `GIT_CONFIG_KEY_<n>` git reads from its environment (git 2.31 and later).
pub const GIT_CONFIG_COUNT: &str = "GIT_CONFIG_COUNT";

/// The environment that makes `file` git's global attributes, as its setting number `at`.
pub fn git_attributes_env(at: usize, file: &Path) -> [(OsString, OsString); 3] {
    [
        (
            format!("GIT_CONFIG_KEY_{at}").into(),
            "core.attributesFile".into(),
        ),
        (format!("GIT_CONFIG_VALUE_{at}").into(), file.into()),
        (GIT_CONFIG_COUNT.into(), (at + 1).to_string().into()),
    ]
}

/// T95-004: the attributes file a child's git reads so that it does not print the `.env` files it
/// keeps (a commit, a stash): to git they are binary, so `show`, `log -p`, `diff`, `stash show -p`
/// and `grep` say that they differ or match and show no line. The same rules as [`Policy::env`],
/// after the person's own global attributes. `None` in yolo, and when it cannot be written.
// shortcut: a repository's own `.gitattributes` outranks it, and git's objects can be decoded
// without git; docs/PROVIDERS.md says so.
pub fn git_attributes(reads: &EnvReads) -> Option<PathBuf> {
    let EnvReads::Allowed(files) = reads else {
        return None;
    };
    let mut tops: Vec<PathBuf> = (PROJECTS.lock().unwrap_or_else(|e| e.into_inner()).iter())
        .flat_map(|(root, trees)| std::iter::once(root).chain(trees))
        .filter_map(|dir| dir.ancestors().find(|a| a.join(".git").exists()))
        .map(Path::to_owned)
        .collect();
    tops.dedup();
    let rules = (built_in_env_rules().into_iter()).chain(env_rules(files));
    let lines: String = rules
        .flat_map(|rule| attribute_lines(&rule, &tops))
        .collect();
    static PERSONS: OnceLock<String> = OnceLock::new();
    let text = format!("{}\n{lines}", PERSONS.get_or_init(persons_attributes));
    // Named by what it says: a command that is allowed more has a file of its own.
    let hash = (text.bytes()).fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let dir = crate::state_dir()?.join("git-attributes");
    let path = dir.join(format!("{hash:016x}"));
    if std::fs::read_to_string(&path).is_ok_and(|now| now == text) {
        return Some(path);
    }
    let new = dir.join(format!("{hash:016x}.{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(&new, &text).ok()?;
    std::fs::rename(&new, &path).ok()?;
    Some(path)
}

/// The person's own global attributes (`core.attributesFile`, else git's default place), which
/// ours would hide.
fn persons_attributes() -> String {
    let none = EnvReads::Allowed(Vec::new());
    let set = std_command_in("git".as_ref(), None, Class::TeamGit, &none)
        .args(["config", "--type=path", "--get", "core.attributesFile"])
        // No repository: its own setting is not the person's.
        .env("GIT_DIR", "/nonexistent")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let set = (set.ok())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|path| !path.is_empty());
    let file = set.map(PathBuf::from).or_else(|| {
        let config = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty());
        let config = config.map(PathBuf::from);
        let config = config.or_else(|| Some(std::env::home_dir()?.join(".config")))?;
        Some(config.join("git/attributes"))
    });
    file.and_then(|f| std::fs::read_to_string(f).ok())
        .unwrap_or_default()
}

/// `rule` in git's attribute language, for the repositories at `tops`.
fn attribute_lines(rule: &EnvRule, tops: &[PathBuf]) -> Vec<String> {
    let value = if rule.open { "!diff" } else { "-diff" };
    let line = |pattern: &str| {
        let quoted = pattern.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{quoted}\" {value}\n")
    };
    let below = |path: &str| -> Vec<String> {
        (tops.iter())
            .filter_map(|top| path.strip_prefix(&format!("{}/", top.display())))
            .map(str::to_owned)
            .collect()
    };
    match &rule.files {
        EnvFiles::File(path) => below(&path.to_string_lossy())
            .iter()
            .map(|path| line(&format!("/{}", attribute_pattern(path, false))))
            .collect(),
        EnvFiles::Named(pattern) => {
            // Said of everything in a folder: of its `.env` files, the only ones closed here.
            let patterns = match pattern.strip_suffix('*') {
                Some(prefix) if rule.open && !crate::guarded_read(pattern) => {
                    let named = crate::read_rules(prefix).into_iter();
                    named.map(|(pattern, _)| pattern).collect()
                }
                _ => vec![pattern.clone()],
            };
            let lines = patterns.iter().flat_map(|pattern| {
                let relative = if pattern.starts_with('/') {
                    below(pattern)
                } else {
                    vec![pattern.clone()]
                };
                relative.into_iter().map(|p| {
                    // A rule's `*` crosses folders; git's does so alone in a pattern, or as `**/`.
                    let p = attribute_pattern(&p, true);
                    match p.rsplit_once('/') {
                        Some((dir, name)) if name.starts_with('*') => {
                            line(&format!("/{dir}/**/{name}"))
                        }
                        None if p.starts_with('*') => line(&p),
                        _ => line(&format!("/{p}")),
                    }
                })
            });
            lines.collect()
        }
    }
}

/// `path` as a pattern: a `wild` one keeps `*` and `?` and matches letters in any case, as the
/// rule does; everything else stands for itself.
fn attribute_pattern(path: &str, wild: bool) -> String {
    let mut out = String::new();
    for c in path.chars() {
        match c {
            '*' | '?' if wild => out.push(c),
            '*' | '?' | '[' | ']' | '\\' => out.extend(['\\', c]),
            c if wild && c.is_ascii_alphabetic() => {
                out.extend(['[', c.to_ascii_lowercase(), c.to_ascii_uppercase(), ']']);
            }
            c => out.push(c),
        }
    }
    out
}

/// `xdg-open` from `/usr/bin` or `/bin`, never from a `PATH` folder a command could write (the
/// openers of §4.4 run outside the isolation).
pub fn system_xdg_open() -> Option<&'static str> {
    ["/usr/bin/xdg-open", "/bin/xdg-open"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
}

/// Why a child that would start in `cwd` with `path` as its `PATH` (else the engine's) has no
/// `program` to run: `None` when there is one, else the error kind a spawn would give. For a
/// caller that words the failure itself (an MCP or language server that is not installed).
pub fn missing(
    program: impl AsRef<OsStr>,
    cwd: Option<&Path>,
    path: Option<&OsStr>,
) -> Option<std::io::ErrorKind> {
    let program = program.as_ref();
    if found(program, cwd, path).is_some() {
        return None;
    }
    let named = Path::new(program);
    let at = cwd.map_or_else(|| named.to_path_buf(), |dir| dir.join(named));
    Some(if program.to_string_lossy().contains('/') && at.is_file() {
        std::io::ErrorKind::PermissionDenied
    } else {
        std::io::ErrorKind::NotFound
    })
}

/// `program` as `exec` will find it now (a path is read from `cwd` when given, a bare name on
/// `path` when given, else on the engine's `PATH`): itself when it names a path that exists, else
/// the first executable file of that name.
fn found(program: &OsStr, cwd: Option<&Path>, path: Option<&OsStr>) -> Option<OsString> {
    let named = Path::new(program);
    if program.to_string_lossy().contains('/') {
        let at = cwd.map_or_else(|| named.to_path_buf(), |dir| dir.join(named));
        return is_executable(&at).then(|| program.to_owned());
    }
    let search = path
        .map(OsStr::to_owned)
        .or_else(|| std::env::var_os("PATH"))?;
    // A relative `PATH` folder is the child's: read from `cwd`, passed relative for its `execvp`.
    std::env::split_paths(&search)
        .map(|dir| dir.join(program))
        .find(|p| match cwd {
            Some(cwd) if p.is_relative() => is_executable(&cwd.join(p)),
            _ => is_executable(p),
        })
        .map(PathBuf::into_os_string)
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// The `process_wrap` wrapper of a [`command`] child: its own process group, killed and waited as
/// one (`ProcessGroupChild`, pgid = pid). With the launcher the child makes the group itself
/// (`setsid`); without one it is spawned as a group leader.
// shortcut: a kill sent before the launcher's first instructions ran finds no group yet (ESRCH);
// a child is signalled that early only when its spawn is dropped at once.
#[cfg(unix)]
#[derive(Debug, Clone, Copy)]
pub struct OwnGroup;

#[cfg(unix)]
impl process_wrap::tokio::CommandWrapper for OwnGroup {
    fn pre_spawn(
        &mut self,
        command: &mut tokio::process::Command,
        _core: &process_wrap::tokio::CommandWrap,
    ) -> std::io::Result<()> {
        let launched = LAUNCHER
            .get()
            .is_some_and(|l| command.as_std().get_program() == l);
        if !launched {
            command.process_group(0);
        }
        Ok(())
    }

    fn wrap_child(
        &mut self,
        inner: Box<dyn process_wrap::tokio::ChildWrapper>,
        core: &process_wrap::tokio::CommandWrap,
    ) -> std::io::Result<Box<dyn process_wrap::tokio::ChildWrapper>> {
        process_wrap::tokio::ProcessSession.wrap_child(inner, core)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_iso_argument_reads_back_and_refuses_anything_else() {
        let policy = Policy {
            env: vec![EnvRule {
                files: EnvFiles::Named("*.env".into()),
                open: false,
            }],
            closed: Vec::new(),
            open: Vec::new(),
            no_read: vec![
                Place::Folder("/d/model-keys".into()),
                Place::File("/d/mcp-catalog.key".into()),
                Place::Named {
                    under: "/d/team".into(),
                    name: "publish.key".into(),
                },
            ],
            no_write: vec!["/c".into(), "/d".into()],
            writable: vec![Place::Folder("/d/forge-auth".into())],
            brokers: vec!["/tmp/tmux-501".into()],
            anchors: vec!["/".into()],
        };
        let arg = format!("{ISO_ARG}{}", encode(&policy).unwrap());
        assert_eq!(decode(arg.as_ref()), Some(Iso::Policy(policy)));
        assert_eq!(decode("--iso=off".as_ref()), Some(Iso::Off));
        for bad in ["", "--iso=", "--iso=on", "--iso={", "off", "/bin/sh"] {
            assert_eq!(decode(bad.as_ref()), None, "{bad}");
        }
    }

    /// T95-001: the person's rules in their order, each `ask` or `deny` closing only the `.env`
    /// files it covers; what one command was allowed comes last.
    #[test]
    fn the_env_rules_are_the_built_in_ones_then_the_persons_then_the_commands() {
        let rule = |pattern: &str, open| EnvRule {
            files: EnvFiles::Named(pattern.into()),
            open,
        };
        assert_eq!(
            built_in_env_rules(),
            [
                rule("*.env", false),
                rule("*.env.*", false),
                rule("*.env.example", true)
            ]
        );
        set_person_reads(vec![
            ("/w/app/*.env".into(), true),
            ("/w/app/prod.env".into(), false),
            ("/w/secrets/*".into(), false),
            ("*.pem".into(), false),
        ]);
        let one = PathBuf::from("/w/app/prod.env");
        let mut rules = env_rules(std::slice::from_ref(&one));
        set_person_reads(Vec::new());
        assert_eq!(rules.pop().unwrap().files, EnvFiles::File(one));
        let person = &rules[rules.len() - 5..];
        assert_eq!(
            person,
            [
                rule("/w/app/*.env", true),
                rule("/w/app/prod.env", false),
                rule("/w/secrets/*.env", false),
                rule("/w/secrets/*.env.*", false),
                rule("/w/secrets/*.env.example", true),
            ]
        );
    }

    /// T95-004: the isolation's rules as git attributes, each for the repository it is below.
    #[test]
    fn the_env_rules_read_as_git_attributes() {
        let tops = [PathBuf::from("/w/a b"), PathBuf::from("/w/c")];
        let named = |pattern: &str, open| EnvRule {
            files: EnvFiles::Named(pattern.into()),
            open,
        };
        let file = |path: &str, open| EnvRule {
            files: EnvFiles::File(path.into()),
            open,
        };
        for (rule, lines) in [
            (named("*.e", false), &["\"*.[eE]\" -diff\n"][..]),
            (named("/w/c/*.e", true), &["\"*.[eE]\" !diff\n"]),
            (named("/w/c/s/*.e", true), &["\"/[sS]/**/*.[eE]\" !diff\n"]),
            (named("/w/c/x.e", true), &["\"/[xX].[eE]\" !diff\n"]),
            (named("/other/*.env", true), &[]),
            (
                named("*", true),
                &[
                    "\"*.[eE][nN][vV]\" !diff\n",
                    "\"*.[eE][nN][vV].*\" !diff\n",
                    "\"*.[eE][nN][vV].[eE][xX][aA][mM][pP][lL][eE]\" !diff\n",
                ],
            ),
            (
                file("/w/a b/d [x]/.env", true),
                &["\"/d \\\\[x\\\\]/.env\" !diff\n"],
            ),
            (file("/w/elsewhere/.env", true), &[]),
        ] {
            assert_eq!(attribute_lines(&rule, &tops), lines, "{rule:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn missing_reads_the_childs_path_and_folder() {
        let findable =
            |p: &OsStr, path: Option<&OsStr>, cwd: Option<&Path>| missing(p, cwd, path).is_none();
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let server = bin.join("only-here-sb0");
        hae_testkit::write_program(&server, "#!/bin/sh\n").unwrap();
        let name = OsStr::new("only-here-sb0");
        assert!(!findable(name, None, None));
        assert!(findable(name, Some(bin.as_os_str()), None));
        assert!(findable(
            "./bin/only-here-sb0".as_ref(),
            None,
            Some(tmp.path())
        ));
        assert!(!findable("./bin/only-here-sb0".as_ref(), None, None));
        assert!(findable(server.as_os_str(), None, None));
    }

    /// T84-003: which entries stay on the `PATH` of a child outside. The project is the only place
    /// judged here, so no entry goes for being under a temporary folder too.
    #[cfg(unix)]
    #[test]
    fn the_outside_path_loses_every_entry_that_leads_into_a_project() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (project, own) = (root.join("Project"), root.join("own"));
        std::fs::create_dir_all(project.join("bin")).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        symlink(project.join("bin"), own.join("linked")).unwrap();
        symlink("../Project/later", own.join("dangling")).unwrap();
        symlink("loop", own.join("loop")).unwrap();
        let places = [(file_id(&project), project.clone())];
        let kept = |entries: &[PathBuf]| {
            let kept = kept_path(&std::env::join_paths(entries).unwrap(), &places);
            std::env::split_paths(&kept).collect::<Vec<_>>()
        };
        let system: Vec<PathBuf> = std::env::split_paths(SYSTEM_PATH).collect();
        let mut gone = vec![
            project.clone(),
            project.join("bin"),
            project.join("not/yet"),
            own.join("linked"),
            own.join("dangling"),
            own.join("dangling/bin"),
            own.join("../Project/bin"),
            own.join("missing/../../Project"),
            own.join("loop"),
            "bin".into(),
            ".".into(),
            "".into(),
        ];
        if cfg!(target_os = "macos") {
            gone.push(root.join("PROJECT/BIN"));
            let data = Path::new("/System/Volumes/Data");
            gone.push(data.join(project.strip_prefix("/").unwrap()).join("bin"));
        }
        for entry in &gone {
            // Alone it leaves nothing, and a child never gets an empty `PATH`.
            assert_eq!(kept(std::slice::from_ref(entry)), system, "{entry:?}");
        }
        // What stays, in its order and as it is spelled.
        let stay = [own.join("missing"), "/usr/bin".into(), own.clone()];
        assert_eq!(kept(&[&gone[..], &stay[..]].concat()), stay);
    }

    /// T84-003: a project's worktrees are its workplaces from both sides, and one seen once stays
    /// one after a command deleted git's record of it.
    #[cfg(unix)]
    #[test]
    fn a_projects_worktrees_are_workplaces_and_stay_so() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (main, tree) = (root.join("main"), root.join("tree"));
        let record = main.join(".git/worktrees/tree");
        std::fs::create_dir_all(&record).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        let dot = tree.join(".git");
        std::fs::write(&dot, format!("gitdir: {}\n", record.display())).unwrap();
        std::fs::write(record.join("commondir"), "../..\n").unwrap();
        // As git writes it, and with `worktree.useRelativePaths`.
        for gitdir in [dot.display().to_string(), "../../../../tree/.git".into()] {
            std::fs::write(record.join("gitdir"), gitdir + "\n").unwrap();
            for side in [&main, &tree] {
                let seen = worktrees(side);
                assert!(seen.contains(&main) && seen.contains(&tree), "{seen:?}");
            }
        }
        let known = |loaded| workplaces(loaded).iter().any(|(_, place)| *place == tree);
        assert!(known(Some(&main)));
        std::fs::remove_dir_all(&record).unwrap();
        assert!(known(None));
        // A pipe where git keeps a file: read as nothing, never waited for.
        std::fs::remove_file(&dot).unwrap();
        nix::unistd::mkfifo(&dot, nix::sys::stat::Mode::S_IRWXU).unwrap();
        assert!(!worktrees(&tree).contains(&main));
    }

    /// T60-002: what may start with no policy.
    #[cfg(unix)]
    #[test]
    fn an_outside_program_is_a_resolved_system_file_nobody_can_write() {
        use std::os::unix::fs::PermissionsExt;
        // `sh` is the system's; any other bare name is looked up on `outside_path` (T84-003).
        let sh = PathBuf::from("/bin/sh");
        assert_eq!(outside_program("sh".as_ref()), Ok(sh.clone()));
        assert_eq!(outside_program("/bin/sh".as_ref()), Ok(sh));
        assert!(outside_program("/usr/bin/true".as_ref()).is_ok());
        for bad in [
            "./true",
            "bin/true",
            "no-such-program-t60",
            "/no/such/program",
            "env",
            "/usr/bin/env",
        ] {
            assert!(outside_program(bad.as_ref()).is_err(), "{bad}");
        }
        // A file the person's commands own, or one under a folder they own, is refused, and so is a
        // link there to a system file: a command can point it at `/bin/sh` (T84-003).
        let tmp = tempfile::tempdir().unwrap();
        let mine = tmp.path().join("srv");
        hae_testkit::write_program(&mine, "#!/bin/sh\n").unwrap();
        assert!(
            outside_program(mine.as_os_str())
                .unwrap_err()
                .contains("can be written")
        );
        let link = tmp.path().join("true");
        std::os::unix::fs::symlink("/usr/bin/true", &link).unwrap();
        assert!(
            outside_program(link.as_os_str())
                .unwrap_err()
                .contains("can be written")
        );
        // Closed by its mode, but the person's: a command can `chmod` it back.
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(replaceable(&mine) && !replaceable(Path::new("/usr/bin/true")));
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The interpreter line is read; `env` is refused, as is a writable interpreter.
        std::fs::write(&mine, "#!/usr/bin/env node\nx\n").unwrap();
        assert_eq!(script_head(&mine).as_deref(), Some("/usr/bin/env node"));
        std::fs::write(&mine, "#!/bin/sh\n").unwrap();
        assert_eq!(script_head(&mine).as_deref(), Some("/bin/sh"));
        assert_eq!(script_head(Path::new("/bin/sh")), None);
    }

    #[test]
    fn a_mode_not_full_has_a_start_line() {
        assert_eq!(Mode::Full.start_line(), None);
        let off = Mode::Off(Reason::NotBuilt).start_line().unwrap();
        assert!(
            off.starts_with("isolation: off: not built for this system. ")
                && off.ends_with("hae doctor says more."),
            "{off}"
        );
        let partly = Mode::ProcessOnly(Reason::NoSeccomp).start_line().unwrap();
        assert!(partly.starts_with("isolation: partly on: "), "{partly}");
    }
}
