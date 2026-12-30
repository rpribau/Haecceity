//! The checks of `hae doctor` as rows (FR2, `docs/design/V0.3.1.md` §5.4): `hae doctor` prints
//! them (its output and exit code unchanged) and `setup/status` serves the ones that make no
//! request. A key is named by its source only, never by its value.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hae_config::LoadedConfig;
use hae_protocol::wire::{SetupCheck, SetupCheckLevel};
use hae_provider::{ProviderError, ProviderSet};

/// How long the model list may take before it counts as unreachable.
pub const MODELS_TIMEOUT: Duration = Duration::from_secs(15);

fn row(
    level: SetupCheckLevel,
    what: &str,
    detail: impl Into<String>,
    fix: Option<String>,
) -> SetupCheck {
    SetupCheck {
        level,
        what: what.to_owned(),
        detail: detail.into(),
        fix,
    }
}

/// The first variable to set among those tried (an env file is a path, not a variable).
pub fn key_var(tried: &[String]) -> &str {
    (tried.iter())
        .find(|t| !t.contains(['/', '\\']))
        .map_or("the key variable", String::as_str)
}

/// A config that did not load.
pub fn config_error(e: &anyhow::Error) -> SetupCheck {
    row(
        SetupCheckLevel::Fail,
        "config",
        format!("invalid: {e:#}"),
        Some("fix the file it names".into()),
    )
}

/// The files the config was read from, then each warning of the loader.
pub fn config_rows(loaded: &LoadedConfig) -> Vec<SetupCheck> {
    let files: Vec<String> = (loaded.layers.iter())
        .filter_map(|l| l.path.as_ref().map(|p| p.display().to_string()))
        .collect();
    let found = if files.is_empty() {
        "no settings file yet, the built-in values apply".to_owned()
    } else {
        format!("valid: {}", files.join(", "))
    };
    let mut rows = vec![row(SetupCheckLevel::Ok, "config", found, None)];
    rows.extend(loaded.warnings.iter().map(|w| {
        // The warning names its key; no words here send anyone to a file for it (T85-010). A
        // shadowed skill names no key: the person has two folders with one name.
        let fix = if w.contains(": skill '") && w.contains("' is shadowed by ") {
            "remove or rename one of the two"
        } else {
            "/config shows where each value comes from"
        };
        row(SetupCheckLevel::Warn, "config", w.clone(), Some(fix.into()))
    }));
    // T90-003: a key written in a config file closes the file to the model.
    rows.extend(hae_core::secret_files(loaded).iter().map(|file| {
        row(
            SetupCheckLevel::Warn,
            "key written in a settings file",
            hae_core::secret_file_warning(file),
            Some("save it in the web page: Settings › Providers and keys".into()),
        )
    }));
    rows.extend(crate::catalog::url_problem(loaded).map(|why| {
        row(
            SetupCheckLevel::Warn,
            "catalog",
            why,
            Some("set mcp_catalog.url to an https address, or remove it".into()),
        )
    }));
    rows
}

/// The main model's provider: its key (present or absent, by source) and, with `models`, its
/// model list (one request to the provider).
pub async fn key_rows(
    loaded: &LoadedConfig,
    set: &ProviderSet,
    env: &BTreeMap<String, String>,
    models: bool,
) -> Vec<SetupCheck> {
    use SetupCheckLevel::*;
    let mut rows = Vec::new();
    let c = &loaded.config;
    let model = c.model.as_deref().unwrap_or(hae_config::DEFAULT_MODEL);
    let id = c.parse_model_ref(model).0;
    let what = "api key";
    let provider = match set.get(&id) {
        Err(ProviderError::MissingApiKey { tried }) => {
            rows.push(row(
                Fail,
                what,
                format!("{id}: absent (tried {})", tried.join(", ")),
                Some(format!(
                    "save a key: web page, Settings › Providers and keys, or hae key set {id}; other ways and other providers: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md"
                )),
            ));
            if models {
                rows.push(row(Warn, "models", "not checked: no key", None));
            }
            return rows;
        }
        Err(e) => {
            rows.push(row(Fail, what, format!("{id}: {e}"), None));
            return rows;
        }
        Result::Ok(p) => p,
    };
    let keyless = c.provider_config(&id).is_some_and(|p| {
        p.api_key.is_none()
            && (!p.takes_key() || p.optional_key && !loaded.stored_keys.contains_key(&id))
    });
    let names = c
        .provider_config(&id)
        .map(|p| p.api_key_env.join(", "))
        .unwrap_or_default();
    // FR5: config, environment and env file had none, so the key came from the key file.
    let stored = loaded.stored_keys.get(&id).filter(|_| {
        c.provider_config(&id).is_some_and(|p| {
            !p.foreign_base_url
                && p.api_key.is_none()
                && (p.optional_key
                    || hae_provider::ApiKey::resolve(&p, env, &loaded.project_root).is_err())
        })
    });
    if keyless {
        rows.push(row(Ok, what, format!("{id}: not needed"), None));
    } else if let Some((_, saved)) = stored {
        rows.push(row(
            Ok,
            what,
            format!(
                "{id}: present (key file, saved {})",
                hae_config::keys::date(*saved)
            ),
            None,
        ));
    } else {
        rows.push(row(
            Ok,
            what,
            format!("{id}: present (reads {names})"),
            None,
        ));
    }
    if !models {
        return rows;
    }
    rows.push(
        match tokio::time::timeout(MODELS_TIMEOUT, provider.list_models()).await {
            Result::Ok(Result::Ok(list)) => row(
                Ok,
                "models",
                format!("{id}: reachable, {} models", list.len()),
                None,
            ),
            Result::Ok(Err(e)) => row(
                Fail,
                "models",
                format!("{id}: {e}"),
                Some("check the network, the key and the provider's base_url".into()),
            ),
            Err(_) => row(
                Fail,
                "models",
                format!("{id}: no answer in {} s", MODELS_TIMEOUT.as_secs()),
                Some("check the network and the provider's base_url".into()),
            ),
        },
    );
    rows
}

/// The data and state folders are writable (a probe file is written and removed).
pub fn folder_rows(data: Option<PathBuf>, state: Option<PathBuf>) -> Vec<SetupCheck> {
    use SetupCheckLevel::*;
    [("data dir", data), ("state dir", state)]
        .into_iter()
        .map(|(what, dir)| match dir.as_deref().map(writable) {
            Some(Result::Ok(())) => row(Ok, what, format!("{} writable", path(&dir)), None),
            Some(Err(e)) => row(
                Fail,
                what,
                format!("{} not writable: {e}", path(&dir)),
                Some("fix its permissions, or set XDG_DATA_HOME / XDG_STATE_HOME".into()),
            ),
            None => row(
                Fail,
                what,
                "unknown: HOME is not set",
                Some("set HOME".into()),
            ),
        })
        .collect()
}

/// `git --version` answers.
pub fn git_row() -> SetupCheck {
    match hae_config::child::std_command("git")
        .arg("--version")
        .output()
    {
        Result::Ok(out) if out.status.success() => {
            let version = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            row(SetupCheckLevel::Ok, "git", version, None)
        }
        _ => row(
            SetupCheckLevel::Fail,
            "git",
            "not found on PATH",
            Some("install git (review, diff and knowledge read the repository with it)".into()),
        ),
    }
}

/// SB0 (SANDBOX-CHILDREN.md §4.5): the isolation of the commands the agent runs, the reason when
/// it is not fully on and the one thing that would change it; then (`[SA12]`) a row for each key
/// variable in this process's environment (`keys_in_env`, names only), which those commands can
/// read from Haecceity's own environment whatever the mode.
pub fn isolation_rows(
    mode: Option<&hae_config::child::Mode>,
    keys_in_env: &[String],
) -> Vec<SetupCheck> {
    use SetupCheckLevel::*;
    use hae_config::child::{Mode, Reason};
    let what = "isolation";
    let fix = |why: &Reason| {
        match why {
        Reason::Disabled => {
            Some("remove \"isolation\": {\"children\": \"off\"} from your settings file".into())
        }
        Reason::Env => Some("start hae without HAE_ISOLATION=off".into()),
        Reason::Root if cfg!(target_os = "linux") => Some(
            "run hae as a normal user (in a container: a user of its own, not root)".into(),
        ),
        Reason::OldKernel(_) => Some(
            "use a system with Linux 5.14 or later (Ubuntu 22.04, Debian 12, Fedora 35, RHEL 9)"
                .into(),
        ),
        Reason::NoPtrace => Some(
            "an administrator can set kernel.yama.ptrace_scope to 1, for the whole system".into(),
        ),
        Reason::NoSeccomp => Some(
            "let the container's seccomp profile allow seccomp, ptrace and process_vm_readv (Docker's own does)"
                .into(),
        ),
        Reason::AlreadySandboxed if cfg!(target_os = "linux") => Some(
            "start hae outside the other sandbox; in WSL use networkingMode=NAT in .wslconfig"
                .into(),
        ),
        _ => None,
    }
    };
    let mut rows = vec![match mode {
        Some(Mode::Full) => row(
            Ok,
            what,
            "on: the commands the agent runs cannot read your stored keys or .env files, or change Haecceity's settings",
            None,
        ),
        Some(Mode::ProcessOnly(why)) => row(
            Warn,
            what,
            format!(
                "partly on: {}; the commands the agent runs cannot reach other processes, but can read your stored keys and .env files",
                why.sentence()
            ),
            fix(why),
        ),
        Some(Mode::Off(why)) => row(
            Warn,
            what,
            format!(
                "off: {}; the commands the agent runs can read your stored keys and .env files and change Haecceity's settings",
                why.sentence()
            ),
            fix(why),
        ),
        None => row(Warn, what, "not decided", None),
    }];
    // T104: on Linux the supervisor refuses `/proc/<engine>/environ`, so a key in Haecceity's
    // environment is out of the children's reach (the start-up probe looks).
    let environ_closed = cfg!(target_os = "linux") && mode == Some(&Mode::Full);
    if !keys_in_env.is_empty() && !environ_closed {
        let stored = if mode == Some(&Mode::Full) {
            Some("hae key set keeps it where those commands cannot read it".into())
        } else {
            None
        };
        rows.push(row(
            Warn,
            what,
            format!(
                "a key is in your environment ({}): the commands the agent runs can read it from Haecceity's own environment",
                keys_in_env.join(", ")
            ),
            stored,
        ));
    }
    rows
}

/// The key variables of `loaded` (its providers' and its `{env:}` names) that `env` sets.
pub fn keys_in_env(loaded: &LoadedConfig, env: &BTreeMap<String, String>) -> Vec<String> {
    let mut names = loaded.config.provider_key_names();
    names.extend(loaded.key_names.iter().cloned());
    names
        .into_iter()
        .filter(|n| env.get(n).is_some_and(|v| !v.is_empty()))
        .collect()
}

/// Creates `dir` if needed and writes, then removes, a probe file in it.
fn writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(format!(".doctor-{}", std::process::id()));
    std::fs::write(&probe, b"")?;
    std::fs::remove_file(probe)
}

fn path(dir: &Option<PathBuf>) -> String {
    dir.as_deref()
        .map(|d| d.display().to_string())
        .unwrap_or_default()
}
