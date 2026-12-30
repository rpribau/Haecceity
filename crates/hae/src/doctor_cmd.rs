//! `hae doctor`: checks the setup without needing a key. The config is found and valid, the
//! data and state directories are writable, the main model's provider has a key (by variable
//! name only, never the value), its model list answers, git is on PATH and the web bundle is
//! embedded. Exit 0 when nothing failed, 1 otherwise.

use std::path::PathBuf;
use std::process::ExitCode;

use hae_core::commands::scrub;
use hae_host::doctor::{self, key_var};
use hae_protocol::wire::{SetupCheck, SetupCheckLevel};

/// The lines printed after a missing-key error: what to do next (first run, work item 15).
pub(crate) fn no_key_help(tried: &[String]) -> String {
    let var = key_var(tried);
    format!(
        "Next: export {var}=<your key>, then run hae again.\n\
         Or save it once: hae key set <provider> (it asks for the key), or run hae setup.\n\
         Another provider: --model openrouter/<id> (OPENROUTER_API_KEY), openai/<id> (OPENAI_API_KEY),\n\
         anthropic/<id> (ANTHROPIC_API_KEY), or a local server that needs no key (ollama/<id>, lmstudio/<id>).\n\
         Details: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md\n\
         Check the setup without a key: hae doctor"
    )
}

pub(crate) async fn run(cwd: PathBuf, model: Option<&str>) -> ExitCode {
    use SetupCheckLevel::*;
    let mut rows: Vec<SetupCheck> = Vec::new();
    let mut secrets = Vec::new();
    let mut keys_in_env = Vec::new();
    let mut check_updates = true;

    match hae_host::load_config(cwd, model, None, None) {
        Err(e) => {
            hae_core::isolation::set_for_process(None);
            rows.push(doctor::config_error(&e));
        }
        Result::Ok((options, loaded)) => {
            hae_core::isolation::set_for_process(Some(&loaded.config.isolation));
            check_updates = loaded.config.update.check;
            keys_in_env = doctor::keys_in_env(&loaded, &options.env);
            secrets = hae_core::commands::secrets_of(&loaded);
            rows.extend(doctor::config_rows(&loaded));
            let set = hae_host::providers(&loaded, &options);
            rows.extend(doctor::key_rows(&loaded, &set, &options.env, true).await);
        }
    }
    rows.extend(doctor::folder_rows(
        hae_config::data_dir(),
        hae_config::state_dir(),
    ));
    rows.push(doctor::git_row());
    rows.extend(doctor::isolation_rows(
        hae_config::child::isolation(),
        &keys_in_env,
    ));
    let web = |level, detail: String, fix: Option<&str>| SetupCheck {
        level,
        what: "web bundle".into(),
        detail,
        fix: fix.map(str::to_owned),
    };
    rows.push(if hae_serve::http::embedded("index.html") {
        let line = crate::web_version_line();
        web(Ok, line, None)
    } else {
        web(
            Fail,
            "not embedded".into(),
            Some("rebuild with ui/tools/build.sh"),
        )
    });
    // UPDATE.md §8: from the stamp, never a question. The release workflow reads this row.
    let updates = hae_config::state_dir()
        .and_then(|state| hae_host::update::Updates::here(&state, check_updates));
    // T140-002: a desktop app an update left behind comes first.
    let behind = match &updates {
        Some(u) => (u.app_behind().await).map(|app| crate::update_cmd::left_behind(u, &app)),
        None => None,
    };
    rows.push(SetupCheck {
        level: if behind.is_some() { Warn } else { Ok },
        what: "update".into(),
        fix: behind.is_some().then(|| "run hae update".to_owned()),
        detail: behind.unwrap_or_else(|| {
            updates.map_or_else(
                || "this build does not check (built from source)".to_owned(),
                |u| u.doctor(),
            )
        }),
    });

    let mut failed = 0;
    for SetupCheck {
        level,
        what,
        detail,
        fix,
    } in &rows
    {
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
    let count = |l: SetupCheckLevel| rows.iter().filter(|c| c.level == l).count();
    println!("{} ok, {} warn, {failed} fail", count(Ok), count(Warn));
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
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
