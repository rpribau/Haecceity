//! `hae forge login <host> [--pat-env VAR] [--no-browser] | logout <host> | status [--json] |
//! check <host> [--repo <owner>/<name>] [--json]` (docs/design/KNOWLEDGE-CORE-2.md §10.1, §9.2,
//! §3.5; Gitea: docs/design/V0.3.1.md §3.6, `check` §3.7 item 5):
//! dispatched after the config is loaded and before the API key. A token is never printed: the
//! device flow's (GitHub) or the PKCE sign-in's (Gitea) token goes to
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
    /// needs `forge.<host>.client_id`), a Gitea's sign-in in the browser
    /// (`forge.<host>.kind = "gitea"` and the client id of the "Haecceity" application its admin
    /// registered), or check a personal access token kept in an environment variable.
    Login {
        /// `github.com`, a GitHub Enterprise Server host with `forge.<host>.kind = "github"`, or
        /// a Gitea with `forge.<host>.kind = "gitea"` (with its port when it has one).
        host: String,
        /// Use the personal access token in this environment variable instead of the sign-in
        /// (it is not stored: set `forge.<host>.token_env` to the same name).
        #[arg(long, value_name = "VAR")]
        pat_env: Option<String>,
        /// Gitea: do not open a browser; open the printed address anywhere and paste the address
        /// the browser ends on.
        #[arg(long)]
        no_browser: bool,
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
    /// Say what is wrong with a forge host, one line per check (`ok`, `warn`, `fail`): its config
    /// entry and the layer each key came from, its addresses, TLS with the roots in effect, a
    /// Gitea's version, the sign-in, and with `--repo` your role there and `git ls-remote` over
    /// HTTPS. Exits 1 on any `fail`. Never prints a token, a key or a certificate.
    Check {
        /// The host as in `forge."<host>"` (with its port when it has one).
        host: String,
        /// `<owner>/<name>`: also your role on this repository and whether git reaches it.
        #[arg(long, value_name = "OWNER/NAME")]
        repo: Option<String>,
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
            no_browser,
            json,
        } => {
            let host = host.to_ascii_lowercase();
            match loaded.config.forge.get(&host).filter(|c| is_gitea(c)) {
                Some(config) => {
                    gitea_login(config, &data_dir, &host, pat_env, no_browser, json).await
                }
                None => login(loaded, &data_dir, &host, pat_env, json).await,
            }
        }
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
        ForgeCommand::Check { host, repo, json } => {
            let host = host.to_ascii_lowercase();
            let rows = check(loaded, &data_dir, &host, repo.as_deref()).await;
            let failed = rows.iter().any(|r| r.level == "fail");
            if json {
                let rows: Vec<Value> = (rows.iter())
                    .map(|r| json!({"check": r.check, "level": r.level, "detail": r.detail}))
                    .collect();
                println!("{}", json!({"host": host, "checks": rows}));
            } else {
                for r in &rows {
                    println!("{:<4}  {}: {}", r.level, r.check, r.detail);
                }
            }
            Ok(if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            })
        }
    }
}

/// One line of `hae forge check`.
struct Row {
    check: &'static str,
    level: &'static str,
    detail: String,
}

fn row(check: &'static str, level: &'static str, detail: impl Into<String>) -> Row {
    Row {
        check,
        level,
        detail: detail.into(),
    }
}

/// The layer of the person's config that sets `forge."<host>".<key>` (R4: a project layer never
/// can), the last one winning: its file as `display_path` shows it, or `HAE_CONFIG_CONTENT`.
fn layer_of(loaded: &LoadedConfig, host: &str, key: &str) -> Option<String> {
    use hae_config::ConfigOrigin;
    loaded.layers.iter().rev().find_map(|layer| {
        let (text, name) = match (&layer.origin, &layer.path) {
            (ConfigOrigin::Project, _) => return None,
            (ConfigOrigin::EnvContent, _) => (
                std::env::var("HAE_CONFIG_CONTENT").ok()?,
                "HAE_CONFIG_CONTENT".to_owned(),
            ),
            (_, Some(path)) => (
                std::fs::read_to_string(path).ok()?,
                hae_config::display_path(path, &loaded.project_root),
            ),
            (_, None) => return None,
        };
        let value = hae_config::parse_jsonc(&text, Path::new(&name)).ok()?;
        let forge = value.get("forge")?.as_object()?;
        forge
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case(host) && v.get(key).is_some())
            .then_some(name)
    })
}

/// The rows of `hae forge check <host>` (§3.7 item 5). Requests go only to `host`, through the
/// host rule's client; `git ls-remote` runs as the team clone's git does (fixed flags, the
/// ticketed askpass, the host's `ca_file`).
async fn check(loaded: &LoadedConfig, data_dir: &Path, host: &str, repo: Option<&str>) -> Vec<Row> {
    let mut rows = Vec::new();
    let shown_host = visible(host);
    let config = loaded.config.forge.get(host);
    let kind = match config.and_then(|c| c.kind.as_deref()) {
        Some(k) => k.to_ascii_lowercase(),
        None if host == "github.com" => "github".to_owned(),
        None => String::new(),
    };
    let gitea = kind == "gitea";
    match config {
        None if kind.is_empty() => rows.push(row(
            "config",
            "fail",
            format!(
                "{shown_host} is not in your forges; add your own Gitea in the web page (hae serve \
                 --open): Settings › Team and forges › Add your own Gitea"
            ),
        )),
        _ if !matches!(kind.as_str(), "gitea" | "github") => rows.push(row(
            "config",
            "fail",
            format!(
                "{shown_host} is set as {}: Haecceity has no adapter for it (gitea or github)",
                visible(&kind)
            ),
        )),
        _ => {
            let how = match config {
                Some(c) if c.token_env.is_some() => format!(
                    "token from ${}",
                    visible(c.token_env.as_deref().unwrap_or_default())
                ),
                Some(c) if c.client_id.is_some() => "client id set".to_owned(),
                _ if host == "github.com" => "Haecceity's own app".to_owned(),
                _ => String::new(),
            };
            if how.is_empty() {
                rows.push(row(
                    "config",
                    "warn",
                    format!(
                        "kind {kind}, but neither client_id nor token_env is set: hae forge login \
                         {shown_host} cannot sign in"
                    ),
                ));
            } else {
                rows.push(row("config", "ok", format!("kind {kind}, {how}")));
            }
        }
    }
    let allow_private = config.is_some_and(|c| c.allow_private);
    let from = |key| {
        layer_of(loaded, host, key).map_or(String::new(), |l| format!(" (from {})", visible(&l)))
    };
    rows.push(match (allow_private, gitea) {
        (false, _) => row("allow_private", "ok", "not set: public addresses only"),
        (true, true) => row(
            "allow_private",
            "ok",
            format!("set{}", from("allow_private")),
        ),
        (true, false) => row(
            "allow_private",
            "warn",
            format!(
                "set{} but has no effect: it is honoured for kind \"gitea\" only",
                from("allow_private")
            ),
        ),
    });
    let rule = match hae_forge::host::rule(host, config) {
        Ok(rule) => {
            match config.and_then(|c| c.ca_file.as_deref()) {
                None => rows.push(row("ca_file", "ok", "not set: the system's roots only")),
                Some(path) => {
                    let detail = format!("{}{}", visible(path), from("ca_file"));
                    rows.push(if others_may_write(Path::new(path)) {
                        row(
                            "ca_file",
                            "warn",
                            format!(
                                "{detail}: other users can write this file, and whoever writes it \
                                 decides which servers are trusted as {shown_host}; chmod 644 it"
                            ),
                        )
                    } else {
                        row("ca_file", "ok", detail)
                    });
                }
            }
            rule
        }
        Err(e) => {
            rows.push(row("ca_file", "fail", shown(&e)));
            return rows;
        }
    };

    match hae_forge::host::addresses(&rule).await {
        Ok(ips) => rows.push(row("addresses", "ok", ips.join(", "))),
        Err(ForgeError::Offline) => {
            rows.push(row(
                "addresses",
                "fail",
                format!("{shown_host} does not resolve"),
            ));
            return rows;
        }
        Err(e) => {
            rows.push(row("addresses", "fail", shown(&e)));
            return rows;
        }
    }
    match hae_forge::host::reach(&rule, "/api/v1/version").await {
        Ok(_) => rows.push(row(
            "tls",
            "ok",
            match rule.policy.roots_pem.is_empty() {
                true => "the certificate is trusted by the system's roots",
                false => "the certificate is trusted (the system's roots and ca_file)",
            },
        )),
        Err(ForgeError::Offline) => {
            rows.push(row("tls", "fail", format!("{shown_host} does not answer")));
            return rows;
        }
        Err(e) => {
            rows.push(row("tls", "fail", shown(&e)));
            return rows;
        }
    }
    let base = format!("https://{host}");

    let signed_in =
        auth::pat(config).is_some() || auth::load(data_dir, host).is_some_and(|t| !t.refused);
    let token = match (gitea, signed_in) {
        (true, true) => hae_forge::gitea::Gitea::new(host, None)
            .with_rule(rule.clone())
            .with_store(
                Some(data_dir),
                None,
                config.and_then(|c| c.client_id.clone()),
            )
            .with_token(auth::pat(config))
            .current_token()
            .await
            .ok()
            .flatten(),
        _ => None,
    };
    if gitea {
        let mut version = auth::gitea_version(&base, &rule, None).await;
        if matches!(version, Ok(None))
            && let Some(token) = &token
        {
            version = auth::gitea_version(&base, &rule, Some(token)).await;
        }
        // The forge's own text: one escaped line, cut.
        let said = |v: &str| visible(&v.chars().take(64).collect::<String>());
        rows.push(match version {
            Ok(Some(v)) if v.contains("+gitea-") => row(
                "version",
                "warn",
                format!(
                    "a Forgejo ({}): untested, and refused for the browser sign-in (its OAuth tokens \
                     reach the whole account); use a scoped personal access token \
                     (hae forge login {shown_host} --pat-env VAR)",
                    said(&v)
                ),
            ),
            Ok(Some(v)) => match auth::gitea_refusal(&v) {
                Some(why) => row("version", "warn", why),
                None => row("version", "ok", format!("Gitea {}", said(&v))),
            },
            Ok(None) => row(
                "version",
                "warn",
                "this Gitea shows its version to a signed-in person only: sign in first",
            ),
            Err(e) => row("version", "fail", shown(&e)),
        });
    }

    if !signed_in {
        rows.push(row(
            "sign-in",
            "warn",
            format!("not signed in: hae forge login {shown_host}"),
        ));
        return rows;
    }
    let forge = match hae_forge::adapter(host, config, Some(data_dir)) {
        Ok(forge) => forge,
        Err(e) => {
            rows.push(row("sign-in", "fail", shown(&e)));
            return rows;
        }
    };
    let login = match forge.whoami().await {
        Ok(account) => {
            rows.push(row(
                "sign-in",
                "ok",
                format!("signed in as {}", visible(&account.login)),
            ));
            account.login
        }
        Err(ForgeError::NeedsLogin) => {
            rows.push(row(
                "sign-in",
                "fail",
                format!("the forge refused the token: hae forge login {shown_host}"),
            ));
            return rows;
        }
        Err(e) => {
            rows.push(row("sign-in", "fail", shown(&e)));
            return rows;
        }
    };

    let Some(repo) = repo else {
        return rows;
    };
    let slug = match repo.split_once('/') {
        Some((owner, name)) if !owner.is_empty() && !name.is_empty() && !name.contains('/') => {
            hae_forge::RepoSlug {
                host: host.to_owned(),
                owner: owner.to_owned(),
                name: name.trim_end_matches(".git").to_owned(),
            }
        }
        _ => {
            rows.push(row("role", "fail", "--repo takes <owner>/<name>"));
            return rows;
        }
    };
    let full = visible(&format!("{}/{}", slug.owner, slug.name));
    rows.push(match forge.role(&slug, &login).await {
        Ok(hae_forge::ForgeRole::None) => row(
            "role",
            "fail",
            format!("{} has no access to {full}", visible(&login)),
        ),
        Ok(role) => row(
            "role",
            "ok",
            format!(
                "{} is {} on {full}",
                visible(&login),
                format!("{role:?}").to_ascii_lowercase()
            ),
        ),
        Err(e) => row("role", "fail", shown(&e)),
    });
    let remote = format!("{base}/{}/{}.git", slug.owner, slug.name);
    crate::team_askpass(&remote, &loaded.config);
    let git = hae_team::repo::Git::LsRemote { remote };
    let ran = tokio::task::spawn_blocking({
        let dir = data_dir.to_path_buf();
        move || hae_team::repo::run(Some(&dir), &git, hae_team::repo::SYNC_BUDGET_SECS)
    })
    .await;
    rows.push(match ran {
        Ok(Ok(_)) => row(
            "git",
            "ok",
            format!("git ls-remote reaches {full} over HTTPS with the same sign-in"),
        ),
        Ok(Err(e)) => row("git", "fail", e.to_string()),
        Err(_) => row("git", "fail", "git ls-remote did not finish"),
    });
    rows
}

/// A file (or the folder holding it) that users other than its owner may write (\[A8\]).
fn others_may_write(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let loose =
            |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o022 != 0);
        loose(path)
            || path.parent().is_some_and(|d| {
                // A sticky folder (/tmp) lets nobody replace another's file.
                std::fs::metadata(d).is_ok_and(|m| {
                    let mode = m.permissions().mode();
                    mode & 0o022 != 0 && mode & 0o1000 == 0
                })
            })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

fn shown(e: &ForgeError) -> String {
    match e {
        ForgeError::NeedsLogin => "the forge refused the token (needs sign-in)".to_owned(),
        other => other.to_string(),
    }
}

fn is_gitea(config: &hae_config::ForgeConfig) -> bool {
    config
        .kind
        .as_deref()
        .is_some_and(|k| k.eq_ignore_ascii_case("gitea"))
}

/// A line typed on stdin: the address a browser on another machine ended on. A plain thread,
/// not `spawn_blocking`: a read still waiting when the browser finished must not hold the
/// process open at exit (as `hae mcp login`).
fn paste_line() -> auth::Paste {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = std::io::stdin()
            .read_line(&mut line)
            .ok()
            .filter(|n| *n > 0);
        let _ = tx.send(read.map(|_| line));
    });
    Box::pin(async move { rx.await.ok().flatten() })
}

/// `hae forge login <host>` for `kind: "gitea"`: a personal access token checked once, or the
/// authorization code with PKCE on a loopback listener (GT3).
async fn gitea_login(
    config: &hae_config::ForgeConfig,
    data_dir: &Path,
    host: &str,
    pat_env: Option<String>,
    no_browser: bool,
    json: bool,
) -> Result<ExitCode> {
    let fail = |e: ForgeError| anyhow::anyhow!("{}: {}", visible(host), shown(&e));
    let rule = hae_forge::host::rule(host, Some(config)).map_err(fail)?;
    let test = hae_forge::test_url();
    let gitea = |token: Option<String>| {
        hae_forge::gitea::Gitea::new(host, test.as_ref().map(|t| format!("{t}/api/v1")))
            .with_rule(rule.clone())
            .with_token(token)
    };

    if let Some(var) = pat_env {
        let token = std::env::var(&var)
            .ok()
            .filter(|t| !t.trim().is_empty())
            .with_context(|| format!("the environment variable {} is not set", visible(&var)))?;
        let account = gitea(Some(token)).whoami().await.map_err(fail)?;
        if json {
            println!(
                "{}",
                json!({"host": host, "login": account.login, "source": "env", "token_env": var})
            );
        } else {
            println!(
                "{}: the token in ${} signs in as {}. It is not stored; set forge.\"{}\".token_env = \"{}\" \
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

    let Some(client_id) = config.client_id.clone().filter(|c| !c.trim().is_empty()) else {
        bail!(
            "{host} has no sign-in app yet. An admin of that Gitea registers one once: Site \
             administration › Applications, name \"Haecceity\", redirect URI \
             http://127.0.0.1/callback, \"Confidential client\" off; then its client id goes in the \
             web page (hae serve --open): Settings › Team and forges › {host} › Its sign-in app. Or \
             sign in with a personal access token: hae forge login {host} --pat-env VAR",
            host = visible(host)
        );
    };
    let login = auth::PkceLogin {
        base: test.clone().unwrap_or_else(|| format!("https://{host}")),
        client_id,
        rule: rule.clone(),
        timeout: auth::LOGIN_TIMEOUT,
    };
    let shown_host = visible(host);
    let token = auth::gitea_login(
        &login,
        move |address: &str| {
            let opened = !no_browser && hae_core::mcp_auth::open_browser(address);
            let how = if opened {
                "Your browser opens"
            } else {
                "Open this address in a browser"
            };
            eprintln!(
                "hae forge: signing in to {shown_host}. {how}:\n\n  {}\n",
                visible(address)
            );
            eprintln!(
                "When the browser cannot reach this machine, paste the address it ends on here and \
                 press Enter."
            );
        },
        Some(paste_line()),
    )
    .await
    .map_err(fail)?;
    let account = gitea(Some(token.access_token.clone()))
        .whoami()
        .await
        .map_err(fail)?;
    let stored = auth::stored(host, &account.login, token, auth_now());
    auth::save_signed_in(data_dir, &stored)
        .await
        .map_err(|e| anyhow::anyhow!(shown(&e)))?;
    if json {
        println!(
            "{}",
            json!({"host": host, "login": account.login, "source": "pkce", "expires_at": stored.expires_at})
        );
    } else {
        let (host, who) = (visible(host), visible(&account.login));
        println!("signed in to {host} as {who}");
        println!(
            "This sign-in can read and write every repository {who} can on {host} (Gitea has no \
             narrower permission that can push). To limit it, use a token of a dedicated account: \
             docs/TEAM.md."
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn auth_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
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
    // `adapter`'s kind rules; the sign-in itself uses no stored token and no cache.
    match hae_forge::adapter(host, Some(&plain), None) {
        Err(ForgeError::Unsupported) => bail!(
            "{host} is not a forge Haecceity can sign in to yet: add your own Gitea in the web \
             page (hae serve --open): Settings › Team and forges › Add your own Gitea (hae forge \
             check {host} says what else it needs); for GitHub Enterprise Server \
             set forge.\"{host}\".kind = \"github\" in your settings file",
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
            "{host} has no sign-in app, so this sign-in cannot start; sign in with a personal \
             access token instead: \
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
    let stored = auth::stored(host, &account.login, token, auth_now());
    auth::save_signed_in(data_dir, &stored)
        .await
        .map_err(|e| anyhow::anyhow!(shown(&e)))?;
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
    // What the config says of a host: its kind, the opt-in, a root, and whether a proxy checks
    // its address instead of Haecceity (GT0 [A6]).
    let about = |host: &str| {
        let config = loaded.config.forge.get(host);
        let allow_private = config.is_some_and(|c| c.allow_private);
        let kind = match config.and_then(|c| c.kind.as_deref()) {
            Some(kind) => kind.to_ascii_lowercase(),
            None if host == "github.com" => "github".to_owned(),
            None => "unknown".to_owned(),
        };
        json!({
            "kind": kind,
            "allow_private": allow_private,
            "ca_file": config.is_some_and(|c| c.ca_file.is_some()),
            "through_proxy": !allow_private && hae_forge::host::proxy_mode(),
        })
    };
    let with = |mut row: Value, host: &str| {
        if let (Some(row), Value::Object(more)) = (row.as_object_mut(), about(host)) {
            row.extend(more);
        }
        row
    };
    for host in &hosts {
        for t in auth::load_all(data_dir, host) {
            let source = match loaded
                .config
                .forge
                .get(host.as_str())
                .filter(|c| is_gitea(c))
            {
                Some(_) => "pkce",
                None => "device",
            };
            rows.push(with(
                json!({
                    "host": t.host,
                    "login": t.login,
                    "source": source,
                    "expires_at": t.expires_at,
                    "needs_sign_in": t.refused,
                }),
                host,
            ));
        }
    }
    for (host, config) in &loaded.config.forge {
        if let Some(var) = &config.token_env {
            rows.push(with(
                json!({
                    "host": host,
                    "login": null,
                    "source": "env",
                    "token_env": var,
                    "set": std::env::var(var).is_ok_and(|v| !v.trim().is_empty()),
                }),
                host,
            ));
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
        let detail = details(r, auth_now());
        if r["source"] == "env" {
            let set = if r["set"] == true { "set" } else { "not set" };
            println!(
                "{host}  token from ${} ({set}){detail}",
                visible(r["token_env"].as_str().unwrap_or(""))
            );
        } else {
            let state = if r["needs_sign_in"] == true {
                format!(
                    "  needs sign-in (web page: Settings › Team and forges › {host}, or hae forge login {host})"
                )
            } else {
                String::new()
            };
            println!(
                "{host}  {}{detail}{state}",
                visible(r["login"].as_str().unwrap_or(""))
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The text of a status row beyond host and login: for a Gitea its kind, how it signs in, the
/// opt-in, a root and the expiry (a GitHub row reads as in 0.3.0); for every host, a proxy that
/// checks the address instead of Haecceity.
fn details(r: &Value, now: u64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if r["kind"] == "gitea" {
        parts.push("gitea".to_owned());
        parts.push(match r["source"].as_str() {
            Some("env") => "token from a variable".to_owned(),
            _ => "sign-in".to_owned(),
        });
        if r["allow_private"] == true {
            parts.push("allow_private".to_owned());
        }
        if r["ca_file"] == true {
            parts.push("ca_file set".to_owned());
        }
        if let Some(at) = r["expires_at"].as_u64() {
            parts.push(match at.checked_sub(now).filter(|s| *s > 0) {
                Some(left) if left >= 3600 => format!("expires in {} h", left / 3600),
                Some(left) => format!("expires in {} min", left.div_ceil(60)),
                None => "expired (refreshed on next use)".to_owned(),
            });
        }
    }
    let mut text = if parts.is_empty() {
        String::new()
    } else {
        format!("  ({})", parts.join(", "))
    };
    if r["through_proxy"] == true {
        text.push_str("  through your proxy: the address is the proxy's to check");
    }
    text
}
