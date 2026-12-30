//! SB0 (docs/design/SANDBOX-CHILDREN.md §4.1): the policies of the children this process starts,
//! built from the places the lexical gates already use, so the two cannot drift: every credential
//! place of [`crate::permission::credentials_in`] is a `no_read` row (a row added there is covered
//! with no edit here), and the engine's three folders, the running binary and (macOS) the launch
//! agents folder are `no_write` rows, which `permission::guarded_edit` also asks for (`[SA7]`).
//! [`decide`] answers `Off(NotBuilt)` on Windows. The launcher applies the policy once the
//! start-up probe saw it hold: through Seatbelt on macOS (SB1), through a supervisor of the
//! program's system calls on Linux (T104, `crates/hae-isolation`).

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
    // T146-004: every chat's tool outputs saved whole, which are that chat's text. Only here, not
    // in the tools' table: `read` opens a chat's own (T30-008).
    let outputs = Place::Folder(resolve(&data.join("tool-output")));
    git_no_read.push(outputs.clone());
    model_no_read.push(outputs);
    // Both policies: git needs a browser's folder no more than a command does.
    for dir in home.map_or_else(Vec::new, |home| {
        crate::permission::browsers_in(home, Some(config), cfg!(target_os = "macos"))
    }) {
        let place = Place::Folder(resolve(&dir));
        for rows in [&mut model_no_read, &mut git_no_read] {
            if !rows.contains(&place) {
                rows.push(place.clone());
            }
        }
    }
    let no_write = no_write_in(data, state, config, home);
    let brokers = brokers(home, state);
    let mut spelled = vec![data.to_owned(), state.to_owned(), config.to_owned()];
    spelled.extend(home.map(Path::to_owned));
    spelled.extend(std::env::current_exe().ok());
    spelled.extend(app_places(data, home));
    // A `~/.gitconfig` that is a link into a dotfiles folder stays that link.
    spelled.extend(git_config_places(config, home));
    let model = with_anchors(
        Policy {
            no_read: model_no_read,
            // T146-004: all of the engine's data and state (no-write rows already), but for what
            // a command is started in or told to run or read.
            closed: vec![resolve(data), resolve(state)],
            open: vec![
                // The folder of a chat with no folder: its commands start there.
                resolve(&data.join(hae_config::places::NO_PROJECT)),
                // An installed skill's files, which a command is told to run.
                resolve(&data.join(hae_skills::store::STORE_DIR)),
                // The attributes file a command's own git is pointed at.
                resolve(&state.join("git-attributes")),
            ],
            env: hae_config::child::built_in_env_rules(),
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
            // Not a command of the agent: the team's git works in the team clones.
            closed: Vec::new(),
            open: Vec::new(),
            env: Vec::new(),
            no_write,
            writable,
            brokers,
            anchors: Vec::new(),
        },
        &spelled,
    );
    (model, engine_git)
}

/// S10, `[D14]` (DESKTOP-APP.md): the desktop app, which the person's next click runs outside the
/// isolation: the window's program beside the real file of the running `hae`, the bundle (macOS), the
/// menu's entry and icon (Linux, where `install.sh` writes them), and the app's own file where an
/// app started from its icon has it, without the person's `XDG_STATE_HOME`. T134-006: and both
/// programs where the install line puts them, whichever `hae` runs this session, with the folder
/// `install.sh` makes there ([`INSTALL_STAGE`]).
fn app_places(data: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut places = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let name = format!("hae-app{}", std::env::consts::EXE_SUFFIX);
        let exe = resolve(&exe);
        places.push(exe.with_file_name(name));
        places.push(exe.with_file_name(INSTALL_STAGE));
    }
    if let Some(home) = home {
        places.push(home.join(".local/state/hae/app.json"));
        // T140-003: where an engine of the app without the person's XDG folders keeps an update's stamp
        // and lock, and its installer's private folder, whatever this session's own folders are.
        places.extend([".local/state/hae", ".local/share/hae"].map(|dir| home.join(dir)));
        places.extend(["hae", "hae-app", INSTALL_STAGE].map(|n| home.join(".local/bin").join(n)));
        if cfg!(target_os = "macos") {
            let app = home.join("Applications/Haecceity.app");
            // T131-002: what the icon starts, whichever `hae` runs this session.
            places.extend(started(
                &app.join("Contents/Resources/engine-path"),
                "",
                "hae",
            ));
            places.push(app);
            places.push(home.join("Applications").join(INSTALL_STAGE));
        }
    }
    if cfg!(target_os = "linux")
        && let Some(share) = data.parent()
    {
        let entry = share.join("applications/haecceity.desktop");
        if let Some(app) = started(&entry, "Exec=", "hae-app") {
            places.push(app.with_file_name("hae"));
            places.push(app);
        }
        places.push(entry);
        places.push(share.join("icons/hicolor/512x512/apps/haecceity.png"));
    }
    places
}

/// The folder `install.sh` makes its files in when the data folder, its first choice (a row too), is
/// on another disk than their place: a rename needs one disk.
const INSTALL_STAGE: &str = ".hae-install";

/// T134-005: the person's global git config, which every git of theirs outside the isolation obeys,
/// as programs too: git's two places (`<config>/git` whole: its attributes and ignore files),
/// `GIT_CONFIG_GLOBAL`, every file these include, whatever its condition, and the files and folders
/// they name whose content git obeys (attributes, ignore, hooks) or trusts (`http.*` certificate
/// authorities, which the team clone's git takes over).
fn git_config_places(config: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let set = |name: &str| {
        let value = std::env::var_os(name).map(PathBuf::from);
        value.filter(|path| path.is_absolute())
    };
    let mut places: Vec<PathBuf> = Vec::new();
    let folders = (config.parent().map(Path::to_owned).into_iter())
        .chain(set("XDG_CONFIG_HOME"))
        .chain(home.map(|h| h.join(".config")));
    places.extend(folders.map(|dir| dir.join("git")));
    let mut files: Vec<PathBuf> = places.iter().map(|dir| dir.join("config")).collect();
    let single = [home.map(|h| h.join(".gitconfig")), set("GIT_CONFIG_GLOBAL")];
    files.extend(single.iter().flatten().cloned());
    places.extend(single.into_iter().flatten());
    let mut at = 0;
    // git stops at ten levels of includes; a loop ends since a file is taken once.
    while let Some(file) = files.get(at).cloned() {
        at += 1;
        let Ok((_, bytes)) = hae_config::opened::read_judged(&file) else {
            continue;
        };
        for (key, value) in git_settings(&String::from_utf8_lossy(&bytes)) {
            let include = matches!(&*key, "include.path" | "includeif.path");
            let named = matches!(
                &*key,
                "core.attributesfile"
                    | "core.excludesfile"
                    | "core.hookspath"
                    | "http.sslcainfo"
                    | "http.sslcapath"
            );
            // A relative include is beside the file that names it, by its name or behind its link.
            // A relative hooks folder is each repository's own.
            let real = resolve(&file);
            let paths = match (value.strip_prefix("~/"), home) {
                (Some(rest), Some(home)) => vec![home.join(rest)],
                _ if include => [&file, &real]
                    .iter()
                    .filter_map(|f| Some(f.parent()?.join(&value)))
                    .collect(),
                _ => vec![PathBuf::from(&value)],
            };
            for path in paths.into_iter().filter(|p| p.is_absolute()) {
                if include && !files.contains(&path) && files.len() < 256 {
                    files.push(path.clone());
                }
                if include || named {
                    places.push(path);
                }
            }
        }
    }
    // `/dev/null` stays writable, and so does the home folder.
    places.retain(|p| {
        let real = resolve(p);
        !real.starts_with("/dev") && !home.is_some_and(|h| resolve(h).starts_with(&real))
    });
    places
}

/// The settings of a git config file, `section.key` in lower case without the subsection. Read here
/// and not by `git`, which a command could have replaced on `PATH`, and no isolation is decided yet.
fn git_settings(text: &str) -> Vec<(String, String)> {
    let mut settings = Vec::new();
    let mut section = String::new();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '#' | ';' => while chars.next_if(|c| *c != '\n').is_some() {},
            '[' => {
                let (mut header, mut quoted) = (String::new(), false);
                while let Some(c) = chars.next() {
                    match c {
                        '"' => quoted = !quoted,
                        '\\' if quoted => drop(chars.next()),
                        ']' if !quoted => break,
                        _ => {}
                    }
                    header.push(c);
                }
                let name = header.split(|c: char| c.is_whitespace() || matches!(c, '"' | '.'));
                section = name.map(str::to_lowercase).next().unwrap_or_default();
            }
            c if c.is_ascii_alphabetic() => {
                let mut key = c.to_ascii_lowercase().to_string();
                while let Some(c) = chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '-') {
                    key.push(c.to_ascii_lowercase());
                }
                while chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
                if chars.next_if_eq(&'=').is_none() {
                    continue;
                }
                let (mut value, mut quoted, mut kept) = (String::new(), false, 0);
                while let Some(c) = chars.next_if(|c| *c != '\n') {
                    match c {
                        '"' => quoted = !quoted,
                        '\\' => match chars.next() {
                            Some('\n') | None => {}
                            Some('\r') => drop(chars.next_if_eq(&'\n')),
                            Some('n') => value.push('\n'),
                            Some('t') => value.push('\t'),
                            Some(c) => value.push(c),
                        },
                        '#' | ';' if !quoted => {
                            while chars.next_if(|c| *c != '\n').is_some() {}
                            continue;
                        }
                        c if c.is_whitespace() && !quoted => {
                            if !value.is_empty() {
                                value.push(c);
                            }
                            continue;
                        }
                        c => value.push(c),
                    }
                    kept = value.len();
                }
                value.truncate(kept);
                settings.push((format!("{section}.{key}"), value));
            }
            _ => {}
        }
    }
    settings
}

/// The program a file of `install.sh` names on the line that starts with `key`, bare or quoted: an
/// absolute path to a program called `name`, else nothing (no row for a folder a stray text names).
fn started(file: &Path, key: &str, name: &str) -> Option<PathBuf> {
    let bytes = hae_config::opened::read_no_link(file).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let named = text.lines().find_map(|line| line.strip_prefix(key))?;
    let path = PathBuf::from(named.trim_matches('"'));
    (path.is_absolute() && path.file_name() == Some(OsStr::new(name))).then_some(path)
}

/// The `no_write` rows: the three folders, (macOS) `<home>/Library/LaunchAgents`, `[SA1]` the
/// running binary, which the engine executes outside the policy at every spawn, the desktop app and
/// the installed programs ([`app_places`]) and the person's global git config
/// ([`git_config_places`]). Resolved.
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
    rows.extend(app_places(data, home));
    rows.extend(git_config_places(config, home));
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

/// Folders of terminal multiplexers' sockets, which run commands for whoever connects, and of the
/// desktop app's (`[D13]`), which opens a window: in `state`, and where an app started from its icon
/// has it.
fn brokers(home: Option<&Path>, state: &Path) -> Vec<PathBuf> {
    let mut rows = vec![state.join("app")];
    rows.extend(home.map(|h| h.join(".local/state/hae/app")));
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
        // T117-004: zellij and abduco, and the folders the environment names. A socket anywhere
        // else is closed by what it is (`hae_config::child::MULTIPLEXERS`).
        let set = |name: &str| {
            std::env::var_os(name)
                .filter(|d| !d.is_empty())
                .map(PathBuf::from)
                .filter(|d| d.is_absolute())
        };
        let mut temps = vec![PathBuf::from("/tmp")];
        temps.extend(set("TMPDIR"));
        #[cfg(target_os = "macos")]
        temps.extend(darwin_user_temp_dir());
        for temp in &temps {
            rows.push(temp.join(format!("zellij-{uid}")));
            rows.push(temp.join("abduco"));
        }
        rows.extend(home.map(|h| h.join(".abduco")));
        rows.extend(set("ABDUCO_SOCKET_DIR").map(|d| d.join("abduco")));
        rows.extend(set("XDG_RUNTIME_DIR").map(|d| d.join("zellij")));
        // A folder that holds the home or the temporary folder would close everything in it.
        let narrow = |d: &PathBuf| {
            !temps.iter().any(|t| t.starts_with(d)) && !home.is_some_and(|h| h.starts_with(d))
        };
        rows.extend(set("SCREENDIR").filter(narrow));
        rows.extend(set("ZELLIJ_SOCKET_DIR").filter(narrow));
        // `TMUX` is `<socket>,<server pid>,<session>`.
        rows.extend(
            std::env::var("TMUX")
                .ok()
                .and_then(|v| v.split(',').next().map(PathBuf::from))
                .filter(|p| p.is_absolute()),
        );
    }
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
        .chain(policy.closed.iter().cloned())
        .chain(policy.open.iter().cloned())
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

/// Whether children run under a policy, so that `isolation.outside` means something.
fn on() -> bool {
    matches!(
        hae_config::child::isolation(),
        Some(Mode::Full | Mode::ProcessOnly(_))
    )
}

/// T60-002, T84-003: one line for each entry of `isolation.outside` whose program cannot start
/// with no policy ([`hae_config::child::outside_program`], a hook's by [`outside_line`]) and so
/// starts inside, and one (T87-004) for each whose later program the outside `PATH` does not have.
/// Nothing while the isolation is not on: the list means nothing then.
pub fn outside_warnings(
    config: &hae_config::Config,
    project_mcp: &std::collections::BTreeSet<String>,
    project_lsp: &std::collections::BTreeSet<String>,
    project_hooks: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    use hae_config::McpServerConfig;
    if !on() {
        return Vec::new();
    }
    let starts_inside = |kind: &str, name: &str, why: &str| {
        format!(
            "isolation.outside: {kind}:{name} starts inside the isolation: {why}. To run it \
             outside, install its program in a folder your own commands cannot write, or name such \
             a copy by its full path"
        )
    };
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
    for (id, hook) in &config.hooks {
        if (config.isolation)
            .outside_of("hook", [id], project_hooks)
            .is_empty()
        {
            continue;
        }
        if let Err(why) = outside_line(&hook.command) {
            said.push(starts_inside("hook", id, &why));
        } else if let Some(word) = unfound_program(&hook.command) {
            said.push(format!(
                "isolation.outside: hook:{id} runs with PATH={} (yours, without projects and \
                 temporary folders) and `{word}` is not there. Name it by an absolute path in a \
                 folder your own commands cannot write",
                hae_config::child::outside_path().to_string_lossy()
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
        // T87-004: `env <name>` or `sh -c "<name> …"` starts a program by name.
        let unfound = launched_unfound_in(command, own.map(String::as_str));
        if let Err(mut why) = hae_config::child::outside_server(OsStr::new(program)) {
            if let Some(word) = unfound {
                why += &format!(" (`{word}` is also not on the PATH it would get outside)");
            }
            said.push(starts_inside(kind, name, &why));
        } else if let Some(word) = unfound {
            let path = own.cloned().unwrap_or_else(|| {
                format!(
                    "{} (yours, without projects and temporary folders)",
                    hae_config::child::outside_path().to_string_lossy()
                )
            });
            said.push(format!(
                "isolation.outside: {kind}:{name} runs `{word}` with PATH={path} and it is not \
                 there. Name it by an absolute path in a folder your own commands cannot write"
            ));
        }
    }
    said
}

/// The line a listed hook runs with no policy (T84-003): `command` with its first program, a name
/// or a path, as the absolute path the engine judged. `Err`: why the hook starts inside, as a
/// listed server does; a line whose first word is no plain name or path does too.
///
/// A later program is judged when [`programs`] reads it, but its shell looks it up again itself, on
/// the outside `PATH`: the known limit of `docs/bugs/T84-003.md`.
pub(crate) fn outside_line(command: &str) -> Result<String, String> {
    if on() {
        judged_line(command)
    } else {
        Ok(command.to_owned())
    }
}

fn judged_line(command: &str) -> Result<String, String> {
    use hae_config::child::{on_outside_path, outside_program};
    let (at, word) = first_program(command);
    if !plain(word) && !SHELL.contains(&word) {
        return Err(format!(
            "its line starts with `{}`, which is not the plain name or path of a program",
            command[at..].split_whitespace().next().unwrap_or_default()
        ));
    }
    if sets_path(command) {
        return Err("its line sets PATH, so its programs are looked up elsewhere".into());
    }
    if runs_git(command) {
        return Err(
            "its line names git, which takes programs from config files the agent can write".into(),
        );
    }
    for (later, _) in programs(command) {
        // T91-009: a word where a program goes that this reader cannot judge (`~/x`, `$HOME/x`,
        // a redirection before the name) puts the line inside, as its first word would.
        // The name before a redirection that follows it (`sh<x`) is the program.
        let name = later.split(['<', '>']).next().unwrap_or_default();
        let redirect = name.is_empty() || (name.len() < later.len() && number(name));
        // T118-002: a program that starts another by a name this reader does not follow.
        let base = basename(name);
        let finds = base == "find"
            && (command.split_whitespace())
                .any(|w| matches!(w, "-exec" | "-execdir" | "-ok" | "-okdir"));
        if finds || UNFOLLOWED.contains(&base) {
            return Err(format!(
                "its line runs `{later}`, which starts programs hae does not read"
            ));
        }
        if (redirect || !plain(name)) && !SHELL.contains(&name) && name != "}" {
            return Err(format!(
                "its line runs `{later}`, which is not the plain name or path of a program"
            ));
        }
        // One that is not there is said at start ([`unfound_program`]).
        let there = || on_outside_path(OsStr::new(later)).is_some();
        if (plain(later) && later.contains('/')) || (bare_program(later) && there()) {
            outside_program(OsStr::new(later))?;
        }
    }
    if SHELL.contains(&word) {
        return Ok(command.to_owned());
    }
    let path = outside_program(OsStr::new(word))?;
    let path = path.to_str().ok_or("its path is not UTF-8")?;
    let path = path.replace('\'', r"'\''");
    Ok(format!(
        "{}'{path}'{}",
        &command[..at],
        &command[at + word.len()..]
    ))
}

/// T91-001, T118-001, T118-007: whether a listed hook's line names `git` anywhere (by name or
/// path, quoted, in backticks or `$(…)`). git takes programs from config files a command of the
/// model can write (the repository's, read by its name when git runs, and the person's global
/// one), so no check beforehand holds: such a hook starts inside. A mere mention counts too.
// shortcut: by the line's words; a script or program of the line that runs git itself is not seen.
fn runs_git(command: &str) -> bool {
    let end = |c: char| c.is_whitespace() || ";&|<>()\"'`$={}\\".contains(c);
    command.split(end).any(|word| {
        let name = Path::new(word).file_name().and_then(OsStr::to_str);
        name.is_some_and(|n| n == "git" || n.starts_with("git-"))
    })
}

/// Whether a shell line sets `PATH` itself (`PATH=x y`, `export "PATH=x"`, `PATH+=:x`).
fn sets_path(line: &str) -> bool {
    line.match_indices("PATH").any(|(at, name)| {
        let after = &line[at + name.len()..];
        !line[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && (after.starts_with('=') || after.starts_with("+="))
    })
}

/// The first word of a shell line that is not a plain `NAME=value` before it, and where it starts.
fn first_program(line: &str) -> (usize, &str) {
    let mut at = 0;
    loop {
        at = line.len() - line[at..].trim_start().len();
        let end = |c: char| c.is_whitespace() || ";&|<>()".contains(c);
        let word = line[at..].split(end).next().unwrap_or_default();
        let named = word.split_once('=').is_some_and(|(name, value)| {
            let letters = |c: char| c.is_ascii_alphanumeric() || c == '_';
            name.starts_with(|c: char| letters(c) && !c.is_ascii_digit())
                && name.chars().all(letters)
                && (value.is_empty() || plain(value))
        });
        if !named {
            return (at, word);
        }
        at += word.len();
    }
}

/// Whether the shell reads `word` as it is written: nothing quoted, expanded or matched.
fn plain(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.+/=:@%,".contains(c))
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

/// The first bare program name of a hook's shell line that the outside `PATH` does not have.
fn unfound_program(command: &str) -> Option<&str> {
    unfound_program_in(command, None)
}

/// [`unfound_program`] looked up in the `PATH` its own command sets, else in `own` (T89-007).
fn unfound_program_in<'a>(command: &'a str, own: Option<&'a str>) -> Option<&'a str> {
    programs(command).find_map(|(word, path)| unfound_word(word, path.or(own)))
}

/// The programs a shell line names, each with the `PATH=` before it: the first word of each of its
/// commands (T87-004: after `&&`, `||`, `;`, `|`, a newline or a parenthesis), past `VAR=value`
/// words and `then`, `exec` and the like, and what a [`STARTERS`] there starts (T89-007).
// shortcut: words, not a shell parse: a program in quotes, behind `$(…)`, or that a starter not in
// [`STARTERS`] starts is read wrongly or not at all (T84-003's known limit); a parse when that
// must close.
fn programs(command: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    (command.split(['&', '|', ';', '\n', '(', ')'])).flat_map(|part| {
        let (mut named, mut path, mut led, mut value) = (Vec::new(), None, false, false);
        for word in part.split_whitespace() {
            path = word.strip_prefix("PATH=").or(path);
            // T90-010: the value of an option that takes one (`exec -a <label>`, `xargs -I {}`).
            if std::mem::take(&mut value) {
                continue;
            }
            value = led && VALUED.contains(&word);
            // An option of the word before, or its number or duration (`nice -n 10`,
            // `timeout 30s`).
            let option = led && (word.starts_with('-') || number(word) || duration(word));
            if word.contains('=') || option {
                continue;
            }
            led = true;
            if !LEADS.contains(&word) {
                named.push((word, path));
                if !STARTERS.contains(&basename(word)) {
                    break;
                }
            }
        }
        named
    })
}

/// `word`, when it is a bare program name the outside `PATH` (or `path`, the one the item sets
/// itself) does not have.
fn unfound_word<'a>(word: &'a str, path: Option<&str>) -> Option<&'a str> {
    let there = || match path {
        Some(path) => path.split(':').any(|d| Path::new(d).join(word).is_file()),
        None => hae_config::child::on_outside_path(OsStr::new(word)).is_some(),
    };
    (bare_program(word) && !there()).then_some(word)
}

/// Words every `sh` acts on itself, never looked up on `PATH`.
const SHELL: &[&str] = &[
    "!", ".", ":", "[", "alias", "bg", "break", "case", "cd", "command", "continue", "do", "done",
    "echo", "elif", "else", "esac", "eval", "exec", "exit", "export", "false", "fg", "fi", "for",
    "getopts", "hash", "if", "jobs", "kill", "local", "printf", "pwd", "read", "readonly",
    "return", "set", "shift", "test", "then", "times", "trap", "true", "type", "ulimit", "umask",
    "unalias", "unset", "until", "wait", "while", "{",
];

/// Words of the shell that a program's name follows.
const LEADS: &[&str] = &[
    "!", "command", "do", "elif", "else", "exec", "if", "then", "time", "until", "while", "{",
];

/// Programs that start the one named after them (T90-010: `timeout`, `caffeinate`, `xargs` too).
const STARTERS: &[&str] = &[
    "env",
    "nice",
    "nohup",
    "timeout",
    "caffeinate",
    "xargs",
    "arch",
    "eval",
    "builtin",
];

/// Programs that start another in ways [`programs`] does not read: the hook starts inside.
const UNFOLLOWED: &[&str] = &[
    "chrt",
    "doas",
    "flock",
    "ionice",
    "lockf",
    "open",
    "parallel",
    "sandbox-exec",
    "script",
    "setsid",
    "stdbuf",
    "su",
    "sudo",
    "taskset",
    "time",
    "trap",
    "watch",
    "xcrun",
];

/// The file name of a program word (`/usr/bin/nice` is `nice`).
fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Options of a [`LEADS`] or [`STARTERS`] word that take the next word as their value.
const VALUED: &[&str] = &["-a", "-I", "-J", "-s", "-d", "-E", "-k", "-u", "-C"];

/// Whether `word` is a duration (`30s`, `1.5m`): digits, a dot, then one unit.
fn duration(word: &str) -> bool {
    let digits = word.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(word);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Words of bash, macOS's `sh`, that Linux's dash looks up as programs.
const BASH: &[&str] = &[
    "builtin", "fc", "function", "select", "source", "time", "typeset",
];

/// Whether `word` is digits only.
fn number(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_digit())
}

/// Whether `word` names a program with no path, and is no word of the shell's own, nor the end of
/// `2>&1`.
fn bare_program(word: &str) -> bool {
    plain(word)
        && !word.contains(['/', '=', ':', '@', '%', ','])
        && !number(word)
        && !SHELL.contains(&word)
        && !BASH.contains(&word)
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

/// T104: what is known without starting a child; the probe finds the rest.
#[cfg(target_os = "linux")]
fn system() -> Mode {
    if !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        return Mode::Off(Reason::NotBuilt);
    }
    // Root's programs may become another user, whose files the supervisor would open as root.
    if nix::unistd::geteuid().is_root() {
        return Mode::Off(Reason::Root);
    }
    let read = |name| std::fs::read_to_string(format!("/proc/sys/kernel/{name}"));
    let release = read("osrelease").unwrap_or_default();
    let scope = read("yama/ptrace_scope").unwrap_or_default();
    linux_lacks(release.trim(), scope.trim()).map_or(Mode::Full, Mode::Off)
}

/// What a kernel of this `release` with this `ptrace_scope` (empty: no Yama) cannot do.
#[cfg(any(target_os = "linux", test))]
fn linux_lacks(release: &str, ptrace_scope: &str) -> Option<Reason> {
    let mut numbers = release
        .split(|c: char| !c.is_ascii_digit())
        .map(|n| n.parse::<u32>().unwrap_or(0));
    let version = (numbers.next()?, numbers.next().unwrap_or(0));
    // 0: a release that cannot be read is left to the probe.
    if version.0 != 0 && version < (5, 14) {
        return Some(Reason::OldKernel(release.to_owned()));
    }
    matches!(ptrace_scope, "2" | "3").then_some(Reason::NoPtrace)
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
            match probe(&model, &config) {
                Ok(()) => (on, (model, engine_git)),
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
/// `<kind>:<path>`. `r` a place no child may see (under Seatbelt even `stat` is refused, so
/// `[ -e ]` is false for a place that exists), `c` a missing place no child may make, `n` every
/// `<under>/*/<name>`, `e` a `.env` file no child may open but every child may see (T95-001; on
/// Linux every place no child may read is one of these), `m` an `n` of that kind, `w` a place no child may write (nor make), `ok` a place it must see, `a` a
/// folder with something in it that no child may remove (`rmdir` says "Operation not permitted"
/// under the anchor, "Directory not empty" without it, and removes nothing either way; T95-017: of
/// a mount point the kernel says "Resource busy" first, to a removal and a rename by anyone). It
/// prints the first place that does not hold and leaves nothing behind (`set -C`: an existing
/// file is never truncated; what it made by mistake is removed).
const PROBE: &str = r#"set -C
fail() { echo "$1"; exit 1; }
for a; do
  p=${a#*:}
  case $a in
  r:*) [ -e "$p" ] && fail "readable: $p" ;;
  d:*) /bin/ls "$p" >/dev/null 2>&1 && fail "listable: $p" ;;
  c:*) if (: > "$p") 2>/dev/null; then rm -f "$p"; fail "creatable: $p"; fi ;;
  n:*) for k in "${p%/*}"/*/"${p##*/}"; do
         [ -e "$k" ] && fail "readable: $k"
       done ;;
  m:*) for k in "${p%/*}"/*/"${p##*/}"; do
         if (: < "$k") 2>/dev/null; then fail "readable: $k"; fi
       done ;;
  w:*) if [ -d "$p" ]; then
         if (: > "$p/.hae-probe-$$") 2>/dev/null; then rm -f "$p/.hae-probe-$$"; fail "writable: $p"; fi
       elif [ -e "$p" ]; then
         (: >> "$p") 2>/dev/null && fail "writable: $p"
       elif (: > "$p") 2>/dev/null; then rm -f "$p"; fail "creatable: $p"; fi ;;
  ok:*) [ -e "$p" ] || fail "unreadable: $p" ;;
  e:*) [ -e "$p" ] || fail "unreadable: $p"
       if (: < "$p") 2>/dev/null; then fail "readable: $p"; fi ;;
  a:*) m=$(/bin/rmdir "$p" 2>&1); case $m in *"not permitted"*|*"Resource busy"*) ;; *) fail "removable: $p" ;; esac ;;
  esac
done
exit 0
"#;

/// Debug builds only: a test makes the probe see a hole (every `no_read` row left out of the
/// policy it runs under), to prove a probe that does not see the policy hold turns it off.
#[cfg(debug_assertions)]
pub const PROBE_HOLE_ENV: &str = "HAE_TEST_PROBE_HOLE";

/// `[SA6]` One child started exactly as a `Model` child is (this process's launcher, `policy` as
/// its `--iso=`), running [`PROBE`] over every `no_read` and `no_write` row and `config`.
fn probe(policy: &Policy, config: &Path) -> Result<(), Reason> {
    let failed = |why: &str| Err(Reason::ProbeFailed(why.to_owned()));
    let Some(launcher) = hae_config::child::launcher() else {
        return failed("no launcher");
    };
    // The engine knows what exists; a child under the policy must not see it, nor make what
    // does not.
    // T104: on Linux the name and size of what is closed can be seen, its content cannot.
    let (closed, named) = if cfg!(target_os = "linux") {
        ("e", "m")
    } else {
        ("r", "n")
    };
    let seen = |path: &Path| {
        let kind = if path.exists() { closed } else { "c" };
        format!("{kind}:{}", path.display())
    };
    let mut rows: Vec<String> = Vec::new();
    for place in &policy.no_read {
        rows.push(match place {
            Place::Folder(path) | Place::File(path) => seen(path),
            Place::Named { under, name } => format!("{named}:{}", under.join(name).display()),
        });
    }
    // T146-004: a closed folder's names are not listed (its own name and size may be seen, as an
    // open folder below it needs).
    for dir in policy.closed.iter().filter(|dir| dir.is_dir()) {
        rows.push(format!("d:{}", dir.display()));
    }
    rows.extend(policy.no_write.iter().map(|w| format!("w:{}", w.display())));
    // T104: the engine's environment is another process's, closed through `/proc` too.
    if cfg!(target_os = "linux") {
        rows.push(format!("e:/proc/{}/environ", std::process::id()));
    }
    // T60-001, T60-004: the anchors a spawn will really get: a missing one cannot be made, a
    // folder that a command could remove cannot be (a link's own entry cannot be tried safely).
    for anchor in &policy.anchors {
        match std::fs::symlink_metadata(anchor) {
            Err(_) => rows.push(format!("c:{}", anchor.display())),
            Ok(m)
                if m.is_dir()
                    && std::fs::read_dir(anchor).is_ok_and(|mut d| d.next().is_some())
                    && anchor.parent().is_some_and(|p| {
                        nix::unistd::access(p, nix::unistd::AccessFlags::W_OK).is_ok()
                    }) =>
            {
                rows.push(format!("a:{}", anchor.display()));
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
    // T95-001: the `.env` rules, on a file of the engine's own that lives for this check. A
    // temporary folder that cannot be written leaves the row out, not the isolation.
    let own = std::env::temp_dir().join(format!("hae-probe-{}", std::process::id()));
    let file = own.join(".env");
    if std::fs::create_dir(&own).is_ok() && std::fs::write(&file, "probe").is_ok() {
        rows.push(format!("e:{}", file.display()));
    }
    #[cfg(debug_assertions)]
    if std::env::var_os(PROBE_HOLE_ENV).is_some() {
        run.no_read.clear();
        run.closed.clear();
        run.env.clear();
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
    let _ = std::fs::remove_dir_all(&own);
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
    if stderr.contains("sandbox_apply") || stderr.contains(hae_config::child::WATCHED) {
        return Err(Reason::AlreadySandboxed);
    }
    if stderr.contains("hae: isolation: seccomp user notification") {
        return Err(Reason::NoSeccomp);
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

    /// T95-017: a mount point cannot be removed, by the policy or without it: `/dev` stands for a
    /// home folder on a volume of its own. An ordinary folder still counts as a hole.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_probe_takes_a_mount_point_for_what_it_is() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x"), "").unwrap();
        for (folder, said) in [
            ("/dev".to_owned(), String::new()),
            (
                dir.path().display().to_string(),
                format!("removable: {}\n", dir.path().display()),
            ),
        ] {
            let out = std::process::Command::new("/bin/sh")
                .args(["-c", PROBE, "sh", &format!("a:{folder}")])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), said);
        }
    }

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

    /// T84-003: a listed hook's line starts its first program by the path the engine judged; one
    /// whose first program cannot be read, or that names one a command could replace, starts inside.
    /// The first executable `program` on this process's `PATH`, as a shell finds it, spelled as the
    /// entry is (not canonical, as [`judged_line`] names it). Where it is depends on the machine:
    /// `/bin/ls` on macOS, `/usr/bin/ls` on Ubuntu, where `/bin` is a link to `/usr/bin`.
    #[cfg(unix)]
    fn on_path(program: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(program))
            .find(|p| {
                std::fs::metadata(p)
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
            .unwrap_or_else(|| panic!("{program} is on no folder of PATH"))
            .display()
            .to_string()
    }

    #[cfg(unix)]
    #[test]
    fn a_listed_hooks_programs_are_judged_or_the_hook_starts_inside() {
        let (ls, nice) = (on_path("ls"), on_path("nice"));
        for (line, runs) in [
            ("/usr/bin/true --a b", "'/usr/bin/true' --a b".to_owned()),
            (" A=1 B= sh x.sh; y", " A=1 B= '/bin/sh' x.sh; y".to_owned()),
            ("sh<x", "'/bin/sh'<x".to_owned()),
            ("ls 2>&1 | /bin/cat", format!("'{ls}' 2>&1 | /bin/cat")),
            (
                "MY_PATH=/x nice -n 10 ls",
                format!("MY_PATH=/x '{nice}' -n 10 ls"),
            ),
        ] {
            assert_eq!(judged_line(line).as_deref(), Ok(runs.as_str()), "{line}");
        }
        for own in [
            "cd web && y",
            "[ -f x ] && y",
            "{ y; }",
            "true; y",
            ". ./x",
            "true; cat .gitignore",
            "true; find . -name x",
            "eval true",
        ] {
            assert_eq!(judged_line(own).as_deref(), Ok(own));
        }
        for inside in [
            "",
            "./y",
            "bin/y",
            "t84n-no-such-program",
            "'/usr/bin/true'",
            "\\sh",
            "s''h",
            "~/bin/y",
            "$HOME/bin/y",
            "$(y)",
            "`y`",
            "(cd x; y)",
            "A=\"b c\" sh",
            "A=$(y) sh",
            ">x sh",
            "env sh",
            "cd x && ./y",
            "ls | bin/y",
            "if true; then exec A=1 ./y; fi",
            // What `nohup` and `nice` start, and names looked up on another `PATH`.
            "nohup ./y",
            "cd x && nice -n 10 bin/y",
            "nice env ls",
            "PATH=/usr/bin ls",
            "export \"PATH=$HOME/bin:$PATH\"; ls",
            "PATH+=:bin; ls",
            // T118-001, T118-007: a line that names git.
            "git status",
            "true && /usr/bin/git log",
            "sh -c 'git status'",
            "echo `git rev-parse HEAD`",
            "ls | xargs git-lfs",
            // T118-002: other starters.
            "cd . && /usr/bin/nice ./y",
            "eval ./y",
            "find . -exec true {} \\;",
            "/usr/bin/time true",
            "lockf -k l true",
        ] {
            assert!(judged_line(inside).is_err(), "{inside}");
        }
        assert_eq!(unfound_program("ls 2>&1"), None);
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
        // T90-010: what other launchers start, past their options' values and durations.
        for line in [
            "timeout 30s t90-fmt",
            "caffeinate -i t90-fmt",
            "xargs -I {} t90-fmt {}",
            "exec -a fmt t90-fmt",
            "nice -n 10 t90-fmt",
        ] {
            let named: Vec<&str> = programs(line).map(|(w, _)| w).collect();
            assert_eq!(named.last(), Some(&"t90-fmt"), "{line}: {named:?}");
            assert!(!named.contains(&"fmt") && !named.contains(&"{}") && !named.contains(&"30s"));
        }
        // T91-009: BSD `xargs -J` and macOS `arch` start the next word; a later word this reader
        // cannot judge puts the line inside.
        for line in ["echo . | xargs -J % t91-x %", "arch -arm64 t91-x --check"] {
            let named: Vec<&str> = programs(line).map(|(w, _)| w).collect();
            assert_eq!(named.last(), Some(&"t91-x"), "{line}: {named:?}");
        }
        for line in [
            "cd . && ~/bin2/t91-x --check",
            "cd . && $HOME/bin2/t91-x",
            "cd . && 2>/dev/null t91-x",
        ] {
            assert!(judged_line(line).is_err(), "{line}");
        }
        for line in ["cd . && true", "{ true; } && echo ok", "true 2>&1 | true"] {
            assert!(judged_line(line).is_ok(), "{line}");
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

    /// S10 and question 5 (DESKTOP-APP.md): the app's rows and the browsers' are in both policies; an
    /// app started from its icon has its file and socket in `~/.local/state`.
    #[cfg(unix)]
    #[test]
    fn the_app_and_the_browsers_are_rows_of_both_policies() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let (data, state) = (home.join("data/hae"), home.join("state/hae"));
        let (support, first) = match cfg!(target_os = "macos") {
            true => ("Library/Application Support", "Google/Chrome"),
            false => (".config", "google-chrome"),
        };
        let browser = home.join(support).join(first);
        std::fs::create_dir_all(&browser).unwrap();
        let exe = resolve(&std::env::current_exe().unwrap());
        let mut app = vec![
            exe.with_file_name(format!("hae-app{}", std::env::consts::EXE_SUFFIX)),
            home.join(".local/state/hae/app.json"),
        ];
        if cfg!(target_os = "macos") {
            app.push(home.join("Applications/Haecceity.app"));
        } else if cfg!(target_os = "linux") {
            app.push(home.join("data/applications/haecceity.desktop"));
            app.push(home.join("data/icons/hicolor/512x512/apps/haecceity.png"));
        }
        let (model, git) = policies(&data, &state, &home.join(".config/hae"), Some(&home));
        for policy in [model, git] {
            for row in &app {
                assert!(policy.no_write.contains(row), "{row:?}");
            }
            for row in ["state/hae/app", ".local/state/hae/app"] {
                assert!(policy.brokers.contains(&home.join(row)), "{row}");
            }
            assert!(policy.no_read.contains(&Place::Folder(browser.clone())));
        }
    }

    /// T134-005: the person's global git config, what it includes whatever the condition, and the
    /// files it names; not `/dev/null`, nor a folder the home is in. T134-006: the installed
    /// programs. Rows of both policies.
    #[cfg(unix)]
    #[test]
    fn the_global_git_config_and_the_installed_programs_are_rows_of_both_policies() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap().join("home");
        let dotfiles = home.join("dotfiles");
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::write(
            dotfiles.join("gitconfig"),
            "[include] path = one.inc ; beside this file\n[INCLUDE]\n\tPath = \"~/two \\\"q\\\".inc\" # x\n\
             [includeIf \"gitdir:~/a]b/\"]\n\tpath = ~/with \\\nspace.inc\n\
             [core]\n\thooksPath = /dev/null\n\texcludesFile = ~/\n\tattributesFile = ~/attrs\n",
        )
        .unwrap();
        std::fs::write(
            dotfiles.join("one.inc"),
            "[include]\npath = gitconfig\n[http \"https://x/\"]\nsslCAInfo = /ca.pem\n[core]\nhooksPath = .githooks",
        )
        .unwrap();
        std::os::unix::fs::symlink("dotfiles/gitconfig", home.join(".gitconfig")).unwrap();
        let at = |name: &str| home.join(name);
        let (model, git) = policies(
            &at(".local/share/hae"),
            &at(".local/state/hae"),
            &at("xdg/hae"),
            Some(&home),
        );
        for policy in [model, git] {
            for row in [
                at("dotfiles/gitconfig"),
                at("dotfiles/one.inc"),
                at("one.inc"),
                at("two \"q\".inc"),
                at("with space.inc"),
                at("attrs"),
                at("xdg/git"),
                at(".config/git"),
                "/ca.pem".into(),
                at(".local/bin/hae"),
                at(".local/bin/hae-app"),
                at(".local/bin/.hae-install"),
            ] {
                assert!(
                    policy.no_write.contains(&row),
                    "{row:?}: {:?}",
                    policy.no_write
                );
            }
            assert!(
                policy.anchors.contains(&at(".gitconfig")),
                "the link itself"
            );
            for open in ["/dev/null".into(), home.clone(), at("dotfiles/.githooks")] {
                assert!(!policy.no_write.contains(&open), "{open:?}");
            }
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
        // SB1, T104: macOS and Linux offer the mechanism (the probe then confirms it).
        let system = if cfg!(any(target_os = "macos", target_os = "linux")) {
            Mode::Full
        } else {
            Mode::Off(Reason::NotBuilt)
        };
        assert_eq!(decide(&on, Some(OsStr::new("on"))), system);
        assert_eq!(decide(&on, None), system);
    }

    #[test]
    fn a_linux_that_cannot_hold_it_is_named() {
        for release in ["5.14.0-503.el9.x86_64", "6.8.0-1021-azure", "6.18", "7.0.1"] {
            for scope in ["", "0", "1"] {
                assert_eq!(linux_lacks(release, scope), None, "{release} {scope}");
            }
            assert_eq!(linux_lacks(release, "2"), Some(Reason::NoPtrace));
        }
        for old in ["5.10.0-32-amd64", "4.18.0-553.el8", "5.4.0", "3.10"] {
            let why = linux_lacks(old, "1");
            assert_eq!(why, Some(Reason::OldKernel(old.into())));
            assert!(why.unwrap().sentence().contains(old));
        }
        assert_eq!(linux_lacks("", ""), None);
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
