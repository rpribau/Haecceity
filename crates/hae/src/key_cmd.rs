//! `hae key list|set|remove` (FR5, `docs/design/V0.3.1.md` §5.7): the model key file
//! `<data_dir>/model-keys/keys.json`. A CLI subcommand only: the model cannot reach it.
//!
//! - No command takes a key as an argument (a command line is visible to other users and kept in
//!   the shell's history). `set` reads the terminal (masked) or one line of stdin; anything after
//!   the provider is refused with one fixed sentence that never repeats it (`[P8]`).
//! - Nothing prints a key: `list` says where each provider's key comes from, never a value.
//! - A key is saved bound to the origin of the provider's `base_url` and never for plain `http`
//!   to another machine (`[P3]`).

use std::io::{IsTerminal, Read};
use std::path::Path;
use std::process::ExitCode;

use clap::Subcommand;
use hae_config::keys::{self, Secret};
use hae_config::{LoadOptions, LoadedConfig, ProviderConfig};

#[derive(Subcommand)]
pub enum KeyCommand {
    /// Every provider that takes a key: where its key comes from (environment, key file, your
    /// config, none) and the key file's path. Never a value.
    List {
        #[arg(long)]
        json: bool,
        #[arg(hide = true, trailing_var_arg = true, allow_hyphen_values = true)]
        extra: Vec<String>,
    },
    /// Save a provider's key in the key file (replacing the one it had: this is how a key is
    /// rotated). Asks for it on a terminal without showing it; otherwise reads one line of
    /// stdin: `printf %s "$KEY" | hae key set openai`. A key is never an argument.
    Set {
        #[arg(allow_hyphen_values = true)]
        provider: String,
        #[arg(hide = true, trailing_var_arg = true, allow_hyphen_values = true)]
        extra: Vec<String>,
    },
    /// Remove a provider's key from the key file and say what applies now.
    Remove {
        #[arg(allow_hyphen_values = true)]
        provider: String,
        #[arg(hide = true, trailing_var_arg = true, allow_hyphen_values = true)]
        extra: Vec<String>,
    },
    #[command(external_subcommand)]
    Other(#[allow(dead_code)] Vec<String>),
}

/// `[P8]` The one answer to anything typed after the provider.
const AS_ARGUMENT: &str = "hae: a key is never given as an argument; what you typed is now in your \
                           shell's history: revoke that key";
/// What stdin may hold.
const MAX_STDIN: u64 = 4096;

pub fn run(command: KeyCommand, loaded: &LoadedConfig, options: &LoadOptions) -> ExitCode {
    let extra = match &command {
        KeyCommand::List { extra, .. }
        | KeyCommand::Set { extra, .. }
        | KeyCommand::Remove { extra, .. } => !extra.is_empty(),
        KeyCommand::Other(_) => {
            eprintln!("hae: unknown key command (list, set, remove); a key is never an argument");
            return ExitCode::from(2);
        }
    };
    if extra {
        eprintln!("{AS_ARGUMENT}");
        return ExitCode::from(2);
    }
    let Some(data) = keys::dir_in(&options.env) else {
        eprintln!("hae: no data folder (set HOME or XDG_DATA_HOME)");
        return ExitCode::FAILURE;
    };
    let project = [loaded.project_root.as_path(), options.cwd.as_path()];
    match command {
        KeyCommand::List { json, .. } => list(loaded, options, &data, json),
        KeyCommand::Set { provider, .. } => set(loaded, options, &data, &project, &provider),
        KeyCommand::Remove { provider, .. } => remove(loaded, options, &data, &project, &provider),
        KeyCommand::Other(_) => unreachable!("answered above"),
    }
}

/// The provider `id` when it exists and takes a key. The name is never echoed when it does not:
/// it may be a key typed in the wrong place.
fn provider(loaded: &LoadedConfig, id: &str) -> Option<ProviderConfig> {
    let p = loaded.config.provider_config(id)?;
    takes_key(&p).then_some(p)
}

fn takes_key(p: &ProviderConfig) -> bool {
    !(p.api_key_env.is_empty() && p.env_file.is_none())
}

fn unknown() -> ExitCode {
    eprintln!(
        "hae: not a provider that takes a key (the name is not repeated); `hae key list` names them"
    );
    ExitCode::from(2)
}

/// Where `id`'s key comes from, in `ApiKey::resolve_with`'s order, and when the key file's was
/// saved when it is the one used. Never the key.
fn source(
    loaded: &LoadedConfig,
    options: &LoadOptions,
    id: &str,
    p: &ProviderConfig,
) -> (String, Option<u64>) {
    if p.api_key.as_deref().is_some_and(|k| !k.is_empty()) {
        return ("your config".to_owned(), None);
    }
    if let Some(name) =
        (p.api_key_env.iter()).find(|n| options.env.get(*n).is_some_and(|v| !v.is_empty()))
    {
        return (format!("environment {name}"), None);
    }
    if let Some(file) = &p.env_file
        && hae_provider::ApiKey::resolve(p, &Default::default(), &loaded.project_root).is_ok()
    {
        return (format!("env file {}", file.display()), None);
    }
    let Some((host, saved)) = loaded.stored_keys.get(id) else {
        return ("none".to_owned(), None);
    };
    let origin = keys::origin(&p.base_url).unwrap_or_default();
    if keys::under_session() {
        return (
            "none (a Haecceity session started this command; the key file's key is for commands you start yourself)"
                .to_owned(),
            None,
        );
    }
    if p.foreign_base_url {
        return (
            "none (this address comes from the environment or --config; the key file's key is not sent there)"
                .to_owned(),
            None,
        );
    }
    if *host != origin {
        return (
            format!("none (the key file's key was saved for {host}; save it again)"),
            None,
        );
    }
    if !keys::secure(&origin) {
        return (
            format!("none (the key file's key is not sent to plain http: {origin})"),
            None,
        );
    }
    (
        format!("key file, saved {}", keys::date(*saved)),
        Some(*saved),
    )
}

fn list(loaded: &LoadedConfig, options: &LoadOptions, data: &Path, json: bool) -> ExitCode {
    let file = keys::path(data);
    let rows: Vec<(String, String, Option<u64>)> = loaded
        .config
        .provider_ids()
        .into_iter()
        .filter_map(|id| {
            let p = provider(loaded, &id)?;
            let (from, saved) = source(loaded, options, &id, &p);
            Some((id, from, saved))
        })
        .collect();
    if json {
        let providers: Vec<_> = rows
            .iter()
            .map(|(id, from, saved)| {
                let mut row = serde_json::json!({ "provider": id, "source": from });
                if let Some(saved) = saved {
                    row["saved_at"] = (*saved).into();
                }
                row
            })
            .collect();
        let out =
            serde_json::json!({ "key_file": file.display().to_string(), "providers": providers });
        println!("{out}");
    } else {
        for (id, from, _) in &rows {
            println!("{id:<20} {from}");
        }
        println!("key file: {}", file.display());
    }
    ExitCode::SUCCESS
}

fn set(
    loaded: &LoadedConfig,
    options: &LoadOptions,
    data: &Path,
    project: &[&Path],
    id: &str,
) -> ExitCode {
    let Some(p) = provider(loaded, id) else {
        return unknown();
    };
    let Some(origin) = keys::origin(&p.base_url) else {
        eprintln!("hae: {id} has no http or https address (providers.{id}.base_url)");
        return ExitCode::FAILURE;
    };
    if !keys::secure(&origin) {
        eprintln!(
            "hae: {id}'s address is plain http to another machine ({origin}); a stored key is \
             never sent in clear: use https"
        );
        return ExitCode::FAILURE;
    }
    let file = keys::path(data);
    eprintln!(
        "hae: the key for {id} ({origin}) will be saved in {}",
        file.display()
    );
    let key = if std::io::stdin().is_terminal() {
        match hae_tui::secret::prompt(&format!("{id} key")) {
            Ok(Some(key)) => key,
            Ok(None) => {
                eprintln!("hae: nothing saved");
                return ExitCode::FAILURE;
            }
            Err(_) => {
                eprintln!("hae: the terminal could not be read");
                return ExitCode::FAILURE;
            }
        }
    } else {
        match read_stdin() {
            Ok(key) => key,
            Err(why) => {
                eprintln!("hae: {why}");
                return ExitCode::FAILURE;
            }
        }
    };
    if let Err(why) = keys::check_text(key.expose()) {
        eprintln!("hae: not saved: {why}");
        return ExitCode::FAILURE;
    }
    match keys::save(data, project, id, &key, &origin, keys::now()) {
        Ok(_) => {
            println!("saved; `hae doctor` checks it");
            let (from, _) = source(loaded, options, id, &p);
            if !from.starts_with("none") {
                println!(
                    "note: {id} uses its key from {from} first; the key file's is used without it"
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("hae: not saved: {e}");
            ExitCode::FAILURE
        }
    }
}

/// One line of stdin, at most 4 KiB, trimmed.
fn read_stdin() -> Result<Secret, &'static str> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(MAX_STDIN + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "stdin could not be read")?;
    if bytes.len() as u64 > MAX_STDIN {
        return Err("more than 4 KiB on stdin; give the key alone");
    }
    let text = String::from_utf8(bytes).map_err(|_| "not saved: a key is printable ASCII")?;
    let line = text.lines().next().unwrap_or_default().trim();
    if line.is_empty() {
        return Err("nothing on stdin: printf %s \"$KEY\" | hae key set <provider>");
    }
    Ok(Secret::new(line.to_owned()))
}

fn remove(
    loaded: &LoadedConfig,
    options: &LoadOptions,
    data: &Path,
    project: &[&Path],
    id: &str,
) -> ExitCode {
    let Some(p) = provider(loaded, id) else {
        return unknown();
    };
    match keys::remove(data, project, id) {
        Ok(removed) => {
            if removed {
                println!("removed {id}'s key from {}", keys::path(data).display());
            } else {
                println!("{id} had no key in the key file");
            }
            // What applies now: the key file no longer has one.
            let mut now = loaded.clone();
            now.stored_keys.remove(id);
            match source(&now, options, id, &p).0.as_str() {
                "none" => println!("{id} has no key now"),
                from => println!("{id} now uses its key from {from}"),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("hae: not removed: {e}");
            ExitCode::FAILURE
        }
    }
}
