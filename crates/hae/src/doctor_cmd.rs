//! `hae doctor`: checks the setup without needing a key. The config is found and valid, the
//! data and state directories are writable, the main model's provider has a key (by variable
//! name only, never the value), its model list answers, git is on PATH and the web bundle is
//! embedded. Exit 0 when nothing failed, 1 otherwise.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use hae_core::commands::scrub;
use hae_provider::ProviderError;

/// How long the model list may take before it counts as unreachable.
const MODELS_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Ok,
    Warn,
    Fail,
}

struct Report(Vec<(Level, String, String, Option<String>)>);

impl Report {
    fn add(&mut self, level: Level, what: &str, detail: impl Into<String>, fix: Option<String>) {
        self.0.push((level, what.to_owned(), detail.into(), fix));
    }
}

/// The first variable to set among those tried (an env file is a path, not a variable).
fn key_var(tried: &[String]) -> &str {
    (tried.iter())
        .find(|t| !t.contains(['/', '\\']))
        .map_or("the key variable", String::as_str)
}

/// The lines printed after a missing-key error: what to do next (first run, work item 15).
pub(crate) fn no_key_help(tried: &[String]) -> String {
    let var = key_var(tried);
    format!(
        "Next: export {var}=<your key>, then run hae again.\n\
         Another provider: --model openrouter/<id> (OPENROUTER_API_KEY), openai/<id> (OPENAI_API_KEY),\n\
         anthropic/<id> (ANTHROPIC_API_KEY), or a local server that needs no key (ollama/<id>, lmstudio/<id>).\n\
         Details: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md\n\
         Check the setup without a key: hae doctor"
    )
}

pub(crate) async fn run(cwd: PathBuf, model: Option<&str>) -> ExitCode {
    use Level::*;
    let mut r = Report(Vec::new());
    let mut secrets = Vec::new();

    match hae_host::load_config(cwd, model, None, None) {
        Err(e) => r.add(
            Fail,
            "config",
            format!("invalid: {e:#}"),
            Some("fix the file it names".into()),
        ),
        Result::Ok((options, loaded)) => {
            secrets = hae_core::commands::secrets_of(&loaded);
            let files: Vec<String> = (loaded.layers.iter())
                .filter_map(|l| l.path.as_ref().map(|p| p.display().to_string()))
                .collect();
            let found = if files.is_empty() {
                "no config file, the defaults apply".to_owned()
            } else {
                format!("valid: {}", files.join(", "))
            };
            r.add(Ok, "config", found, None);
            for w in &loaded.warnings {
                r.add(
                    Warn,
                    "config",
                    w.clone(),
                    Some("edit the key it names".into()),
                );
            }
            key_and_models(&mut r, &loaded, &options).await;
        }
    }
    for (what, dir) in [
        ("data dir", hae_config::data_dir()),
        ("state dir", hae_config::state_dir()),
    ] {
        match dir.as_deref().map(writable) {
            Some(Result::Ok(())) => r.add(Ok, what, format!("{} writable", path(&dir)), None),
            Some(Err(e)) => r.add(
                Fail,
                what,
                format!("{} not writable: {e}", path(&dir)),
                Some("fix its permissions, or set XDG_DATA_HOME / XDG_STATE_HOME".into()),
            ),
            None => r.add(
                Fail,
                what,
                "unknown: HOME is not set",
                Some("set HOME".into()),
            ),
        }
    }
    match std::process::Command::new("git").arg("--version").output() {
        Result::Ok(out) if out.status.success() => {
            let version = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            r.add(Ok, "git", version, None)
        }
        _ => r.add(
            Fail,
            "git",
            "not found on PATH",
            Some("install git (review, diff and knowledge read the repository with it)".into()),
        ),
    }
    if hae_serve::http::embedded("index.html") {
        let line = crate::web_version_line(include_str!("../../hae-serve/web/BUILD.json"));
        r.add(Ok, "web bundle", line, None);
    } else {
        r.add(
            Fail,
            "web bundle",
            "not embedded",
            Some("rebuild with ui/tools/build.sh".into()),
        );
    }

    let mut failed = 0;
    for (level, what, detail, fix) in &r.0 {
        let name = match level {
            Ok => "ok",
            Warn => "warn",
            Fail => {
                failed += 1;
                "fail"
            }
        };
        println!("{name:<5} {what:<11} {}", scrub(detail, &secrets));
        if let Some(fix) = fix {
            println!("{:<17} fix: {fix}", "");
        }
    }
    let count = |l: Level| r.0.iter().filter(|c| c.0 == l).count();
    println!("{} ok, {} warn, {failed} fail", count(Ok), count(Warn));
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The main model's provider: its key (present or absent, by name) and its model list.
async fn key_and_models(
    r: &mut Report,
    loaded: &hae_config::LoadedConfig,
    options: &hae_config::LoadOptions,
) {
    use Level::*;
    let c = &loaded.config;
    let model = c.model.as_deref().unwrap_or(hae_config::DEFAULT_MODEL);
    let id = c.parse_model_ref(model).0;
    let what = "api key";
    let provider = match hae_host::providers(loaded, options).get(&id) {
        Err(ProviderError::MissingApiKey { tried }) => {
            r.add(
                Fail,
                what,
                format!("{id}: absent (tried {})", tried.join(", ")),
                Some(format!(
                    "export {}=<your key>, or use another provider (https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md)",
                    key_var(&tried)
                )),
            );
            r.add(Warn, "models", "not checked: no key", None);
            return;
        }
        Err(e) => {
            r.add(Fail, what, format!("{id}: {e}"), None);
            return;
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
    if keyless {
        r.add(Ok, what, format!("{id}: not needed"), None);
    } else {
        r.add(Ok, what, format!("{id}: present (reads {names})"), None);
    }
    match tokio::time::timeout(MODELS_TIMEOUT, provider.list_models()).await {
        Result::Ok(Result::Ok(list)) => r.add(
            Ok,
            "models",
            format!("{id}: reachable, {} models", list.len()),
            None,
        ),
        Result::Ok(Err(e)) => r.add(
            Fail,
            "models",
            format!("{id}: {e}"),
            Some("check the network, the key and the provider's base_url".into()),
        ),
        Err(_) => r.add(
            Fail,
            "models",
            format!("{id}: no answer in {} s", MODELS_TIMEOUT.as_secs()),
            Some("check the network and the provider's base_url".into()),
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

#[cfg(test)]
mod tests {
    #[test]
    fn no_key_help_names_the_variable_not_the_env_file() {
        let help = super::no_key_help(&["/p/.env".into(), "OPENAI_API_KEY".into()]);
        assert!(
            help.starts_with("Next: export OPENAI_API_KEY=<your key>"),
            "{help}"
        );
        assert!(
            help.contains("https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md")
                && help.contains("hae doctor")
        );
    }
}
