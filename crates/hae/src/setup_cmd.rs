//! The guided set-up in the terminal (docs/design/V0.3.1.md §5.5, FR3): `hae setup`, and what a
//! missing key opens on an interactive terminal. The screen is `hae_tui::first_run`; its data and
//! actions are FR2's `hae_host::setup` on a host built without the main provider's key check.
//! The key reaches only `setup::check` and `setup::save_key`, by reference; nothing here logs.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use hae_config::keys::Secret;
use hae_host::setup;
use hae_protocol::visible;
use hae_protocol::wire::{SetupErrorKind, SetupKeySource, SetupModelsResult};
use hae_tui::{Setup, SetupEnd};

/// `~/…` for a path under the home folder, as the screen shows paths.
fn shown(path: &str, home: Option<&Path>) -> String {
    match home.and_then(|h| Path::new(path).strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.to_owned(),
    }
}

/// The sentence for a `model` the config file refused.
fn write_refused(e: &hae_config::write::WriteError, file: &str) -> String {
    match e {
        hae_config::write::WriteError::Symlink(_) => format!(
            "{file} is a link; hae writes only a plain file. Put \"model\" in the file it points to."
        ),
        e => e.to_string(),
    }
}

/// Runs the set-up until the person starts (the model it saved) or leaves. `again`: `hae setup`
/// (the provider in use is marked).
pub(crate) async fn run(model: Option<&str>, agent: Option<&str>, again: bool) -> Result<SetupEnd> {
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    let (options, loaded) = hae_host::load_config(cwd.clone(), model, agent, None)?;
    hae_core::isolation::set_for_process(Some(&loaded.config.isolation));
    let providers = hae_host::providers(&loaded, &options);
    let host = Arc::new(hae_host::Host::setup(loaded, providers, cwd, Vec::new())?);
    // Reads the environment, the key file and PATH; starts the project's reading build.
    let status = setup::state(&host);
    let loaded = host.loaded();
    let home = options.env.get("HOME").map(Path::new);
    let config_file = shown(&status.config_file, home);
    let (main_provider, main_id) = loaded.config.parse_model_ref(&status.model);
    let mut rows = status.providers.clone();
    // the variable that holds a key first, so the row can name it (`key in OPENAI_API_KEY`)
    for p in &mut rows {
        if p.key_source == Some(SetupKeySource::Env) {
            match p
                .key_vars
                .iter()
                .position(|v| options.env.get(v).is_some_and(|v| !v.is_empty()))
            {
                Some(i) => p.key_vars.swap(0, i),
                None => p.key_vars.clear(), // an env file
            }
        }
    }
    let rt = tokio::runtime::Handle::current();
    let progress = hae_core::knowledge::progress_for(host.project_root());
    let user_file = loaded.user_dir.as_deref().map(hae_config::write::user_file);
    let (h1, h2, h3, h4) = (host.clone(), host.clone(), host.clone(), host.clone());
    let (rt1, rt2, rt3) = (rt.clone(), rt.clone(), rt.clone());
    let refused_file = config_file.clone();
    let project = host
        .project_root()
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let screen = Setup {
        project,
        providers: rows,
        model: (main_provider, main_id),
        key_file: status
            .key_file
            .as_deref()
            .map(|k| shown(k, home))
            .unwrap_or_else(|| "the key file".to_owned()),
        config_file,
        knowledge: loaded.config.knowledge.enabled,
        again,
        checks: status.checks.clone(),
        now: hae_config::keys::now(),
        reading: Box::new(move || progress.snapshot()),
        local: Arc::new(move || rt1.block_on(setup::find_local(&h1))),
        check: Arc::new(move |id: &str, key: Option<&Secret>| {
            rt2.block_on(setup::check(&h2, id, key))
                .unwrap_or_else(|e| SetupModelsResult {
                    models: Vec::new(),
                    // FR2's refusals are fixed sentences: no key in them
                    error: Some(visible(&e.message)),
                    measured: None,
                    key_verified: None,
                    error_kind: Some(SetupErrorKind::Other),
                })
        }),
        save_key: Box::new(move |id: &str, key: &Secret| {
            let copy = Secret::new(key.expose().to_owned());
            match rt3.block_on(setup::save_key(&h3, id, copy, false)) {
                Ok(r) if r.saved => Ok(()),
                Ok(_) => Err("the key was not saved".to_owned()),
                Err(e) => Err(e.message),
            }
        }),
        remove_key: Box::new(move |id: &str| {
            setup::remove_key(&h4, id)
                .map(|_| ())
                .map_err(|e| e.message)
        }),
        save_model: Box::new(move |model: &str| {
            let file = user_file
                .as_deref()
                .ok_or_else(|| "there is no config folder to write \"model\" in".to_owned())?;
            hae_config::write::set_key(file, &["model"], &serde_json::json!(model))
                .map(|_| ())
                .map_err(|e| write_refused(&e, &refused_file))
        }),
        builtin_models: Box::new(|id: &str| {
            if id == hae_config::CLAUDE_SUBSCRIPTION {
                let routes = hae_provider::claude_code::catalog::picker_routes();
                return (routes.into_iter().map(|(r, _)| r).collect(), 0);
            }
            let ids: Vec<String> = hae_provider::profile::builtin_ids()
                .into_iter()
                .filter(|m| hae_provider::profile::builtin(id, m).is_some())
                .map(str::to_owned)
                .collect();
            let n = ids.len();
            (ids, n)
        }),
    };
    let tui = loaded.config.tui.clone();
    let end = tokio::task::spawn_blocking(move || hae_tui::first_run(screen, &tui))
        .await
        .context("the set-up stopped")??;
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_under_home_are_shown_with_a_tilde() {
        let home = Path::new("/home/alice");
        assert_eq!(
            shown("/home/alice/.config/hae/hae.jsonc", Some(home)),
            "~/.config/hae/hae.jsonc"
        );
        assert_eq!(shown("/etc/hae.jsonc", Some(home)), "/etc/hae.jsonc");
        assert_eq!(shown("/x", None), "/x");
    }
}
