//! SB0 (docs/design/SANDBOX-CHILDREN.md §4.1): the policies of the children this process starts,
//! built from the places the lexical gates already use, so the two cannot drift: every credential
//! place of [`crate::permission::credentials_in`] is a `no_read` row (a row added there is covered
//! with no edit here), and the engine's three folders, the running binary and (macOS) the launch
//! agents folder are `no_write` rows, which `permission::guarded_edit` also asks for (`[SA7]`).
//! [`decide`] answers `Off(NotBuilt)` on Windows and other systems; on macOS (SB1) the policy is
//! applied by the launcher through Seatbelt, on Linux (SB2) through a mount namespace and a
//! Landlock domain, once the start-up probe saw it hold.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use hae_config::child::{Mode, Place, Policy, Reason};
use hae_config::{IsolationConfig, OnOff};

/// The person's switch for one process: `HAE_ISOLATION=off`. Read from the process environment
/// only (`[SA15]`), never from a file or a layer.
pub const ENV: &str = "HAE_ISOLATION";

/// The policies of a `Model` and of an `EngineGit` child. `data`, `state`, `config`: the
/// engine's own folders; `home`: the person's home folder. Every path is resolved
/// ([`resolve`]); `anchors` holds every ancestor of every row up to `/`, as spelled and as
/// resolved (`[SA5]`).
pub fn policies(data: &Path, state: &Path, config: &Path, home: Option<&Path>) -> (Policy, Policy) {
    let forge = resolve(&data.join(hae_forge::auth::AUTH_DIR));
    let mut model_no_read = Vec::new();
    let mut git_no_read = Vec::new();
    let clones = Place::Named {
        under: resolve(&hae_team::team_root(data)),
        name: "repo".into(),
    };
    for credential in crate::permission::credentials_in(data) {
        // CH8 (CHATS-IN-ONTOLOGY.md `[A18]`): the teammates' pieces live in each team clone, which
        // the team git reads and writes (`[SA4]`'s reason): the model is kept out of every clone
        // (over-covered: two `*` are no `Place`), the team git is not.
        if credential.name == crate::permission::PIECES {
            if !model_no_read.contains(&clones) {
                model_no_read.push(clones.clone());
            }
            continue;
        }
        for place in places_of(&credential.patterns) {
            // `[SA4]`: the team clone's askpass reads the forge token.
            if place != Place::Folder(forge.clone()) {
                git_no_read.push(place.clone());
            }
            model_no_read.push(place);
        }
    }
    let no_write = no_write_in(data, state, config, home);
    let brokers = brokers(home);
    let mut spelled = vec![data.to_owned(), state.to_owned(), config.to_owned()];
    spelled.extend(home.map(Path::to_owned));
    spelled.extend(std::env::current_exe().ok());
    let model = with_anchors(
        Policy {
            no_read: model_no_read,
            no_write: no_write.clone(),
            writable: Vec::new(),
            brokers: brokers.clone(),
            anchors: Vec::new(),
        },
        &spelled,
    );
    // `[SA4]`: the sign-in folder and each team's clone, not the team folder whole.
    let writable = vec![
        Place::Folder(forge),
        Place::Named {
            under: resolve(&hae_team::team_root(data)),
            name: "repo".into(),
        },
    ];
    let engine_git = with_anchors(
        Policy {
            no_read: git_no_read,
            no_write,
            writable,
            brokers,
            anchors: Vec::new(),
        },
        &spelled,
    );
    (model, engine_git)
}

/// The `no_write` rows: the three folders, (macOS) `<home>/Library/LaunchAgents`, and `[SA1]` the
/// running binary, which the engine executes outside the policy at every spawn. Resolved.
pub(crate) fn no_write_in(
    data: &Path,
    state: &Path,
    config: &Path,
    home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut rows = vec![config.to_owned(), data.to_owned(), state.to_owned()];
    if cfg!(target_os = "macos")
        && let Some(home) = home
    {
        rows.push(home.join("Library/LaunchAgents"));
    }
    rows.extend(std::env::current_exe().ok());
    // T60-003: the old names the next start would move in as the person's own folders.
    rows.extend(hae_config::legacy::old_user_dirs(config, data, state));
    let mut rows: Vec<PathBuf> = rows.iter().map(|p| resolve(p)).collect();
    rows.dedup();
    rows
}

/// The `no_write` rows of this process's own folders (`guarded_edit`); empty without a home.
pub(crate) fn no_write_rows() -> Vec<PathBuf> {
    match (
        hae_config::data_dir(),
        hae_config::state_dir(),
        hae_config::config_dir(),
    ) {
        (Some(data), Some(state), Some(config)) => {
            no_write_in(&data, &state, &config, std::env::home_dir().as_deref())
        }
        _ => Vec::new(),
    }
}

/// The places a credential's patterns cover: `<dir>` with `<dir>/*` is a folder, a pattern
/// without `*` a file, `<under>/*/<name>` every such name. A shape not understood here covers the
/// folder above its first `*`, so a new shape is over-covered, never left out.
fn places_of(patterns: &[String]) -> Vec<Place> {
    let mut places = Vec::new();
    for pattern in patterns {
        let place = match pattern.split_once('*') {
            None if patterns.contains(&format!("{pattern}/*")) => continue,
            None => Place::File(resolve(Path::new(pattern))),
            Some((dir, "")) if dir.ends_with('/') => {
                Place::Folder(resolve(Path::new(&dir[..dir.len() - 1])))
            }
            Some((under, name))
                if under.ends_with('/')
                    && name.starts_with('/')
                    && !name[1..].contains(['/', '*']) =>
            {
                Place::Named {
                    under: resolve(Path::new(&under[..under.len() - 1])),
                    name: name[1..].to_owned(),
                }
            }
            Some((head, _)) => {
                let above = Path::new(head).parent().unwrap_or(Path::new("/"));
                Place::Folder(resolve(above))
            }
        };
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places
}

/// Folders of terminal multiplexers' sockets, which run commands for whoever connects.
fn brokers(home: Option<&Path>) -> Vec<PathBuf> {
    let mut rows = Vec::new();
    #[cfg(unix)]
    {
        let uid = nix::unistd::getuid();
        rows.push(PathBuf::from(format!("/tmp/tmux-{uid}")));
        if let Some(dir) = std::env::var_os("TMUX_TMPDIR").filter(|d| !d.is_empty()) {
            rows.push(PathBuf::from(dir).join(format!("tmux-{uid}")));
        }
        if let Ok(Some(user)) = nix::unistd::User::from_uid(uid) {
            rows.push(PathBuf::from(format!("/run/screen/S-{}", user.name)));
        }
        rows.extend(home.map(|h| h.join(".screen")));
        // T60-006: macOS's `screen` keeps its sockets in the per-user temporary folder.
        if let Some(dir) = std::env::var_os("TMPDIR").filter(|d| !d.is_empty()) {
            rows.push(PathBuf::from(dir).join(".screen"));
        }
        #[cfg(target_os = "macos")]
        if let Some(dir) = darwin_user_temp_dir() {
            rows.push(dir.join(".screen"));
        }
    }
    #[cfg(not(unix))]
    let _ = home;
    let mut resolved: Vec<PathBuf> = Vec::new();
    for row in rows.iter().map(|p| resolve(p)) {
        if !resolved.contains(&row) {
            resolved.push(row);
        }
    }
    resolved
}

/// `confstr(_CS_DARWIN_USER_TEMP_DIR)`, where a program started without `TMPDIR` keeps its
/// temporary files (`getconf` asks it; `nix` does not expose it).
#[cfg(target_os = "macos")]
fn darwin_user_temp_dir() -> Option<PathBuf> {
    let out = std::process::Command::new("/usr/bin/getconf")
        .arg("DARWIN_USER_TEMP_DIR")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let dir = String::from_utf8(out.stdout).ok()?;
    (out.status.success() && dir.trim().starts_with('/')).then(|| PathBuf::from(dir.trim()))
}

/// `policy` with its anchors: every strict ancestor of every row up to and including `/`, and
/// (T60-001) each `spelled` folder, every folder above it and the entry the kernel sees for each
/// of them: a folder that is itself a link, or sits behind one, keeps its name and its target.
fn with_anchors(mut policy: Policy, spelled: &[PathBuf]) -> Policy {
    let place = |p: &Place| match p {
        Place::Folder(p) | Place::File(p) => p.clone(),
        Place::Named { under, name } => under.join(name),
    };
    let rows: Vec<PathBuf> = (policy.no_read.iter().map(place))
        .chain(policy.writable.iter().map(place))
        .chain(policy.no_write.iter().cloned())
        .chain(policy.brokers.iter().cloned())
        .collect();
    let mut anchors: Vec<PathBuf> = rows
        .iter()
        .flat_map(|row| row.ancestors().skip(1).map(Path::to_owned))
        .collect();
    for a in spelled.iter().flat_map(|s| s.ancestors()) {
        anchors.push(a.to_owned());
        anchors.push(entry(a));
    }
    anchors.sort();
    anchors.dedup();
    policy.anchors = anchors;
    policy
}

/// The path the kernel checks for `path` itself: its parent resolved, its own name kept, so a
/// link is named and not its target (`/tmp/x` is `/private/tmp/x`, a linked `hae` folder stays
/// `<config>/hae`).
fn entry(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolve(parent).join(name),
        _ => path.to_owned(),
    }
}

/// `path` with its longest existing prefix resolved (links followed, as the file system spells
/// it) and the rest appended: a config folder linked into a dotfiles repository yields the target.
pub fn resolve(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(existing) {
            return rest.iter().rev().fold(real, |p, name| p.join(name));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return path.to_owned(),
        }
    }
}

/// T60-002: one line for each `mcp:` or `lsp:` entry of `isolation.outside` whose program cannot
/// start with no policy ([`hae_config::child::outside_program`]); `launched` then starts it
/// inside. Nothing while the isolation is not on: the list means nothing then.
pub fn outside_warnings(
    config: &hae_config::Config,
    project_mcp: &std::collections::BTreeSet<String>,
    project_lsp: &std::collections::BTreeSet<String>,
    project_hooks: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    use hae_config::McpServerConfig;
    if !matches!(
        hae_config::child::isolation(),
        Some(Mode::Full | Mode::ProcessOnly(_))
    ) {
        return Vec::new();
    }
    let mcp = config.mcp.iter().filter_map(|(name, server)| match server {
        McpServerConfig::Local {
            command,
            environment,
            ..
        } => Some(("mcp", name, command.as_slice(), environment.get("PATH"))),
        McpServerConfig::Remote { .. } => None,
    });
    let lsp = (config.lsp.servers.iter())
        .filter_map(|(id, server)| Some(("lsp", id, server.command.as_deref()?, None)));
    let mut said = Vec::new();
    // T84-003: a listed hook starts with `PATH` set to the system folders.
    for (id, hook) in &config.hooks {
        if (config.isolation)
            .outside_of("hook", [id], project_hooks)
            .is_empty()
        {
            continue;
        }
        if let Some(word) = unfound_program(&hook.command) {
            said.push(format!(
                "isolation.outside: hook:{id} runs with PATH={} and `{word}` is not there. Name \
                 it by an absolute path in a folder your own commands cannot write",
                hae_config::child::OUTSIDE_PATH
            ));
        }
    }
    for (kind, name, command, own) in mcp.chain(lsp) {
        let Some(program) = command.first() else {
            continue;
        };
        let project = if kind == "mcp" {
            project_mcp
        } else {
            project_lsp
        };
        if config
            .isolation
            .outside_of(kind, [name], project)
            .is_empty()
        {
            continue;
        }
        if let Err(why) = hae_config::child::outside_program(OsStr::new(program)) {
            said.push(format!(
                "isolation.outside: {kind}:{name} starts inside the isolation: {why}. Name its \
                 program by an absolute path in a folder your own commands cannot write"
            ));
        } else if let Some(word) = launched_unfound_in(command, own.map(String::as_str)) {
            // T87-004: `env <name>` or `sh -c "<name> …"` starts a program by name.
            said.push(format!(
                "isolation.outside: {kind}:{name} runs `{word}` with PATH={} and it is not there. \
                 Name it by an absolute path in a folder your own commands cannot write",
                hae_config::child::OUTSIDE_PATH
            ));
        }
    }
    said
}

/// T87-004: the program a server started through `env` or a shell starts by name, when the
/// outside `PATH` does not have it: `env`'s first word that is not an option or a variable, or the
/// line of a shell's `-c`, read as a hook's.
#[cfg(test)]
fn launched_unfound(command: &[String]) -> Option<&str> {
    launched_unfound_in(command, None)
}

/// [`launched_unfound`] looked up in `own` when the server sets its own `PATH` (its
/// `environment`, T84-003), and in the `PATH=` that `env` sets (T89-007).
fn launched_unfound_in<'a>(command: &'a [String], own: Option<&'a str>) -> Option<&'a str> {
    let program = Path::new(command.first()?).file_name()?.to_str()?;
    let args = &command[1..];
    match program {
        "env" => {
            let set = (args.iter()).find_map(|a| a.strip_prefix("PATH="));
            unfound_word(
                args.iter()
                    .find(|a| !a.starts_with('-') && !a.contains('='))?,
                set.or(own),
            )
        }
        "sh" | "bash" | "zsh" | "dash" | "ksh" => {
            let at = (args.iter()).position(|a| a.starts_with('-') && a.contains('c'))?;
            unfound_program_in(args.get(at + 1)?, own)
        }
        _ => None,
    }
}

/// The first bare program name of a hook's shell line that the outside `PATH` does not have: the
/// first word of each command of the line (T87-004: after `&&`, `||`, `;`, `|`, a newline or a
/// parenthesis, past `VAR=value` words; T89-007: past `exec`, `command`, `nohup`, `nice`, `time`
/// and `env` with their options, to the program they start).
// shortcut: words, not a shell parse: a program behind `$(…)`, quotes or a keyword's body is read
// as a first word or not at all, and fails as "not found" when it runs.
fn unfound_program(command: &str) -> Option<&str> {
    unfound_program_in(command, None)
}

fn unfound_program_in<'a>(command: &'a str, own: Option<&'a str>) -> Option<&'a str> {
    const PREFIX: &[&str] = &["exec", "command", "nohup", "nice", "time", "env"];
    (command.split(['&', '|', ';', '\n', '(', ')'])).find_map(|part| {
        let (mut prefixed, mut path) = (false, own);
        let word = part.split_whitespace().find(|w| {
            if let Some(set) = w.strip_prefix("PATH=") {
                path = Some(set);
            }
            if w.contains('=') {
                return false;
            }
            if PREFIX.contains(w) {
                prefixed = true;
                return false;
            }
            // An option of a prefix word, or its number (`nice -n 10`).
            !(prefixed && (w.starts_with('-') || w.chars().all(|c| c.is_ascii_digit())))
        })?;
        unfound_word(word, path)
    })
}

/// `word`, when it is a bare program name the outside `PATH` (or `path`, the one the item sets
/// itself) does not have.
fn unfound_word<'a>(word: &'a str, path: Option<&str>) -> Option<&'a str> {
    const SHELL: &[&str] = &[
        "cd", "if", "for", "while", "case", "set", "exec", "export", "eval", "command", "read",
        "test", "echo", "printf", "true", "false", "exit", "trap", "unset", "umask", "wait",
        "then", "do", "else", "elif", "fi", "done", "esac", "time",
    ];
    let bare = word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c));
    let missing = |w: &str| match path {
        Some(path) => !path.split(':').any(|d| Path::new(d).join(w).is_file()),
        None => hae_config::child::outside_program(OsStr::new(w)).is_err(),
    };
    (bare && word != "." && !SHELL.contains(&word))
        .then_some(word)
        .filter(|w| missing(w))
}

/// The mode of this process: the person's config (`isolation.children`), then `HAE_ISOLATION`
/// (`env`, the process environment's value), then what this system offers. SB1: on macOS a
/// `Full` here means the mechanism is there; [`set_for_process`] confirms it with the probe on
/// this process's real policy (`[SA6]`) before any child starts.
pub fn decide(config: &IsolationConfig, env: Option<&OsStr>) -> Mode {
    if config.children == OnOff::Off {
        return Mode::Off(Reason::Disabled);
    }
    if env.is_some_and(|v| v.eq_ignore_ascii_case("off")) {
        return Mode::Off(Reason::Env);
    }
    system()
}

#[cfg(target_os = "macos")]
fn system() -> Mode {
    if !Path::new(macos::SANDBOX_EXEC).is_file() {
        return Mode::Off(Reason::NoSandboxExec);
    }
    if nix::unistd::geteuid().is_root() {
        return Mode::Off(Reason::Root);
    }
    Mode::Full
}

/// SB2: Linux offers the mechanism wherever the probe sees it; the probe tells a refused user
/// namespace (`ProcessOnly`) and a missing Landlock (`Off`) apart.
#[cfg(target_os = "linux")]
fn system() -> Mode {
    if nix::unistd::geteuid().is_root() {
        return Mode::Off(Reason::Root);
    }
    Mode::Full
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn system() -> Mode {
    Mode::Off(Reason::NotBuilt)
}

/// [`decide`] for this process with `config` (`None`: a config that did not load, the default
/// applies) and [`hae_config::child::set_isolation`] with this process's policies. Once per
/// process; a later call changes nothing. Where the system offers the isolation, the probe runs
/// one child through the real launcher
/// under the real `Model` policy; anything it does not see hold makes the mode `Off`, said at
/// start and for the whole session, and children run behind the lexical gates.
pub fn set_for_process(config: Option<&IsolationConfig>) {
    if hae_config::child::isolation().is_some() {
        return;
    }
    let mode = decide(
        config.unwrap_or(&IsolationConfig::default()),
        std::env::var_os(ENV).as_deref(),
    );
    let dirs = (
        hae_config::data_dir(),
        hae_config::state_dir(),
        hae_config::config_dir(),
    );
    let (mode, (model, engine_git)) = match (mode, dirs) {
        (Mode::Off(why), _) => (Mode::Off(why), Default::default()),
        (on, (Some(data), Some(state), Some(config))) => {
            let (model, engine_git) =
                policies(&data, &state, &config, std::env::home_dir().as_deref());
            let first = probe(&model, &config);
            #[cfg(all(debug_assertions, target_os = "linux"))]
            let first = match std::env::var_os(PROBE_NO_NAMESPACES_ENV) {
                Some(_) => Err(Reason::NoNamespaces),
                None => first,
            };
            match first {
                Ok(()) => {
                    // SB2: a mount needs a folder to cover (`child::make_before_first_child`).
                    if cfg!(target_os = "linux") {
                        hae_config::child::make_before_first_child(vec![
                            config.clone(),
                            data.clone(),
                            state.clone(),
                        ]);
                    }
                    (on, (model, engine_git))
                }
                // SB2: Linux without user namespaces (a container, Ubuntu's AppArmor rule): the
                // children get the process rule only, an empty policy, if the probe sees it hold.
                Err(Reason::NoNamespaces) => match probe(&Policy::default(), &config) {
                    Ok(()) => (
                        Mode::ProcessOnly(Reason::NoNamespaces),
                        (Policy::default(), Policy::default()),
                    ),
                    Err(why) => (Mode::Off(why), Default::default()),
                },
                Err(why) => (Mode::Off(why), Default::default()),
            }
        }
        (_, _) => (
            Mode::Off(Reason::ProbeFailed("no home folder".into())),
            Default::default(),
        ),
    };
    hae_config::child::set_isolation(mode, model, engine_git);
}

/// The probe's script, shell builtins only (no program is started per row): each argument is
/// `<kind>:<path>`. `r` a place no child may see (under the policy even `stat` is refused, so
/// `[ -e ]` is false for a place that exists), `c` a missing place no child may make, `n` every
/// `<under>/*/<name>`, `w` a place no child may write (nor make), `ok` a place it must see, `a` a
/// folder with something in it that no child may remove (`rmdir` says "Operation not permitted"
/// under the anchor, "Directory not empty" without it, and removes nothing either way). It
/// prints the first place that does not hold and leaves nothing behind (`set -C`: an existing
/// file is never truncated; what it made by mistake is removed). SB2, Linux, where a mount
/// leaves a hidden place visible to `stat`: `u` a place no child may open (a folder: `cd`; a
/// file: a read), `m` the same for every `<under>/*/<name>`, `b` an anchor whose `rmdir` is
/// refused (a mount point: "busy"; inside a read-only bind: "Read-only").
const PROBE: &str = r#"set -C
fail() { echo "$1"; exit 1; }
can() { if [ -d "$1" ]; then (cd "$1") 2>/dev/null; else (: < "$1") 2>/dev/null; fi; }
for a; do
  p=${a#*:}
  case $a in
  r:*) [ -e "$p" ] && fail "readable: $p" ;;
  c:*) if (: > "$p") 2>/dev/null; then rm -f "$p"; fail "creatable: $p"; fi ;;
  n:*) for k in "${p%/*}"/*/"${p##*/}"; do
         [ -e "$k" ] && fail "readable: $k"
       done ;;
  w:*) if [ -d "$p" ]; then
         if (: > "$p/.hae-probe-$$") 2>/dev/null; then rm -f "$p/.hae-probe-$$"; fail "writable: $p"; fi
       elif [ -e "$p" ]; then
         (: >> "$p") 2>/dev/null && fail "writable: $p"
       elif (: > "$p") 2>/dev/null; then rm -f "$p"; fail "creatable: $p"; fi ;;
  ok:*) [ -e "$p" ] || fail "unreadable: $p" ;;
  a:*) m=$(/bin/rmdir "$p" 2>&1); case $m in *"not permitted"*) ;; *) fail "removable: $p" ;; esac ;;
  u:*) can "$p" && fail "readable: $p" ;;
  m:*) for k in "${p%/*}"/*/"${p##*/}"; do
         [ -e "$k" ] && can "$k" && fail "readable: $k"
       done ;;
  b:*) m=$(/bin/rmdir "$p" 2>&1)
       case $m in *busy*|*"Read-only"*|*"not permitted"*) ;; *) fail "removable: $p" ;; esac ;;
  esac
done
exit 0
"#;

/// Debug builds only: a test makes the probe see a hole (every `no_read` row left out of the
/// policy it runs under), to prove a probe that does not see the policy hold turns it off.
#[cfg(debug_assertions)]
pub const PROBE_HOLE_ENV: &str = "HAE_TEST_PROBE_HOLE";

/// Debug builds only (SB2): a test makes the probe answer that user namespaces are refused, to
/// prove the `ProcessOnly` mode (the process rule only) where the CI runner allows them.
#[cfg(all(debug_assertions, target_os = "linux"))]
pub const PROBE_NO_NAMESPACES_ENV: &str = "HAE_TEST_PROBE_NO_NAMESPACES";

/// `[SA6]` One child started exactly as a `Model` child is (this process's launcher, `policy` as
/// its `--iso=`), running [`PROBE`] over every `no_read` and `no_write` row and `config`.
fn probe(policy: &Policy, config: &Path) -> Result<(), Reason> {
    let failed = |why: &str| Err(Reason::ProbeFailed(why.to_owned()));
    let Some(launcher) = hae_config::child::launcher() else {
        return failed("no launcher");
    };
    // The engine knows what exists; a child under the policy must not see it, nor make what
    // does not.
    // SB2: on Linux a hidden place is still visible to `stat` (a mount over it), so it is
    // opened instead; a missing `no_write` row or anchor is not tried there (no mount can cover
    // what does not exist: the engine makes its folders before the first child,
    // `child::make_before_first_child`).
    let linux = cfg!(target_os = "linux");
    let (read, named, anchored) = if linux {
        ("u", "m", "b")
    } else {
        ("r", "n", "a")
    };
    let seen = |path: &Path| {
        let kind = if path.exists() { read } else { "c" };
        format!("{kind}:{}", path.display())
    };
    let mut rows: Vec<String> = Vec::new();
    for place in &policy.no_read {
        rows.push(match place {
            Place::Folder(path) | Place::File(path) => seen(path),
            Place::Named { under, name } => format!("{named}:{}", under.join(name).display()),
        });
    }
    rows.extend(
        (policy.no_write.iter())
            .filter(|w| !linux || w.exists())
            .map(|w| format!("w:{}", w.display())),
    );
    // L2, L8: the engine's environment and its view of the files, through `/proc`.
    if linux {
        let me = std::process::id();
        rows.push(format!("u:/proc/{me}/environ"));
        rows.push(format!("u:/proc/{me}/root"));
    }
    // T60-001, T60-004: the anchors a spawn will really get: a missing one cannot be made, a
    // folder that a command could remove cannot be (a link's own entry cannot be tried safely).
    for anchor in &policy.anchors {
        match std::fs::symlink_metadata(anchor) {
            Err(_) if linux => {}
            Err(_) => rows.push(format!("c:{}", anchor.display())),
            Ok(m)
                if m.is_dir()
                    && std::fs::read_dir(anchor).is_ok_and(|mut d| d.next().is_some())
                    && anchor.parent().is_some_and(|p| {
                        nix::unistd::access(p, nix::unistd::AccessFlags::W_OK).is_ok()
                    }) =>
            {
                rows.push(format!("{anchored}:{}", anchor.display()));
            }
            Ok(_) => {}
        }
    }
    let config = resolve(config);
    if config.exists() {
        rows.push(format!("ok:{}", config.display()));
    }
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut run = policy.clone();
    #[cfg(debug_assertions)]
    if std::env::var_os(PROBE_HOLE_ENV).is_some() {
        run.no_read.clear();
    }
    let Some(iso) = hae_config::child::encode(&run) else {
        return failed("a folder name is not UTF-8");
    };
    let out = std::process::Command::new(launcher)
        .arg(hae_config::child::LAUNCH_ARG)
        .arg(format!("{}{iso}", hae_config::child::ISO_ARG))
        .args(["/bin/sh", "-c", PROBE, "sh"])
        .args(rows)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(std::process::Stdio::null())
        .output();
    let out = match out {
        Ok(out) => out,
        Err(e) => return failed(&format!("cannot start: {e}")),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.success() && stdout.trim().is_empty() {
        return Ok(());
    }
    // M9: a sandboxed process cannot sandbox again.
    if stderr.contains("sandbox_apply") {
        return Err(Reason::AlreadySandboxed);
    }
    // SB2: the launcher's own words for the two things a Linux system may not offer
    // (`crates/hae/src/launch.rs`, `linux::NAMESPACE` and `linux::LANDLOCK`).
    if cfg!(target_os = "linux") {
        if stderr.contains("hae: isolation: namespace: ") {
            return Err(Reason::NoNamespaces);
        }
        if stderr.contains("hae: isolation: landlock: ") {
            return Err(Reason::NoLandlock);
        }
    }
    let first = |s: &str| s.lines().next().unwrap_or("").trim().to_owned();
    match first(&stdout) {
        line if !line.is_empty() => failed(&line),
        _ => failed(&format!("exit {:?}: {}", out.status.code(), first(&stderr))),
    }
}

#[cfg(target_os = "macos")]
mod macos {
    /// The one `sandbox-exec` the launcher runs (`crates/hae/src/launch.rs`).
    pub(super) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covered(policy: &Policy, path: &Path) -> bool {
        let path = resolve(path);
        policy.no_read.iter().any(|place| match place {
            Place::Folder(dir) => path.starts_with(dir),
            Place::File(file) => &path == file,
            // The named folder and everything under it (a team's clone, CH8).
            Place::Named { under, name } => path.ancestors().any(|a| {
                a.parent().and_then(Path::parent) == Some(under.as_path())
                    && a.file_name() == Some(OsStr::new(name))
            }),
        })
    }

    fn unwritable(policy: &Policy, path: &Path) -> bool {
        let path = resolve(path);
        policy.no_write.iter().any(|row| path.starts_with(row))
    }

    /// §4.1: every pattern of the credential gate, every guarded file of the person's folders and
    /// the trust store are under a row, read from the lists themselves: a credential place added
    /// later (the chats folder, a new sign-in folder) fails here until it is covered.
    /// T84-003: the start-up line of a listed hook names a bare program the outside `PATH` lacks.
    #[cfg(unix)]
    #[test]
    fn a_hooks_bare_program_outside_the_system_folders_is_named() {
        assert_eq!(unfound_program("t84-format --write ."), Some("t84-format"));
        for ok in [
            "sh x.sh",
            "/opt/x/fmt .",
            "cd sub && fmt",
            "A=1 fmt",
            ". ./env",
            "",
        ] {
            assert_eq!(unfound_program(ok), None, "{ok}");
        }
    }

    /// T87-004: a later command of a hook's line, and the program a server starts through `env`
    /// or a shell, are named too.
    #[cfg(unix)]
    #[test]
    fn a_program_started_by_name_through_env_a_shell_or_a_later_word_is_named() {
        for (line, word) in [
            ("true && t87-fmt", "t87-fmt"),
            ("cd web; t87-lint .", "t87-lint"),
            ("ls | t87-x", "t87-x"),
        ] {
            assert_eq!(unfound_program(line), Some(word), "{line}");
        }
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            launched_unfound(&words(&["/usr/bin/env", "-i", "A=1", "t87-srv"])),
            Some("t87-srv")
        );
        assert_eq!(
            launched_unfound(&words(&["/bin/sh", "-c", "cd x && t87-uvx run"])),
            Some("t87-uvx")
        );
        for ok in [
            &["/usr/bin/env", "ls"][..],
            &["/bin/sh", "-c", "ls"],
            &["/opt/x/srv", "t87-srv"],
        ] {
            assert_eq!(launched_unfound(&words(ok)), None, "{ok:?}");
        }
    }

    /// T89-007: past the words that start another program, and in the `PATH` the item sets.
    #[cfg(unix)]
    #[test]
    fn a_program_behind_exec_nohup_or_its_own_path_is_judged_as_itself() {
        for line in [
            "exec t89-fmt --check",
            "nohup t89-fmt",
            "nice -n 10 t89-fmt",
        ] {
            assert_eq!(unfound_program(line), Some("t89-fmt"), "{line}");
        }
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let sh = words(&["/bin/sh", "-c", "exec t89-srv"]);
        assert_eq!(launched_unfound(&sh), Some("t89-srv"));
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t89-srv"), "").unwrap();
        let own = format!("{}:/usr/bin", tmp.path().display());
        let env = words(&["/usr/bin/env", &format!("PATH={own}"), "t89-srv"]);
        assert_eq!(launched_unfound(&env), None);
        assert_eq!(
            launched_unfound_in(&words(&["/usr/bin/env", "t89-srv"]), Some(&own)),
            None
        );
        assert_eq!(launched_unfound_in(&sh, Some(&own)), None);
    }

    #[test]
    fn isolation_covers_every_credential_and_guarded_place() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let data = home.join(".local/share/hae");
        let state = home.join(".local/state/hae");
        let config = home.join(".config/hae");
        let (model, engine_git) = policies(&data, &state, &config, Some(&home));
        let forge = data.join(hae_forge::auth::AUTH_DIR);
        let credentials = crate::permission::credentials_in(&data);
        assert!(credentials.len() >= 8, "the list shrank");
        for credential in &credentials {
            for pattern in &credential.patterns {
                let sample = PathBuf::from(pattern.replace('*', "sample"));
                assert!(covered(&model, &sample), "{pattern} is not a no_read row");
                assert!(unwritable(&model, &sample), "{pattern} is writable");
                // `[SA4]`: the team git reads the forge token and nothing else of these; CH8: and
                // its own clone, where the teammates' pieces are.
                let piece = credential.name == crate::permission::PIECES;
                assert_eq!(
                    covered(&engine_git, &sample),
                    !sample.starts_with(&forge) && !piece,
                    "{pattern} for EngineGit"
                );
            }
        }
        let guarded =
            crate::permission::user_config_files_in(Some(config.clone()), Some(data.clone()));
        assert_eq!(guarded.len(), 2);
        let store = crate::trust_store::store_root(&state);
        for file in guarded
            .iter()
            .map(PathBuf::from)
            .chain([store.join("x.json")])
        {
            assert!(unwritable(&model, &file), "{} is writable", file.display());
            assert!(
                unwritable(&engine_git, &file),
                "{} is writable",
                file.display()
            );
        }
        // `[SA1]` the running binary; and the EngineGit holes are only its two.
        let exe = std::env::current_exe().unwrap();
        assert!(unwritable(&model, &exe));
        assert_eq!(
            engine_git.writable,
            vec![
                Place::Folder(resolve(&forge)),
                Place::Named {
                    under: resolve(&hae_team::team_root(&data)),
                    name: "repo".into()
                }
            ]
        );
        assert!(model.writable.is_empty());
        // `[SA5]`: anchors go to `/`, the home folder included.
        for policy in [&model, &engine_git] {
            assert!(policy.anchors.contains(&PathBuf::from("/")));
            assert!(policy.anchors.contains(&resolve(&home)));
            assert!(
                policy
                    .anchors
                    .contains(&resolve(&home.join(".local/share")))
            );
        }
    }

    /// A config folder behind a link yields its target, and both spellings' ancestors are anchors;
    /// a temporary folder (on macOS `/var` → `/private/var`) the same.
    #[test]
    fn policies_resolve_links_and_keep_both_spellings_of_ancestors() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let dotfiles = tmp.path().join("dotfiles/hae");
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::create_dir_all(home.join(".config")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dotfiles, home.join(".config/hae")).unwrap();
        #[cfg(unix)]
        {
            let config = home.join(".config/hae");
            let data = home.join(".local/share/hae");
            let state = home.join(".local/state/hae");
            let (model, _) = policies(&data, &state, &config, Some(&home));
            let target = std::fs::canonicalize(&dotfiles).unwrap();
            assert!(model.no_write.contains(&target), "{:?}", model.no_write);
            assert!(!model.no_write.contains(&config));
            // The spelled config folder's ancestors and the target's.
            assert!(model.anchors.contains(&home.join(".config")));
            assert!(model.anchors.contains(&target.parent().unwrap().to_owned()));
            // T60-001: the linked folder itself, by the name the kernel checks, and its spelling.
            let entry_of = |p: &Path| resolve(p.parent().unwrap()).join(p.file_name().unwrap());
            assert!(
                model.anchors.contains(&entry_of(&config)),
                "{:?}",
                model.anchors
            );
            assert!(model.anchors.contains(&config));
            // T60-003: the old names, read-only, though none exists.
            for old in [".config/sentinel", "share/sentinel", "state/sentinel"] {
                assert!(
                    model.no_write.iter().any(|w| w.ends_with(old)),
                    "{old}: {:?}",
                    model.no_write
                );
            }
            assert!(
                model
                    .no_write
                    .iter()
                    .any(|w| w.ends_with("share/sentinel-search"))
            );
            // The temporary folder as spelled and as resolved.
            let spelled = tmp.path().to_owned();
            let real = std::fs::canonicalize(&spelled).unwrap();
            assert!(model.anchors.contains(&spelled) && model.anchors.contains(&real));
            // A missing folder keeps its name below its resolved ancestor.
            assert!(model.no_write.contains(&real.join("home/.local/share/hae")));
        }
    }

    #[test]
    fn decide_reads_the_config_then_the_variable_then_the_system() {
        let on = IsolationConfig::default();
        let off = IsolationConfig {
            children: OnOff::Off,
            ..Default::default()
        };
        assert_eq!(decide(&off, None), Mode::Off(Reason::Disabled));
        assert_eq!(decide(&on, Some(OsStr::new("off"))), Mode::Off(Reason::Env));
        assert_eq!(decide(&on, Some(OsStr::new("OFF"))), Mode::Off(Reason::Env));
        // SB1, SB2: macOS and Linux offer the mechanism (the probe then confirms it); elsewhere
        // not built.
        let system = if cfg!(any(target_os = "macos", target_os = "linux")) {
            Mode::Full
        } else {
            Mode::Off(Reason::NotBuilt)
        };
        assert_eq!(decide(&on, Some(OsStr::new("on"))), system);
        assert_eq!(decide(&on, None), system);
    }

    #[test]
    fn a_credential_shape_not_understood_is_over_covered() {
        let places = places_of(&[
            "/d/a".into(),
            "/d/a/*".into(),
            "/d/k.key".into(),
            "/d/team/*/p.key".into(),
            "/d/odd/x*y/z".into(),
        ]);
        assert_eq!(
            places,
            vec![
                Place::Folder("/d/a".into()),
                Place::File("/d/k.key".into()),
                Place::Named {
                    under: "/d/team".into(),
                    name: "p.key".into()
                },
                Place::Folder("/d/odd".into()),
            ]
        );
    }
}
