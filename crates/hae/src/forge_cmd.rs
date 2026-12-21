//! `hae forge login <host> [--pat-env VAR] | logout <host> | status [--json]` (docs/design/
//! KNOWLEDGE-CORE-2.md §10.1, §9.2, §3.5): dispatched after the config is loaded and before the
//! API key. A token is never printed: the device flow's token goes to
//! `<data_dir>/forge-auth/<host>/<login>.json` (0600); a personal access token stays in its
//! environment variable and is only checked against `GET /user`. The subcommand stays hidden in
//! `main.rs` until TK6 shows it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use hae_config::LoadedConfig;
use hae_forge::auth;
use hae_forge::{Forge, ForgeError};
use hae_protocol::visible;
use serde_json::{Value, json};

#[derive(Subcommand)]
pub enum ForgeCommand {
    /// Sign in to a forge: GitHub's device flow (Haecceity's own app on github.com; another host
    /// needs `forge.<host>.client_id`), or check a
    /// personal access token kept in an environment variable.
    Login {
        /// `github.com`, or a GitHub Enterprise Server host with `forge.<host>.kind = "github"`.
        host: String,
        /// Use the personal access token in this environment variable instead of the device
        /// flow (it is not stored: set `forge.<host>.token_env` to the same name).
        #[arg(long, value_name = "VAR")]
        pat_env: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Forget the stored sign-in of a forge and its cached answers.
    Logout { host: String },
    /// The forges you are signed in to (never a token).
    Status {
        #[arg(long)]
        json: bool,
    },
}

pub async fn run(command: ForgeCommand, loaded: &LoadedConfig) -> Result<ExitCode> {
    let data_dir = hae_config::data_dir()
        .context("cannot determine the data directory (set XDG_DATA_HOME or HOME)")?;
    match command {
        ForgeCommand::Login {
            host,
            pat_env,
            json,
        } => login(loaded, &data_dir, &host.to_ascii_lowercase(), pat_env, json).await,
        ForgeCommand::Logout { host } => {
            let host = host.to_ascii_lowercase();
            let n = auth::logout(&data_dir, &host)
                .with_context(|| format!("cannot remove the sign-in of {}", visible(&host)))?;
            match n {
                0 => println!("not signed in to {}", visible(&host)),
                _ => println!("signed out of {}", visible(&host)),
            }
            Ok(ExitCode::SUCCESS)
        }
        ForgeCommand::Status { json } => status(loaded, &data_dir, json),
    }
}

fn shown(e: &ForgeError) -> String {
    match e {
        ForgeError::NeedsLogin => "the forge refused the token (needs sign-in)".to_owned(),
        other => other.to_string(),
    }
}

async fn login(
    loaded: &LoadedConfig,
    data_dir: &Path,
    host: &str,
    pat_env: Option<String>,
    json: bool,
) -> Result<ExitCode> {
    let config = loaded.config.forge.get(host);
    // The config's own `token_env` stays out of the way: this command checks what it is given.
    let plain = hae_config::ForgeConfig {
        token_env: None,
        ..config.cloned().unwrap_or_default()
    };
    // `adapter`'s kind rules (GitHub only so far); the sign-in itself uses no stored token and
    // no cache.
    match hae_forge::adapter(host, Some(&plain), None) {
        Err(ForgeError::Unsupported) => bail!(
            "{host} is not a forge Haecceity can sign in to yet (GitHub only; for GitHub Enterprise \
             Server set forge.{host}.kind = \"github\")",
            host = visible(host)
        ),
        other => drop(other.map_err(|e| anyhow::anyhow!(shown(&e)))?),
    }
    let test = hae_forge::test_url();
    let github = |token: Option<String>| {
        hae_forge::github::GitHub::new(host, test.clone()).with_token(token)
    };

    if let Some(var) = pat_env {
        let token = std::env::var(&var)
            .ok()
            .filter(|t| !t.trim().is_empty())
            .with_context(|| format!("the environment variable {} is not set", visible(&var)))?;
        let account = github(Some(token))
            .whoami()
            .await
            .map_err(|e| anyhow::anyhow!("{}: {}", visible(host), shown(&e)))?;
        if json {
            println!(
                "{}",
                json!({"host": host, "login": account.login, "source": "env", "token_env": var})
            );
        } else {
            println!(
                "{}: the token in ${} signs in as {}. It is not stored; set forge.{}.token_env = \"{}\" \
                 in your own config so Haecceity uses it.",
                visible(host),
                visible(&var),
                visible(&account.login),
                visible(host),
                visible(&var)
            );
        }
        return Ok(ExitCode::SUCCESS);
    }

    let Some(client_id) = hae_forge::github::client_id(host, Some(&plain)) else {
        bail!(
            "no OAuth app is configured for {host} (forge.{host}.client_id), so the device flow \
             cannot start; sign in with a personal access token instead: \
             hae forge login {host} --pat-env VAR",
            host = visible(host)
        );
    };
    let oauth = test.clone().unwrap_or_else(|| auth::oauth_base(host));
    let code = auth::request_code(&oauth, &client_id, auth::GITHUB_SCOPES)
        .await
        .map_err(|e| anyhow::anyhow!("{}: {}", visible(host), shown(&e)))?;
    eprintln!(
        "Open {} and enter the code {} (it expires in {} minutes).",
        visible(&code.verification_uri),
        visible(&code.user_code),
        code.expires_in.min(auth::DEVICE_MAX_SECS) / 60
    );
    let token = auth::poll(&oauth, &client_id, &code)
        .await
        .map_err(|e| anyhow::anyhow!("{}: {}", visible(host), shown(&e)))?;
    let account = github(Some(token.access_token.clone()))
        .whoami()
        .await
        .map_err(|e| anyhow::anyhow!("{}: {}", visible(host), shown(&e)))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stored = auth::stored(host, &account.login, token, now);
    auth::save(data_dir, &stored).map_err(|e| anyhow::anyhow!(shown(&e)))?;
    if json {
        println!(
            "{}",
            json!({"host": host, "login": account.login, "source": "device", "expires_at": stored.expires_at})
        );
    } else {
        println!(
            "signed in to {} as {}",
            visible(host),
            visible(&account.login)
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// One row per stored sign-in and per configured `token_env`. No network, never a token.
fn status(loaded: &LoadedConfig, data_dir: &Path, json: bool) -> Result<ExitCode> {
    let mut rows: Vec<Value> = Vec::new();
    let dir: PathBuf = data_dir.join(auth::AUTH_DIR);
    let mut hosts: Vec<String> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                .filter(|h| auth::safe_name(h))
                .collect()
        })
        .unwrap_or_default();
    hosts.sort();
    for host in &hosts {
        for t in auth::load_all(data_dir, host) {
            rows.push(json!({
                "host": t.host,
                "login": t.login,
                "source": "device",
                "expires_at": t.expires_at,
                "needs_sign_in": t.refused,
            }));
        }
    }
    for (host, config) in &loaded.config.forge {
        if let Some(var) = &config.token_env {
            rows.push(json!({
                "host": host,
                "login": null,
                "source": "env",
                "token_env": var,
                "set": std::env::var(var).is_ok_and(|v| !v.trim().is_empty()),
            }));
        }
    }
    if json {
        println!("{}", json!({ "forges": rows }));
        return Ok(ExitCode::SUCCESS);
    }
    if rows.is_empty() {
        println!("not signed in to any forge (hae forge login github.com)");
    }
    for r in &rows {
        let host = visible(r["host"].as_str().unwrap_or(""));
        if r["source"] == "env" {
            let set = if r["set"] == true { "set" } else { "not set" };
            println!(
                "{host}  token from ${} ({set})",
                visible(r["token_env"].as_str().unwrap_or(""))
            );
        } else {
            let state = if r["needs_sign_in"] == true {
                format!("  needs sign-in (run hae forge login {host} again)")
            } else {
                String::new()
            };
            println!(
                "{host}  {}{state}",
                visible(r["login"].as_str().unwrap_or(""))
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}
