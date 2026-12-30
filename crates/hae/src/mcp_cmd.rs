//! `hae mcp add|list|get|test|remove|enable|disable` (MC4). A CLI subcommand only: the
//! model cannot reach it (no slash command, no tool), because a server added here is the user's
//! own and starts without an approval.
//!
//! - `add` writes only the tool-owned `<config_dir>/mcp.json` (`{"mcp": {…}}`, mode 0600), or with
//!   `--scope project` the project's plain `hae.json`, whose servers a session asks about
//!   before starting them. Your `hae.jsonc` is never rewritten.
//! - A value that looks like a secret (every header value, an env value or command flag whose
//!   name says key, token, secret, password, auth…, URL credentials or such a query parameter)
//!   must be an `{env:NAME}` reference; `--literal` stores it in clear (user scope only).
//! - `get --probe` and `test` start the one server named, never a project-defined one (that
//!   would run project code without its approval), and print its escaped output with every
//!   known secret replaced by `***`.
//! - `enable`/`disable` write the per-project state file `/mcp` uses; no verb approves anything.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Subcommand, ValueEnum};
use hae_config::mcp_write::{self, literal_secrets};
use hae_config::{LoadedConfig, McpServerConfig};
use hae_core::commands::{mcp as state, mcp_line, safe_url, scrub, secrets_of};
use hae_protocol::text::{hide_args, hide_env, hide_server_url};
use hae_protocol::{McpStatus, visible};

#[derive(Subcommand)]
pub enum McpCommand {
    /// Add a server: `add <name> <url>` (remote, streamable HTTP) or `add <name> -- <command>
    /// [args…]` (local, stdio). Writes `<config_dir>/mcp.json`; your `hae.jsonc` is never
    /// rewritten. A secret must be given as `{env:NAME}`.
    Add {
        name: String,
        /// `user` (yours, `<config_dir>/mcp.json`) or `project` (the project's `hae.json`,
        /// asked before it starts).
        #[arg(long, value_enum, default_value_t = Scope::User)]
        scope: Scope,
        /// Environment of a local server, `NAME=VALUE`; a secret as `NAME={env:VAR}`.
        #[arg(long = "env", value_name = "NAME=VALUE")]
        env: Vec<String>,
        /// Header of a remote server, `NAME=VALUE`, always as a reference:
        /// `Authorization=Bearer {env:VAR}`.
        #[arg(long = "header", value_name = "NAME=VALUE")]
        header: Vec<String>,
        /// Store a value that looks like a secret in clear (user scope only; the file is 0600).
        #[arg(long)]
        literal: bool,
        /// The URL of a remote server.
        url: Option<String>,
        /// After `--`: the command of a local server and its arguments.
        #[arg(last = true)]
        command: Vec<String>,
    },
    /// List the configured servers: kind, program or host, env and header names, origin,
    /// on/off. Never a value.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Show one server (secrets redacted); `--probe` starts it, lists its tools and prints the
    /// classified error with its stderr, then stops it.
    Get {
        name: String,
        #[arg(long)]
        probe: bool,
        #[arg(long)]
        json: bool,
    },
    /// Start the server, report whether it connects (exit 0) or why not (exit 1), stop it.
    Test { name: String },
    /// Remove a server `hae mcp add` added (from `<config_dir>/mcp.json`).
    Remove { name: String },
    /// Turn a server on for this project (the state file `/mcp enable` writes). A project server
    /// is still asked about before it starts.
    Enable { name: String },
    /// Turn a server off for this project (the state file `/mcp disable` writes).
    Disable { name: String },
    /// Sign in to a remote server with OAuth: opens your browser and waits for it (the address
    /// is printed too; with a browser on another machine, paste the address it ends on). The
    /// token is kept in `<data_dir>/mcp-auth/`, readable by you only.
    Login {
        name: String,
        /// Do not open a browser; only print the address.
        #[arg(long)]
        no_browser: bool,
        /// Listen for the browser on this port of 127.0.0.1 (a client registered with
        /// `http://127.0.0.1:<port>/callback`); default: the config's, else a free one.
        #[arg(long)]
        callback_port: Option<u16>,
    },
    /// Delete your sign-in to a server (its token files).
    Logout { name: String },
    /// Copy the servers of another tool into `<config_dir>/mcp.json`: shows what it found and
    /// asks before writing; starts nothing. A project's `.mcp.json`, `.cursor/mcp.json` and
    /// `.vscode/mcp.json` are not imported: a session reads them as servers to approve on /trust.
    Import {
        /// claude-code, claude-desktop, cursor, vscode, opencode, codex, or the path of a file
        /// (Hermes: the path of its config.yaml). Every tool when left out.
        #[arg(long, value_name = "TOOL|PATH")]
        from: Option<String>,
        /// Show what would be added; write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Write without asking.
        #[arg(long, short = 'y')]
        yes: bool,
        /// Copy a value that looks like a secret in clear (the file is 0600), as `add --literal`.
        #[arg(long)]
        literal: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Scope {
    User,
    Project,
}

/// Run `command` against the loaded config. `config_dir` holds `mcp.json`, `data_dir` the
/// per-project on/off state.
pub async fn run(
    command: McpCommand,
    loaded: &LoadedConfig,
    config_dir: Option<PathBuf>,
    data_dir: Option<PathBuf>,
) -> Result<ExitCode> {
    match command {
        McpCommand::Add {
            name,
            scope,
            env,
            header,
            literal,
            url,
            command,
        } => {
            let target = match (url, command.is_empty()) {
                (Some(url), true) => vec![url],
                (None, false) => command,
                _ => bail!("give either a URL or `-- <command> [args…]`"),
            };
            add(
                loaded, config_dir, &name, scope, &env, &header, literal, &target,
            )
        }
        McpCommand::List { json } => list(loaded, config_dir.as_deref(), data_dir, json),
        McpCommand::Get { name, probe, json } => {
            get(loaded, config_dir.as_deref(), &name, probe, json).await
        }
        McpCommand::Test { name } => test(loaded, &name).await,
        McpCommand::Remove { name } => remove(loaded, config_dir, &name),
        McpCommand::Enable { name } => set(loaded, data_dir, &name, true),
        McpCommand::Disable { name } => set(loaded, data_dir, &name, false),
        McpCommand::Login {
            name,
            no_browser,
            callback_port,
        } => login(loaded, data_dir, &name, no_browser, callback_port).await,
        McpCommand::Logout { name } => logout(loaded, data_dir, &name),
        McpCommand::Import {
            from,
            dry_run,
            yes,
            literal,
        } => import(loaded, config_dir, from.as_deref(), dry_run, yes, literal),
    }
}

/// The URL and OAuth settings of remote server `name`, for `login`/`logout` (MC6). A project
/// server is refused: its sign-in starts from `/mcp` in a session that approved it.
fn oauth_server<'a>(
    loaded: &'a LoadedConfig,
    name: &str,
) -> Result<(&'a str, &'a hae_config::McpOAuthConfig)> {
    let server = server(loaded, name)?;
    if loaded.project_mcp_servers.contains(name) {
        bail!(
            "{}: defined by a project config; approve it with /trust in a session and sign in \
             there with /mcp login {}",
            visible(name),
            visible(name)
        );
    }
    let McpServerConfig::Remote { url, headers, .. } = server else {
        bail!("{}: a local server has no sign-in", visible(name));
    };
    if headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("authorization"))
    {
        bail!(
            "{}: it has an Authorization header in its config; sign-in is not used for it",
            visible(name)
        );
    }
    Ok((url, &server.options().oauth))
}

async fn login(
    loaded: &LoadedConfig,
    data_dir: Option<PathBuf>,
    name: &str,
    no_browser: bool,
    callback_port: Option<u16>,
) -> Result<ExitCode> {
    use hae_core::mcp_auth;
    let (url, oauth) = oauth_server(loaded, name)?;
    let data_dir =
        data_dir.context("cannot determine the data directory (set XDG_DATA_HOME or HOME)")?;
    let mut oauth = oauth.clone();
    oauth.callback_port = callback_port.or(oauth.callback_port);
    let shown = visible(name);
    // A line typed on stdin: the address a browser on another machine ended on.
    // A plain thread, not `spawn_blocking`: a read still waiting when the browser finished must
    // not hold the process open at exit.
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = std::io::stdin()
            .read_line(&mut line)
            .ok()
            .filter(|n| *n > 0);
        let _ = tx.send(read.map(|_| line));
    });
    let paste: std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send>> =
        Box::pin(async move { rx.await.ok().flatten() });
    let open_name = shown.clone();
    let server = url.to_owned();
    let signed = mcp_auth::login(mcp_auth::Login {
        server: name.to_owned(),
        url: url.to_owned(),
        oauth,
        auth: mcp_auth::Auth::user(Some(&data_dir)),
        may_keep: Box::new(|| true),
        open: Box::new(move |opening: &mcp_auth::Opening<'_>| {
            let address = opening.url;
            let opened = !no_browser && mcp_auth::open_browser(address);
            let how = if opened {
                "Your browser opens"
            } else {
                "Open this address in a browser"
            };
            eprintln!(
                "hae mcp: signing in to {open_name}. {how}:\n\n  {}\n",
                visible(address)
            );
            if let Some(host) = mcp_auth::receiver(opening, &server) {
                eprintln!(
                    "After you sign in there, the proof that it was you is sent to {}. Go on only \
                     if you expect that.\n",
                    visible(&host)
                );
            }
            eprintln!(
                "When the browser cannot reach this machine, paste the address it ends on here and \
                 press Enter."
            );
        }),
        paste: Some(paste),
        timeout: mcp_auth::LOGIN_TIMEOUT,
    })
    .await
    .map_err(|e| anyhow::anyhow!("{shown}: sign-in failed: {e}"))?;
    println!(
        "signed in to {shown} (issuer {}, client {}); token stored in {} (readable by you only)",
        mcp_auth::untrusted(&signed.issuer),
        signed.registration,
        signed.path.display()
    );
    Ok(ExitCode::SUCCESS)
}

fn logout(loaded: &LoadedConfig, data_dir: Option<PathBuf>, name: &str) -> Result<ExitCode> {
    use hae_core::mcp_auth;
    let (url, _) = oauth_server(loaded, name)?;
    let data_dir =
        data_dir.context("cannot determine the data directory (set XDG_DATA_HOME or HOME)")?;
    let removed = mcp_auth::logout(
        &mcp_auth::Auth::user(Some(&data_dir)),
        &mcp_auth::resource_of(url),
    )?;
    if removed == 0 {
        println!("{}: not signed in", visible(name));
    } else {
        println!("{}: signed out (token deleted)", visible(name));
    }
    Ok(ExitCode::SUCCESS)
}

fn pair(text: &str, what: &str) -> Result<(String, String)> {
    match text.split_once('=') {
        Some((k, v)) if !k.trim().is_empty() => Ok((k.trim().to_owned(), v.to_owned())),
        // `--header 'Authorization: Bearer …'` holds one (T109-001).
        _ => bail!(
            "--{what} {}: expected NAME=VALUE",
            visible(&hide_args(&[text.to_owned()]).concat())
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn add(
    loaded: &LoadedConfig,
    config_dir: Option<PathBuf>,
    name: &str,
    scope: Scope,
    env: &[String],
    header: &[String],
    literal: bool,
    target: &[String],
) -> Result<ExitCode> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
    {
        bail!(
            "server name {}: use letters, digits, `_` and `-`",
            visible(name)
        );
    }
    if loaded.config.mcp.contains_key(name) {
        bail!("{name} is already defined (`hae mcp get {name}` shows where); remove it first");
    }
    let env: Vec<_> = env.iter().map(|e| pair(e, "env")).collect::<Result<_>>()?;
    let headers: Vec<_> = header
        .iter()
        .map(|h| pair(h, "header"))
        .collect::<Result<_>>()?;
    let remote = matches!(target, [url] if url.contains("://"));
    if remote && !target[0].starts_with("http://") && !target[0].starts_with("https://") {
        bail!(
            "{}: only http(s) URLs (streamable HTTP)",
            visible(&hide_server_url(&safe_url(&target[0])))
        );
    }
    let entry = if remote {
        if !env.is_empty() {
            bail!("--env is for a local server; a remote one takes --header");
        }
        serde_json::json!({"type": "remote", "url": target[0],
            "headers": headers.iter().cloned().collect::<std::collections::BTreeMap<_, _>>()})
    } else {
        if !headers.is_empty() {
            bail!("--header is for a remote server (add <name> <https://…>)");
        }
        serde_json::json!({"type": "local", "command": target,
            "environment": env.iter().cloned().collect::<std::collections::BTreeMap<_, _>>()})
    };
    let mut entry = entry;
    if let Some(map) = entry.as_object_mut() {
        map.retain(|_, v| !v.as_object().is_some_and(|o| o.is_empty()));
    }
    // The entry must be one the loader accepts.
    serde_json::from_value::<McpServerConfig>(entry.clone()).context("invalid server")?;
    let secrets = literal_secrets(&entry);
    let file = match scope {
        Scope::User => {
            let dir = config_dir.context("cannot determine the config directory")?;
            hae_config::mcp_file(&dir)
        }
        Scope::Project => loaded.project_root.join("hae.json"),
    };
    if !secrets.is_empty() && (!literal || scope == Scope::Project) {
        let what = secrets.join(", ");
        let how = if scope == Scope::Project {
            "a project file is shared with the repository: never store a secret in it".to_owned()
        } else {
            format!(
                "or pass --literal to store it in clear in {} (mode 0600)",
                file.display()
            )
        };
        bail!(
            "{what}: looks like a secret. Write it as a reference, e.g. --header \
             'Authorization=Bearer {{env:{var}}}' or --env 'API_KEY={{env:{var}}}', and set {var} in \
             your environment; {how}",
            var = format!("{}_TOKEN", name.to_ascii_uppercase().replace('-', "_")),
        );
    }
    let file = match scope {
        Scope::User => {
            let dir = file.parent().unwrap_or(Path::new("."));
            mcp_write::add_user_servers(dir, &[(name.to_owned(), entry.clone())], literal)?
        }
        Scope::Project => mcp_write::add_project_server(&loaded.project_root, name, &entry)?,
    };
    let shown = shown_entry(&entry).to_string();
    let shown = if secrets.is_empty() {
        shown
    } else {
        scrub(&shown, &literal_values(&env, &headers))
    };
    println!("{}: \"{name}\": {shown}", file.display());
    if scope == Scope::Project {
        println!("a project server: it stays pending until you approve it on /trust");
    } else {
        // T54B: anything can write `mcp.json`, so only your approval starts what it holds.
        println!("it starts once you approve it: the trust screen asks at the next start");
    }
    if scope != Scope::Project && !secrets.is_empty() {
        eprintln!(
            "warning: {} stored in clear in {} (mode 0600)",
            secrets.join(", "),
            file.display()
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// `hae mcp import` (MC5): read other tools' files, list what would be added (escaped),
/// ask, then add to `<config_dir>/mcp.json`. The same secret rule as `add`; the model
/// providers' API-key variables are removed; a name already defined is skipped.
fn import(
    loaded: &LoadedConfig,
    config_dir: Option<PathBuf>,
    from: Option<&str>,
    dry_run: bool,
    yes: bool,
    literal: bool,
) -> Result<ExitCode> {
    use hae_config::import::{self, PROJECT_FILES, Tool};
    let home = std::env::home_dir().context("cannot determine the home directory")?;
    let cwd = std::env::current_dir()?;
    let user_files = |tool: Tool| {
        tool.user_files(&home)
            .into_iter()
            .filter(|p| p.is_file())
            .map(move |p| (tool.name(), p))
    };
    let files: Vec<(&str, PathBuf)> = match from.map(|f| (f, Tool::from_name(f))) {
        None => Tool::ALL.into_iter().flat_map(user_files).collect(),
        Some((_, Some(Tool::Hermes))) => bail!(
            "give the path of Hermes' config.yaml: hae mcp import --from ~/.hermes/config.yaml \
             (hae never reads ~/.hermes by itself)"
        ),
        Some((name, Some(tool))) => {
            let found: Vec<_> = user_files(tool).collect();
            if found.is_empty() {
                let looked: Vec<String> = tool
                    .user_files(&home)
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect();
                bail!("{name}: no config found (looked for {})", looked.join(", "));
            }
            found
        }
        Some((path, None)) => {
            let path = cwd.join(path);
            if !path.is_file() {
                bail!("{}: not a file", visible(&path.display().to_string()));
            }
            let real = path.canonicalize()?;
            let known = Tool::ALL
                .iter()
                .flat_map(|t| t.user_files(&home))
                .any(|p| p.canonicalize().is_ok_and(|p| p == real));
            let repository = real.ancestors().skip(1).any(|d| d.join(".git").exists());
            let project_file = PROJECT_FILES.iter().any(|f| real.ends_with(f));
            if !known && (repository || project_file) {
                bail!(
                    "{}: a project's file is not imported as yours; a session reads a project's \
                     .mcp.json, .cursor/mcp.json and .vscode/mcp.json as servers you approve on /trust",
                    visible(&path.display().to_string())
                );
            }
            vec![("file", path)]
        }
    };
    if files.is_empty() {
        println!("no MCP config of another tool found (try --from <path>)");
        return Ok(ExitCode::SUCCESS);
    }
    let mut local = vec![loaded.project_root.clone()];
    if cwd != loaded.project_root {
        local.push(cwd);
    }
    let ctx = import::Context {
        workspace: None,
        local,
    };
    let (_, owned) = tool_owned(config_dir.as_deref());
    let mut plan: Vec<(String, serde_json::Value)> = Vec::new();
    for (tool, path) in files {
        println!("{} ({tool}):", visible(&path.display().to_string()));
        let report = match import::read(&path, import::MAX_BYTES, &ctx) {
            Ok(report) => report,
            Err(err) => {
                println!("  cannot read it: {}", visible(&err));
                continue;
            }
        };
        if report.servers.is_empty() && report.skipped.is_empty() {
            println!("  no MCP servers");
        }
        for (name, reason) in &report.skipped {
            println!("  - {}: {}", visible(name), visible(reason));
        }
        for server in report.servers {
            let (name, mut entry, mut notes) = (server.name, server.entry, server.notes);
            let skip = |why: &str| println!("  - {name}: {}", visible(why));
            // A name only a project layer defines does not block the user's own server (T45-008):
            // the user's definition wins over the project's anyway, and in a folder with no git root
            // (the home folder) `~/.cursor/mcp.json` itself is loaded as a pending project file.
            // One already in `mcp.json` is skipped too: the writer never replaces it.
            let defined = loaded.config.mcp.contains_key(&name)
                && !loaded.project_mcp_servers.contains(&name);
            if defined || owned["mcp"].get(&name).is_some() {
                skip("already defined (`hae mcp get` shows where); not imported");
                continue;
            }
            if plan.iter().any(|(n, _)| *n == name) {
                skip("found in an earlier file too; the first one is kept");
                continue;
            }
            if let Err(why) = strip_keys(&mut entry, &loaded.key_names, &mut notes) {
                skip(&why);
                continue;
            }
            let server: McpServerConfig =
                serde_json::from_value(entry.clone()).context("invalid server")?;
            let secrets = literal_secrets(&entry);
            if !secrets.is_empty() {
                let what = secrets.join(", ");
                if !literal {
                    skip(&format!(
                        "{what}: looks like a secret in clear; not imported. Write it as ${{VAR}} \
                         in the source and import again, or pass --literal to copy it in clear \
                         (mcp.json, mode 0600)"
                    ));
                    continue;
                }
                notes.push(format!("{what} copied in clear (--literal)"));
            }
            println!("  + {name}: {}", visible(&mcp_line(&server)));
            for note in notes {
                println!("      {}", visible(&note));
            }
            plan.push((name, entry));
        }
    }
    let dir = config_dir.context("cannot determine the config directory")?;
    let file = hae_config::mcp_file(&dir);
    if plan.is_empty() {
        println!("nothing to import");
        return Ok(ExitCode::SUCCESS);
    }
    let count = plan.len();
    if dry_run {
        println!(
            "dry run: {count} server(s) would be added to {}",
            file.display()
        );
        return Ok(ExitCode::SUCCESS);
    }
    if !yes {
        use std::io::Write;
        eprint!("add {count} server(s) to {}? [y/N] ", file.display());
        std::io::stderr().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("nothing written");
            return Ok(ExitCode::SUCCESS);
        }
    }
    let names: Vec<String> = plan.iter().map(|(n, _)| n.clone()).collect();
    mcp_write::add_user_servers(&dir, &plan, literal)?;
    println!(
        "added {} to {}; each starts once you approve it: the trust screen asks at the next start (`/mcp` lists them)",
        names.join(", "),
        file.display()
    );
    Ok(ExitCode::SUCCESS)
}

/// Remove what would hand a model provider's API key to the server: an env or header named like
/// one of `keys` or reading one (`{env:NVIDIA_API_KEY}`). A command or URL that reads one
/// refuses the server.
fn strip_keys(
    entry: &mut serde_json::Value,
    keys: &std::collections::BTreeSet<String>,
    notes: &mut Vec<String>,
) -> std::result::Result<(), String> {
    let reads = |text: &str| keys.iter().any(|k| text.contains(&format!("{{env:{k}}}")));
    let fixed = [entry.get("command"), entry.get("url")];
    if fixed.into_iter().flatten().any(|v| reads(&v.to_string())) {
        return Err("its command or URL reads a model provider's API key; not imported".into());
    }
    for section in ["environment", "headers"] {
        if let Some(map) = entry.get_mut(section).and_then(|m| m.as_object_mut()) {
            map.retain(|name, value| {
                let hit = keys.contains(name) || value.as_str().is_some_and(reads);
                if hit {
                    notes.push(format!(
                        "{section} {name} removed: a model provider's API key"
                    ));
                }
                !hit
            });
        }
    }
    Ok(())
}

/// `entry` with the secrets of its command, environment and URL as `***` (T109-001): an argument
/// the secret rule does not flag (`-H 'Authorization: …'`) is stored, and not printed.
fn shown_entry(entry: &serde_json::Value) -> serde_json::Value {
    let mut entry = entry.clone();
    if let Some(command) = entry.get_mut("command") {
        let args: Vec<String> = serde_json::from_value(command.clone()).unwrap_or_default();
        *command = hide_args(&args).into();
    }
    if let Some(serde_json::Value::String(url)) = entry.get_mut("url") {
        *url = hide_server_url(url);
    }
    for section in ["environment", "headers"] {
        let vars = entry.get_mut(section).and_then(|v| v.as_object_mut());
        for (name, value) in vars.into_iter().flatten() {
            if let serde_json::Value::String(value) = value {
                *value = hide_env(name, value);
            }
        }
    }
    entry
}

fn literal_values(env: &[(String, String)], headers: &[(String, String)]) -> Vec<String> {
    env.iter()
        .chain(headers)
        .map(|(_, v)| v.clone())
        .filter(|v| !v.is_empty())
        .collect()
}

/// The servers in `<config_dir>/mcp.json`.
fn tool_owned(config_dir: Option<&Path>) -> (Option<PathBuf>, serde_json::Value) {
    let Some(file) = config_dir.map(hae_config::mcp_file) else {
        return (None, serde_json::json!({}));
    };
    let doc = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    (Some(file), doc)
}

fn origin(loaded: &LoadedConfig, owned: &serde_json::Value, name: &str) -> &'static str {
    if loaded.project_mcp_servers.contains(name) {
        "project"
    } else if owned["mcp"].get(name).is_some() {
        "mcp.json"
    } else {
        "your config"
    }
}

fn list(
    loaded: &LoadedConfig,
    config_dir: Option<&Path>,
    data_dir: Option<PathBuf>,
    json: bool,
) -> Result<ExitCode> {
    let (_, owned) = tool_owned(config_dir);
    let choices = data_dir
        .map(|d| state::load_state(&state::state_path(&d), &loaded.project_root))
        .unwrap_or_default();
    let mut rows = Vec::new();
    for (name, server) in &loaded.config.mcp {
        let origin = origin(loaded, &owned, name);
        let choice = choices.get(name).copied();
        if json {
            rows.push(serde_json::json!({
                "name": name,
                "type": kind(server),
                "origin": origin,
                "enabled": choice.unwrap_or(server.enabled()),
                "state": choice,
            }));
        } else {
            let here = match choice {
                Some(true) => ", on here",
                Some(false) => ", off here",
                None => "",
            };
            println!("{}: {} [{origin}{here}]", visible(name), mcp_line(server));
        }
    }
    if json {
        println!("{}", serde_json::Value::Array(rows));
    } else if loaded.config.mcp.is_empty() {
        println!("no MCP servers configured");
    }
    Ok(ExitCode::SUCCESS)
}

fn kind(server: &McpServerConfig) -> &'static str {
    match server {
        McpServerConfig::Local { .. } => "local",
        McpServerConfig::Remote { .. } => "remote",
    }
}

fn server<'a>(loaded: &'a LoadedConfig, name: &str) -> Result<&'a McpServerConfig> {
    loaded
        .config
        .mcp
        .get(name)
        .with_context(|| format!("no MCP server {}", visible(name)))
}

/// The argv with its secrets as `***` ([`hide_args`]), then known secrets scrubbed.
fn shown_command(command: &[String], secrets: &[String]) -> String {
    visible(&scrub(&hide_args(command).join(" "), secrets))
}

async fn get(
    loaded: &LoadedConfig,
    config_dir: Option<&Path>,
    name: &str,
    probe: bool,
    json: bool,
) -> Result<ExitCode> {
    let server = server(loaded, name)?;
    let secrets = secrets_of(loaded);
    let (_, owned) = tool_owned(config_dir);
    let origin = origin(loaded, &owned, name);
    let mut detail = serde_json::json!({"name": name, "type": kind(server), "origin": origin,
        "enabled": server.enabled()});
    match server {
        McpServerConfig::Local {
            command,
            cwd,
            environment,
            ..
        } => {
            detail["command"] = shown_command(command, &secrets).into();
            detail["cwd"] = serde_json::json!(cwd);
            detail["env"] = serde_json::json!(environment.keys().collect::<Vec<_>>());
        }
        McpServerConfig::Remote { url, headers, .. } => {
            detail["url"] = visible(&hide_server_url(&safe_url(url))).into();
            detail["headers"] = serde_json::json!(headers.keys().collect::<Vec<_>>());
        }
    }
    let (startup, tool) = hae_core::mcp_timeouts(server);
    detail["startup_timeout_ms"] = (startup.as_millis() as u64).into();
    detail["tool_timeout_ms"] = (tool.as_millis() as u64).into();
    let mut code = ExitCode::SUCCESS;
    if probe {
        let report = run_probe(loaded, name, server).await?;
        if !matches!(report.status, McpStatus::Connected { .. }) {
            code = ExitCode::from(1);
        }
        detail["probe"] = probe_json(&report, &secrets);
    }
    if json {
        println!("{detail}");
        return Ok(code);
    }
    for (key, value) in detail.as_object().into_iter().flatten() {
        if key == "probe" {
            continue;
        }
        let value = match value {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        println!("{key}: {value}");
    }
    if let Some(probe) = detail.get("probe") {
        print_probe(probe);
    }
    Ok(code)
}

async fn test(loaded: &LoadedConfig, name: &str) -> Result<ExitCode> {
    let server = server(loaded, name)?;
    let report = run_probe(loaded, name, server).await?;
    let secrets = secrets_of(loaded);
    print_probe(&probe_json(&report, &secrets));
    Ok(match report.status {
        McpStatus::Connected { .. } => ExitCode::SUCCESS,
        _ => ExitCode::from(1),
    })
}

/// Probe `name`, never a project-defined server: starting it here would run project code
/// without the approval a session asks for.
async fn run_probe(
    loaded: &LoadedConfig,
    name: &str,
    server: &McpServerConfig,
) -> Result<hae_core::mcp_probe::Probe> {
    if loaded.project_mcp_servers.contains(name) {
        bail!(
            "{}: defined by a project config; it is never started from here. Start a session and \
             approve it there",
            visible(name)
        );
    }
    let hidden: Vec<String> = loaded
        .key_names
        .iter()
        .cloned()
        .chain(loaded.config.provider_key_names())
        .collect();
    // T60-008: as the session starts it (a project's server never gets here).
    let outside = (loaded.config.isolation).outside_of(
        "mcp",
        [&name.to_owned()],
        &loaded.project_mcp_servers,
    );
    Ok(hae_core::mcp_probe::probe(
        name,
        server.clone(),
        hidden,
        outside,
        loaded.project_root.clone(),
    )
    .await)
}

/// The probe report as shown: server text escaped and every known secret replaced.
fn probe_json(report: &hae_core::mcp_probe::Probe, secrets: &[String]) -> serde_json::Value {
    let clean = |text: &str| visible(&scrub(text, secrets));
    let (status, error, stderr) = match &report.status {
        McpStatus::Connected { .. } => ("connected", None, Vec::new()),
        McpStatus::Failed { error, stderr, .. } => ("failed", Some(error.as_str()), stderr.clone()),
        McpStatus::NeedsAuth { error } => ("needs sign-in", Some(error.as_str()), Vec::new()),
        McpStatus::Connecting => ("no answer", None, Vec::new()),
        McpStatus::Disabled => ("disabled", None, Vec::new()),
        // TR2: a project server waiting for approval (the probe never starts one)
        McpStatus::Pending => ("pending approval", None, Vec::new()),
    };
    let cause = match &report.status {
        McpStatus::Failed { cause, .. } => serde_json::to_value(cause).unwrap_or_default(),
        _ => serde_json::Value::Null,
    };
    serde_json::json!({
        "status": status,
        "cause": cause,
        "error": error.map(clean),
        "stderr": stderr.iter().map(|l| clean(l)).collect::<Vec<_>>(),
        "tools": report.tools.iter().map(|(n, d)| {
            let first = d.lines().next().unwrap_or("");
            let first: String = first.chars().take(100).collect();
            serde_json::json!({"name": clean(n), "description": clean(&first)})
        }).collect::<Vec<_>>(),
        "instructions": report.instructions.as_deref().map(|t| {
            let t: String = t.chars().take(300).collect();
            clean(&t)
        }),
    })
}

fn print_probe(probe: &serde_json::Value) {
    let tools = probe["tools"].as_array().cloned().unwrap_or_default();
    match probe["status"].as_str() {
        Some("connected") => println!("probe: connected, {} tools", tools.len()),
        Some(status) => println!(
            "probe: {status}: {}",
            probe["error"]
                .as_str()
                .unwrap_or("no answer within the startup timeout")
        ),
        None => {}
    }
    for tool in &tools {
        println!(
            "  {}  {}",
            tool["name"].as_str().unwrap_or(""),
            tool["description"].as_str().unwrap_or("")
        );
    }
    for line in probe["stderr"].as_array().into_iter().flatten() {
        println!("  stderr | {}", line.as_str().unwrap_or(""));
    }
    if let Some(text) = probe["instructions"].as_str() {
        println!("  instructions | {text}");
    }
}

fn remove(loaded: &LoadedConfig, config_dir: Option<PathBuf>, name: &str) -> Result<ExitCode> {
    let removed = match config_dir.as_deref() {
        Some(dir) => {
            let held = mcp_write::read_user_servers(dir)
                .ok()
                .and_then(|mut servers| servers.remove(name));
            let removed = mcp_write::remove_user_server(dir, name)?;
            // ST7a: the secrets typed for it in the page go with it.
            if let (Some(held), Some(data)) = (held.filter(|_| removed), hae_config::data_dir())
                && !hae_config::secrets::forget(&data, dir, &held)
            {
                eprintln!(
                    "a secret of {name} stays in {}",
                    data.join("secrets").display()
                );
            }
            removed
        }
        None => false,
    };
    if !removed {
        match loaded.config.mcp.get(name) {
            None => bail!("no MCP server {}", visible(name)),
            Some(_) if loaded.project_mcp_servers.contains(name) => {
                bail!("{name} is defined by a project config; edit that file")
            }
            Some(_) => {
                bail!(
                    "{name} is defined in your settings file, not by `hae mcp add`; remove it in the web page (hae serve --open): Settings › Connections › {name}"
                )
            }
        }
    }
    let file = config_dir
        .map(|dir| hae_config::mcp_file(&dir))
        .context("cannot determine the config directory")?;
    println!("{}: removed {name}", file.display());
    Ok(ExitCode::SUCCESS)
}

fn set(loaded: &LoadedConfig, data_dir: Option<PathBuf>, name: &str, on: bool) -> Result<ExitCode> {
    server(loaded, name)?;
    let data = data_dir.context("cannot determine the data directory")?;
    let path = state::state_path(&data);
    state::save_state(&path, &loaded.project_root, name, on)
        .with_context(|| format!("cannot write {}", path.display()))?;
    let word = if on { "on" } else { "off" };
    println!(
        "{name}: {word} for {} (in {})",
        loaded.project_root.display(),
        path.display()
    );
    if on && loaded.project_mcp_servers.contains(name) {
        println!("a project server: a session still asks before it starts it");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn shows_commands_without_flag_secrets() {
        assert_eq!(
            shown_command(&s(&["srv", "--token", "abc", "--api-key=x", "-v"]), &[]),
            "srv --token *** --api-key=*** -v"
        );
        assert_eq!(
            shown_command(
                &s(&["srv", "plain-secret-value"]),
                &["plain-secret-value".into()]
            ),
            "srv ***"
        );
    }
}
