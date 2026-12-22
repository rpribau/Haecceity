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
        "no config file, the defaults apply".to_owned()
    } else {
        format!("valid: {}", files.join(", "))
    };
    let mut rows = vec![row(SetupCheckLevel::Ok, "config", found, None)];
    rows.extend(loaded.warnings.iter().map(|w| {
        row(
            SetupCheckLevel::Warn,
            "config",
            w.clone(),
            Some("edit the key it names".into()),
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
                    "export {}=<your key>, or use another provider (https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md)",
                    key_var(&tried)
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
    let keyless = c
        .provider_config(&id)
        .is_some_and(|p| p.api_key.is_none() && p.api_key_env.is_empty() && p.env_file.is_none());
    let names = c
        .provider_config(&id)
        .map(|p| p.api_key_env.join(", "))
        .unwrap_or_default();
    // FR5: config, environment and env file had none, so the key came from the key file.
    let stored = loaded.stored_keys.get(&id).filter(|_| {
        c.provider_config(&id).is_some_and(|p| {
            !p.foreign_base_url
                && hae_provider::ApiKey::resolve(&p, env, &loaded.project_root).is_err()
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
