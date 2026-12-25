//! Probes of the user's Claude CLI and the environment a `claude` child gets (port of
//! `directsdk_setup.py`). Nothing here reads, copies or refreshes a credential: the CLI owns its
//! login. The only file touched in the login directory is a stale empty `.oauth_refresh.lock`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};

use super::catalog;
use super::relay::Upstream;

pub type Env = BTreeMap<String, String>;

/// Names an executable outside `PATH` (kept from the original, so the same export works).
pub const OVERRIDE_ENV: &str = "CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND";
pub const CONFIG_DIR_ENV: &str = "CLAUDE_SUBSCRIPTION_DIRECTSDK_CONFIG_DIR";
/// The upstream CONNECT proxy's `user:password`.
pub const PROXY_AUTH_ENV: &str = "CLAUDE_SUBSCRIPTION_DIRECTSDK_PROXY_AUTH";
pub const OAUTH_TOKEN_ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";
pub const INSTALL_COMMAND: &str = "curl -fsSL https://claude.ai/install.sh | bash";
pub const ANTHROPIC_UPSTREAM: &str = "https://api.anthropic.com";
/// Claude Code's name for its caller on every request: subscriptions meter `sdk-*` callers
/// about 2x faster (anthropics/claude-code#97074), so native runs under Haecceity's own name.
pub const ENTRYPOINT: &str = "hae";

const API_CREDENTIAL_ENV: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_FOUNDRY_API_KEY",
];
const SECRET_SOURCE_BOOTSTRAP_ENV: &[&str] = &["OP_SERVICE_ACCOUNT_TOKEN", "BWS_ACCESS_TOKEN"];
const BACKEND_OVERRIDES: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_FOUNDRY_API_KEY",
];
const BACKEND_SWITCHES: &[&str] = &[
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];
/// Set on every child unless `claude_code_telemetry` is on (#331).
const QUIET_TRAFFIC: &[(&str, &str)] = &[
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("DISABLE_TELEMETRY", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
];
/// Either one stops the feature-flag fetch the account's own picker needs, and the usage fetch.
const FLAG_FETCH_BLOCKERS: &[&str] = &[
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "DISABLE_TELEMETRY",
];
/// Never wanted from a child: self-update, the feedback upload, native's own title request.
const ALWAYS_QUIET: &[(&str, &str)] = &[
    ("DISABLE_AUTOUPDATER", "1"),
    ("DISABLE_FEEDBACK_COMMAND", "1"),
    ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "1"),
];
const MIN_CLAUDE_VERSION: (u32, u32, u32) = (2, 1, 280);
const HOME_PREFIXES: &[&str] = &[
    ".local/bin",
    ".claude/local",
    "bin",
    ".npm-global/bin",
    ".bun/bin",
    ".volta/bin",
    ".local/share/mise/command-wrappers/bin",
    ".local/share/mise/shims",
    ".asdf/shims",
    ".nix-profile/bin",
];
const SYSTEM_PREFIXES: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];
const REFRESH_LOCK_STALE: Duration = Duration::from_secs(60);
const OFF: &[&str] = &["", "0", "false", "no", "off"];

// ---------------------------------------------------------------------------------------------
// Settings (`providers.claude-subscription.settings`)
// ---------------------------------------------------------------------------------------------

/// The provider's settings, read as loosely as the original reads its plugin settings.
#[derive(Debug, Clone, Default)]
pub struct Settings(pub Map<String, Value>);

impl Settings {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// A string setting, trimmed; `""` when unset.
    pub fn text(&self, key: &str) -> String {
        self.get(key)
            .and_then(Value::as_str)
            .map_or(String::new(), |s| s.trim().to_owned())
    }

    pub fn flag(&self, key: &str) -> bool {
        match self.get(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_i64().is_some_and(|n| n != 0),
            Some(Value::String(s)) => {
                matches!(
                    s.trim().to_lowercase().as_str(),
                    "true" | "1" | "yes" | "on"
                )
            }
            _ => false,
        }
    }

    /// `max_concurrent`: a whole number of at least 1, else 4 (warned once per value).
    pub fn max_concurrent(&self) -> usize {
        static WARNED: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let value = match self.get("max_concurrent") {
            None => return 4,
            Some(Value::Number(n)) => n.as_u64(),
            Some(Value::String(s)) => s.trim().parse().ok(),
            Some(_) => None,
        };
        match value {
            Some(n) if n >= 1 => n as usize,
            _ => {
                let shown = self
                    .get("max_concurrent")
                    .map(Value::to_string)
                    .unwrap_or_default();
                let mut warned = WARNED.lock().unwrap_or_else(|e| e.into_inner());
                if !warned.contains(&shown) {
                    tracing::warn!(
                        "claude-subscription: max_concurrent must be a whole number of at least 1 (got {shown}); using 4"
                    );
                    warned.push(shown);
                }
                4
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The CLI
// ---------------------------------------------------------------------------------------------

fn install_step() -> String {
    format!("Install Claude Code with `{INSTALL_COMMAND}`, then try again.")
}

/// Why no Claude Code resolves.
pub fn missing_hint(env: &Env) -> String {
    let pinned = env.get(OVERRIDE_ENV).map_or("", |s| s.trim());
    if !pinned.is_empty() {
        return format!(
            "{OVERRIDE_ENV} points at {pinned}, which isn't there. Claude Code is not installed where \
             Haecceity runs either: remove it from Haecceity's environment (or point it at the new path), \
             or install Claude Code with `{INSTALL_COMMAND}`, then try again."
        );
    }
    let step = install_step();
    format!(
        "Claude Code is not installed where Haecceity runs. {} (if it is installed somewhere else, \
         set {OVERRIDE_ENV} to its full path).",
        step.trim_end_matches('.')
    )
}

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

fn which(name: &str, path: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| executable(candidate))
}

fn home(env: &Env) -> Option<PathBuf> {
    env.get("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
}

fn install_prefixes(env: &Env) -> Vec<PathBuf> {
    // A relative HOME would resolve against the cwd and could run a binary planted there.
    let mut out: Vec<PathBuf> = home(env)
        .map(|h| HOME_PREFIXES.iter().map(|p| h.join(p)).collect())
        .unwrap_or_default();
    out.extend(SYSTEM_PREFIXES.iter().map(PathBuf::from));
    out
}

/// Run `argv` with `env` and `input` on stdin, killing it after `timeout`; its stdout.
pub fn run_sync(argv: &[PathBuf], args: &[&str], env: &Env, timeout: Duration) -> Option<String> {
    use std::io::Read;
    let mut child = hae_config::child::std_command(argv.first()?)
        .args(&argv[1..])
        .args(args)
        .env_clear()
        .envs(env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.read_to_string(&mut out);
        out
    });
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

type VersionKey = (PathBuf, Option<SystemTime>, u64);
type Version = Option<(u32, u32, u32)>;

/// `(major, minor, patch)` from `<exe> --version`, cached per binary (path, mtime, size).
fn cli_version(exe: &Path, env: &Env) -> Option<(u32, u32, u32)> {
    static CACHE: OnceLock<Mutex<HashMap<VersionKey, Version>>> = OnceLock::new();
    let meta = exe.metadata().ok()?;
    let key = (
        exe.canonicalize().unwrap_or_else(|_| exe.to_owned()),
        meta.modified().ok(),
        meta.len(),
    );
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(v) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return *v;
    }
    // Not cached on failure: a transient one is asked again next time.
    let out = run_sync(
        &[exe.to_owned()],
        &["--version"],
        env,
        Duration::from_secs(5),
    )?;
    let version = out.split_whitespace().find_map(|word| {
        let mut parts = word.split('.').map(|p| p.parse::<u32>().ok());
        match (parts.next(), parts.next(), parts.next()) {
            (Some(Some(a)), Some(Some(b)), Some(Some(c))) => Some((a, b, c)),
            _ => None,
        }
    });
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, version);
    version
}

fn resolve_command(head: &str, env: &Env) -> Option<PathBuf> {
    let path = env.get("PATH").map_or("/usr/bin:/bin", String::as_str);
    let head_path = Path::new(head);
    let mut exe = if head_path.is_absolute() {
        executable(head_path).then(|| head_path.to_owned())
    } else {
        which(head, path)
    };
    // Only the default bare name is second-guessed: an older CLI drops the tool payload (#380).
    if head == "claude"
        && let Some(found) = exe.clone()
        && cli_version(&found, env).is_some_and(|v| v < MIN_CLAUDE_VERSION)
    {
        for prefix in install_prefixes(env) {
            let candidate = prefix.join(head);
            if executable(&candidate)
                && candidate != found
                && cli_version(&candidate, env).is_some_and(|v| v >= MIN_CLAUDE_VERSION)
            {
                exe = Some(candidate);
                break;
            }
        }
    }
    if exe.is_none() && head == "claude" {
        exe = install_prefixes(env)
            .into_iter()
            .map(|p| p.join(head))
            .find(|c| executable(c));
    }
    exe
}

/// The Claude Code binary: `CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND` when it resolves, else
/// `claude` on `PATH`, else the usual install directories.
pub fn resolve(env: &Env) -> Option<PathBuf> {
    let pinned = env.get(OVERRIDE_ENV).map_or("", |s| s.trim());
    if pinned_only(env) {
        return Path::new(pinned)
            .is_absolute()
            .then(|| resolve_command(pinned, env))
            .flatten();
    }
    if !pinned.is_empty() {
        return resolve_command(pinned, env).or_else(|| resolve_command("claude", env));
    }
    resolve_command("claude", env)
}

/// The test guard (CS2): with `HAE_NO_REAL_CLAUDE` set, only an absolute
/// `CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND` (a fake) is ever started: no `PATH` lookup, no install
/// directory, no fallback from a pin that does not resolve. Every test harness sets it.
pub const NO_REAL_CLAUDE_ENV: &str = "HAE_NO_REAL_CLAUDE";

fn pinned_only(env: &Env) -> bool {
    env.get(NO_REAL_CLAUDE_ENV)
        .is_some_and(|v| !OFF.contains(&v.trim().to_lowercase().as_str()))
}

/// Whether `claude` resolves, without running anything (the picker's cheap check).
pub fn installed(env: &Env) -> bool {
    if pinned_only(env) {
        return resolve(env).is_some();
    }
    let pinned = env.get(OVERRIDE_ENV).map_or("", |s| s.trim());
    let path = env.get("PATH").map_or("/usr/bin:/bin", String::as_str);
    let exists = |head: &str| {
        let p = Path::new(head);
        if p.is_absolute() {
            executable(p)
        } else {
            which(head, path).is_some()
        }
    };
    (!pinned.is_empty() && exists(pinned))
        || exists("claude")
        || install_prefixes(env)
            .iter()
            .any(|p| executable(&p.join("claude")))
}

fn shell_quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c))
    {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    }
}

/// The exact `claude auth login` for one login: bare `claude` when `PATH` finds that binary.
pub fn sign_in_command(cli: &Path, config_dir: Option<&str>, env: &Env) -> String {
    let path = env.get("PATH").map_or("", String::as_str);
    let same =
        which("claude", path).is_some_and(|f| f.canonicalize().ok() == cli.canonicalize().ok());
    let word = if same {
        "claude".to_owned()
    } else {
        shell_quote(&cli.display().to_string())
    };
    let prefix = config_dir.map_or(String::new(), |d| {
        format!("CLAUDE_CONFIG_DIR={} ", shell_quote(d))
    });
    format!("{prefix}{word} auth login")
}

/// The next step when native found no login: one sign-in command, plus the macOS keychain case.
pub fn logged_out_message(cli: &Path, config_dir: Option<&str>, env: &Env) -> String {
    let mut message = format!(
        "Claude Code isn't signed in where Haecceity runs it. Sign in with `{}`, then send your message again.",
        sign_in_command(cli, config_dir, env)
    );
    if cfg!(target_os = "macos") {
        message.push_str(
            " If `claude auth status` already says you are signed in, the process Haecceity runs in can't \
             read your macOS login keychain: run `claude setup-token`, export the token it prints as \
             CLAUDE_CODE_OAUTH_TOKEN where Haecceity starts, and start Haecceity again.",
        );
    }
    message
}

// ---------------------------------------------------------------------------------------------
// The child's environment
// ---------------------------------------------------------------------------------------------

fn expand_dir(dir: &str, env: &Env) -> PathBuf {
    let raw = dir.trim();
    match (raw, home(env)) {
        ("~", Some(h)) => h,
        (r, Some(h)) if r.starts_with("~/") => h.join(&r[2..]),
        (r, _) => PathBuf::from(r),
    }
}

/// Claude Code's config dir for a child env.
pub fn config_dir(env: &Env) -> PathBuf {
    match env.get("CLAUDE_CONFIG_DIR") {
        Some(d) if !d.is_empty() => expand_dir(d, env),
        _ => home(env).unwrap_or_default().join(".claude"),
    }
}

/// Point `env` at the login in `dir`, leaving Claude Code's default unexported: with the
/// variable set, macOS looks for the Keychain login under a name derived from the directory.
fn select_config_dir(env: &mut Env, dir: &str) {
    env.remove("CLAUDE_CONFIG_DIR");
    let path = expand_dir(dir, env);
    let default = home(env).unwrap_or_default().join(".claude");
    if path != default {
        env.insert("CLAUDE_CONFIG_DIR".into(), path.display().to_string());
    }
}

/// `claude_config_dir` → `CLAUDE_SUBSCRIPTION_DIRECTSDK_CONFIG_DIR` → `CLAUDE_CONFIG_DIR`.
/// A nonempty setting also drops an inherited token, so the selected login is used.
pub fn apply_login(env: &mut Env, settings: &Settings) {
    let override_dir = env.remove(CONFIG_DIR_ENV);
    let setting = settings.text("claude_config_dir");
    let chosen = if !setting.is_empty() {
        Some(setting.clone())
    } else {
        override_dir.filter(|d| !d.trim().is_empty()).or_else(|| {
            env.get("CLAUDE_CONFIG_DIR")
                .cloned()
                .filter(|d| !d.is_empty())
        })
    };
    if let Some(dir) = chosen {
        select_config_dir(env, &dir);
    }
    if !setting.is_empty() {
        env.remove(OAUTH_TOKEN_ENV);
    }
}

/// Drop what Claude Code must not inherit: API keys (they would bill API usage instead of the
/// subscription) and secret-source bootstrap tokens.
pub fn drop_api_credentials(env: &mut Env) {
    for key in API_CREDENTIAL_ENV.iter().chain(SECRET_SOURCE_BOOTSTRAP_ENV) {
        env.remove(*key);
    }
}

/// Carry the login identity Claude Code's local check reads (#44): without `USER` a logged-in
/// CLI reports `loggedIn: false`.
pub fn apply_login_identity(env: &mut Env) {
    let name = env
        .get("USER")
        .cloned()
        .or_else(|| std::env::var("USER").ok())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            run_sync(
                &[PathBuf::from("/usr/bin/id")],
                &["-un"],
                &Env::new(),
                Duration::from_secs(2),
            )
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        });
    if let Some(name) = name {
        env.entry("USER".into()).or_insert_with(|| name.clone());
        env.entry("LOGNAME".into()).or_insert(name);
    }
}

/// Remove the empty `.oauth_refresh.lock` a Claude Code that exited mid-refresh left behind
/// (anthropics/claude-code#95236): only past its own 60 s stale window, and `rmdir` refuses
/// one with contents.
pub fn reap_orphaned_refresh_lock(env: &Env) {
    let lock = config_dir(env).join(".oauth_refresh.lock");
    let stale = lock
        .metadata()
        .ok()
        .filter(std::fs::Metadata::is_dir)
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > REFRESH_LOCK_STALE);
    if stale {
        let _ = std::fs::remove_dir(&lock);
    }
}

/// The setting (`providers.claude-subscription.settings.caller`) and its one-run override.
pub const CALLER_SETTING: &str = "caller";
pub const CALLER_ENV: &str = "HAE_CLAUDE_CALLER";
/// `claude-code-default` (the default): Haecceity sets no caller name and removes an inherited one,
/// so Claude Code uses its own for a `-p` run (`sdk-cli` in 2.1.332); on 2026-12-17 Anthropic
/// counted that against the plan. `hae`: native runs as `CLAUDE_CODE_ENTRYPOINT=hae`,
/// which Anthropic billed as a third-party app's extra usage. Nothing else: never another
/// product's name (CS2's boundary).
pub const CALLERS: [&str; 2] = [ENTRYPOINT, "claude-code-default"];
pub const DEFAULT_CALLER: &str = CALLERS[1];

/// The caller in force: `HAE_CLAUDE_CALLER` in `env`, else the setting, else
/// [`DEFAULT_CALLER`].
pub fn caller(env: &Env, settings: &Settings) -> Result<&'static str, String> {
    let (raw, from) = match env
        .get(CALLER_ENV)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
    {
        Some(v) => (Some(Value::String(v.to_owned())), CALLER_ENV.to_owned()),
        None => (
            settings.get(CALLER_SETTING).cloned(),
            format!("providers.claude-subscription.settings.{CALLER_SETTING}"),
        ),
    };
    let word = match &raw {
        None | Some(Value::Null) => return Ok(DEFAULT_CALLER),
        Some(Value::String(v)) => v.trim(),
        Some(_) => "",
    };
    CALLERS
        .iter()
        .find(|c| **c == word)
        .copied()
        .ok_or_else(|| {
            format!(
                "{from} must be `{}` or `{}` (got {}); refusing to start Claude Code",
                CALLERS[0],
                CALLERS[1],
                raw.map_or_else(String::new, |v| v.to_string())
            )
        })
}

/// The traffic flags every child gets; the caller name is the one value replaced (or, for
/// `claude-code-default`, removed). An invalid caller is refused by the turn before this runs;
/// a probe then gets `hae`.
pub fn apply_traffic_policy(env: &mut Env, settings: &Settings) {
    for (k, v) in ALWAYS_QUIET {
        env.insert((*k).into(), (*v).into());
    }
    if caller(env, settings) == Ok(CALLERS[1]) {
        env.remove("CLAUDE_CODE_ENTRYPOINT");
    } else {
        env.insert("CLAUDE_CODE_ENTRYPOINT".into(), ENTRYPOINT.into());
    }
    env.remove(CALLER_ENV);
    env.insert("CLAUDE_CODE_DISABLE_ARTIFACT".into(), "1".into());
    if !settings.flag("claude_code_telemetry") {
        for (k, v) in QUIET_TRAFFIC {
            env.insert((*k).into(), (*v).into());
        }
    }
}

/// An inherited auth or backend override (the request path refuses these).
pub fn conflicts(env: &Env) -> Vec<String> {
    let mut out: Vec<String> = ["ANTHROPIC_BASE_URL"]
        .iter()
        .filter(|k| env.get(**k).is_some_and(|v| !v.is_empty()))
        .map(|k| (*k).to_owned())
        .collect();
    out.extend(
        BACKEND_SWITCHES
            .iter()
            .filter(|k| {
                env.get(**k)
                    .is_some_and(|v| !OFF.contains(&v.to_lowercase().as_str()))
            })
            .map(|k| (*k).to_owned()),
    );
    out
}

fn first_party(env: &Env) -> bool {
    !BACKEND_OVERRIDES
        .iter()
        .any(|k| env.get(*k).is_some_and(|v| !v.is_empty()))
        && BACKEND_SWITCHES.iter().all(|k| {
            env.get(*k)
                .is_none_or(|v| OFF.contains(&v.trim().to_lowercase().as_str()))
        })
}

/// What a shell opened by a Claude Code or Agent SDK session exports to its children (CS2). The
/// original's child inherits a Hermes gateway's environment, which has none of these; Haecceity is
/// often started from such a shell, and Claude Code 2.1.332 reads them into every request:
/// `CLAUDE_AGENT_SDK_VERSION` / `CLAUDE_AGENT_SDK_CLIENT_APP` add `agent-sdk/…` / `client-app/…`
/// to the User-Agent, `CLAUDE_CODE_CONTAINER_ID` / `CLAUDE_CODE_REMOTE_SESSION_ID` add headers, and
/// `CLAUDECODE` / `CLAUDE_CODE_CHILD_SESSION` turn the child into a nested session.
/// Every `CLAUDE_AGENT_SDK_*` name goes too (`HOST_SESSION_PREFIX`).
pub const HOST_SESSION_ENV: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_SESSION_ORIGIN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_ARTIFACT",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS",
    "CLAUDE_CODE_CONTAINER_ID",
    "CLAUDE_CODE_REMOTE",
    "CLAUDE_CODE_REMOTE_SESSION_ID",
    "CLAUDE_CODE_ENTRYPOINT_ON_REQUESTS",
    "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST",
    "CLAUDE_CODE_HOST_AUTH_ENV_VAR",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_CODE_BRIDGE_OWNER_ACCOUNT_UUID",
    "CLAUDE_CODE_BRIDGE_OWNER_ORG_UUID",
    "CCR_SESSION_PROFILE",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
];
pub const HOST_SESSION_PREFIX: &str = "CLAUDE_AGENT_SDK_";

/// The base env of a probe or a turn: the process env without other providers' keys and without
/// a parent Claude Code session's markers ([`HOST_SESSION_ENV`]).
pub fn base_env(env: &Env, strip: &[String]) -> Env {
    let mut out = env.clone();
    for name in strip {
        if !hae_config::CLAUDE_LOGIN_ENV.contains(&name.as_str()) {
            out.remove(name);
        }
    }
    out.retain(|k, _| {
        !HOST_SESSION_ENV.contains(&k.as_str()) && !k.starts_with(HOST_SESSION_PREFIX)
    });
    out
}

/// A setup probe's env: credentials dropped, login applied, traffic quiet; `flag_fetch` lifts
/// the flags that block the feature-flag and usage fetches, unless the user exported them.
pub fn probe_env(env: &Env, settings: &Settings, flag_fetch: bool) -> Env {
    let mut child = env.clone();
    // Backend overrides are kept here: `first_party` reads them to keep the probe behind the relay.
    for key in SECRET_SOURCE_BOOTSTRAP_ENV {
        child.remove(*key);
    }
    apply_login(&mut child, settings);
    apply_login_identity(&mut child);
    reap_orphaned_refresh_lock(&child);
    apply_traffic_policy(&mut child, settings);
    if flag_fetch {
        for key in FLAG_FETCH_BLOCKERS {
            if !env.contains_key(*key) {
                child.remove(*key);
            }
        }
    }
    child
}

// ---------------------------------------------------------------------------------------------
// Upstream (organization gateway)
// ---------------------------------------------------------------------------------------------

fn loopback(host: &str) -> bool {
    host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

fn setting_text(settings: &Settings, key: &str) -> Result<String, String> {
    match settings.get(key) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.trim().to_owned()),
        Some(other) => Err(format!(
            "{key} must be a string (got {}); refusing to send the Claude login without the route \
             this provider configured",
            match other {
                Value::Bool(_) => "bool",
                Value::Number(_) => "number",
                Value::Array(_) => "list",
                _ => "object",
            }
        )),
    }
}

/// Where the relay sends the Claude login: Anthropic, or the configured gateway. Every setting
/// that is set must be valid, or the turn is refused: never a fallback to the direct route.
pub fn resolve_upstream(settings: &Settings, env: &Env) -> Result<Upstream, String> {
    let url_raw = setting_text(settings, "upstream_url")?;
    let proxy_raw = setting_text(settings, "upstream_proxy")?;
    let ca_raw = setting_text(settings, "upstream_ca_file")?;
    let opted_in = !(url_raw.is_empty() && proxy_raw.is_empty() && ca_raw.is_empty());
    let url = if url_raw.is_empty() {
        ANTHROPIC_UPSTREAM.to_owned()
    } else {
        let bad = || {
            "upstream_url must be an https:// URL (http:// only for a loopback host) with no \
             user:password@, ?query or #fragment; refusing to send the Claude login anywhere else"
                .to_owned()
        };
        let parsed = reqwest::Url::parse(&url_raw).map_err(|_| bad())?;
        let host = parsed.host_str().unwrap_or("");
        if host.is_empty()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || !(parsed.scheme() == "https" || (parsed.scheme() == "http" && loopback(host)))
        {
            return Err(bad());
        }
        url_raw.trim_end_matches('/').to_owned()
    };
    // HTTP/1.1 as the original's http.client (admission.py:865); reqwest would offer h2 by ALPN.
    let mut builder = reqwest::Client::builder()
        .http1_only()
        .connect_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .tcp_keepalive(Duration::from_secs(15));
    let mut child_env = Vec::new();
    if !proxy_raw.is_empty() {
        let bad = || {
            format!(
                "upstream_proxy must be http://host:port (an HTTP CONNECT proxy; put its user:password \
                 in {PROXY_AUTH_ENV} in Haecceity's environment)"
            )
        };
        let parsed = reqwest::Url::parse(&proxy_raw).map_err(|_| bad())?;
        if parsed.scheme() != "http"
            || parsed.host_str().is_none_or(str::is_empty)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || !matches!(parsed.path(), "" | "/")
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(bad());
        }
        let host = parsed.host_str().unwrap_or_default().to_owned();
        let port = parsed.port().unwrap_or(80);
        let mut proxy = reqwest::Proxy::all(format!("http://{host}:{port}")).map_err(|_| bad())?;
        let credentials = env.get(PROXY_AUTH_ENV).filter(|c| !c.is_empty());
        let auth = if let Some(c) = credentials {
            let (user, password) = c.split_once(':').unwrap_or((c, ""));
            proxy = proxy.basic_auth(user, password);
            format!("{}:{}@", url_escape(user), url_escape(password))
        } else {
            String::new()
        };
        builder = builder.no_proxy().proxy(proxy);
        for name in ["HTTPS_PROXY", "https_proxy"] {
            child_env.push((name.to_owned(), format!("http://{auth}{host}:{port}")));
        }
    }
    if !ca_raw.is_empty() {
        let path = expand_dir(&ca_raw, env);
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        };
        let certs = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|pem| reqwest::Certificate::from_pem_bundle(&pem).map_err(|e| e.to_string()))
            .and_then(|c| {
                if c.is_empty() {
                    Err("no PEM certificate in the file".to_owned())
                } else {
                    Ok(c)
                }
            })
            .map_err(|e| {
                format!(
                    "upstream_ca_file '{}' is not a readable PEM CA bundle ({e})",
                    path.display()
                )
            })?;
        builder = builder.tls_certs_merge(certs);
        child_env.push(("NODE_EXTRA_CA_CERTS".to_owned(), path.display().to_string()));
    }
    let client = crate::build_client(builder)?;
    if opted_in {
        static WARNED: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let key = format!("{url}|{proxy_raw}|{ca_raw}");
        let mut warned = WARNED.lock().unwrap_or_else(|e| e.into_inner());
        if !warned.contains(&key) {
            let host = reqwest::Url::parse(&url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            let proxy = if proxy_raw.is_empty() {
                String::new()
            } else {
                " through the configured CONNECT proxy".to_owned()
            };
            let ca = if ca_raw.is_empty() {
                ""
            } else {
                ", TLS inspected with the CA in upstream_ca_file"
            };
            tracing::warn!(
                "claude-subscription: the Claude login's bearer token goes to {host}{proxy}{ca} (upstream settings)"
            );
            warned.push(key);
        }
    }
    Ok(Upstream {
        url,
        client,
        opted_in,
        child_env,
    })
}

fn url_escape(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Route a child's own calls the way the relay goes (proxy and CA); only the relay stays direct.
pub fn egress_env(env: &mut Env, upstream: &Upstream) {
    if upstream.child_env.is_empty() {
        return;
    }
    let proxied = upstream.child_env.iter().any(|(k, _)| k == "HTTPS_PROXY");
    env.extend(upstream.child_env.iter().cloned());
    if proxied {
        for name in ["NO_PROXY", "no_proxy"] {
            env.insert(name.into(), "127.0.0.1,localhost".into());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Probes: `auth status`, the picker handshake, `get_usage`
// ---------------------------------------------------------------------------------------------

/// `claude auth status` (local credential store, no request).
#[derive(Debug, Clone, PartialEq)]
pub struct SetupStatus {
    pub available: bool,
    pub logged_in: bool,
    /// `Claude Pro`, `Claude Max`, … (empty when unknown).
    pub plan: String,
    /// The next step when something is missing.
    pub detail: String,
}

fn plan_label(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() || raw.to_lowercase().starts_with("claude") {
        return raw.to_owned();
    }
    let words: Vec<String> = raw
        .replace('_', " ")
        .split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| {
                    f.to_uppercase()
                        .chain(c.flat_map(char::to_lowercase))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    format!("Claude {}", words.join(" "))
}

pub fn read_auth_status(cli: &Path, env: &Env) -> Option<Value> {
    let out = run_sync(
        &[cli.to_owned()],
        &["auth", "status"],
        env,
        Duration::from_secs(20),
    )?;
    out.trim_start()
        .starts_with('{')
        .then(|| serde_json::from_str::<Value>(&out).ok())
        .flatten()
        .filter(Value::is_object)
}

/// `(subscription login, plan, metered)`: `loggedIn` is also true for an API key or a cloud
/// backend, whose requests bill API usage; that login is named and is no subscription login.
pub fn subscription_verdict(auth: &Value) -> (bool, String, Option<String>) {
    let logged_in = auth.get("loggedIn") == Some(&Value::Bool(true));
    let provider = auth
        .get("apiProvider")
        .and_then(Value::as_str)
        .unwrap_or("firstParty");
    let metered = match auth.get("authMethod").and_then(Value::as_str) {
        Some("api_key") => Some("an Anthropic API key".to_owned()),
        Some("api_key_helper") => Some("an API key helper".to_owned()),
        Some("third_party") => Some("a third-party cloud login".to_owned()),
        _ => (provider != "firstParty").then(|| format!("the {provider} backend")),
    }
    .filter(|_| logged_in);
    let plan = auth
        .get("subscriptionType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    (logged_in && metered.is_none(), plan, metered)
}

/// Installed? Logged in, and on a subscription? (`directsdk_setup.setup_status`).
pub fn setup_status(env: &Env, settings: &Settings) -> SetupStatus {
    let Some(cli) = resolve(env) else {
        return SetupStatus {
            available: false,
            logged_in: false,
            plan: String::new(),
            detail: missing_hint(env),
        };
    };
    if let Err(e) = resolve_upstream(settings, env) {
        return SetupStatus {
            available: true,
            logged_in: false,
            plan: String::new(),
            detail: e,
        };
    }
    let mut child = probe_env(env, settings, false);
    drop_api_credentials(&mut child);
    let auth = read_auth_status(&cli, &child).unwrap_or(Value::Null);
    let (logged_in, plan, metered) = subscription_verdict(&auth);
    let detail = match metered {
        Some(m) => format!(
            "Claude Code would sign in with {m}, which bills API usage instead of your Claude subscription. \
             Run `claude auth login` with your Claude account (and remove any Bedrock, Vertex or Foundry \
             switch from Haecceity's environment), then select this provider again."
        ),
        None if !logged_in => format!(
            "Claude Code isn't signed in. Sign in with `{}`, then try again.",
            sign_in_command(
                &cli,
                child.get("CLAUDE_CONFIG_DIR").map(String::as_str),
                env
            )
        ),
        None => String::new(),
    };
    SetupStatus {
        available: true,
        logged_in,
        plan: plan_label(&plan),
        detail,
    }
}

/// Only an explicit `loggedIn: false` (a token login cannot be checked offline).
pub fn signed_out(cli: &Path, env: &Env) -> bool {
    !env.contains_key(OAUTH_TOKEN_ENV)
        && read_auth_status(cli, env)
            .is_some_and(|a| a.get("loggedIn") == Some(&Value::Bool(false)))
}

/// stdout of one zero-inference CLI probe (`input` on stdin, then EOF) in a scratch cwd; the
/// child (and its process group) never outlives the call.
pub async fn probe(
    cli: &Path,
    args: &[&str],
    input: &str,
    env: &Env,
    timeout: Duration,
) -> Option<String> {
    use process_wrap::tokio::{CommandWrap, KillOnDrop};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let scratch = tempfile::Builder::new()
        .prefix("hae-claude-probe-")
        .tempdir()
        .ok()?;
    let mut cmd = hae_config::child::command(cli);
    cmd.args(args)
        .env_clear()
        .envs(env)
        .current_dir(scratch.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut wrap = CommandWrap::from(cmd);
    wrap.wrap(KillOnDrop);
    // T54B: no controlling terminal (`hae_config::child`); its pid is its group id.
    #[cfg(unix)]
    wrap.wrap(hae_config::child::OwnGroup);
    let mut child = wrap.spawn().ok()?;
    if let Some(mut stdin) = child.stdin().take() {
        // Exited without reading: its output still counts.
        let _ = stdin.write_all(input.as_bytes()).await;
    }
    let mut stdout = child.stdout().take()?;
    let mut out = String::new();
    let read = tokio::time::timeout(timeout, stdout.read_to_string(&mut out)).await;
    let _ = Box::into_pin(child.kill()).await;
    read.ok()?.ok()?;
    Some(out)
}

fn rows(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .filter(|l| l.starts_with('{'))
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

const PROBE_FLAGS: &[&str] = &[
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--tools",
    "",
    "--setting-sources",
    "",
    "--strict-mcp-config",
    "--mcp-config",
    "{\"mcpServers\":{}}",
    "--disable-slash-commands",
    "--no-session-persistence",
];

/// One picker row.
#[derive(Debug, Clone, PartialEq)]
pub struct PickerRow {
    pub id: String,
    pub label: String,
    /// `usage credits`, `unpinned`, … (empty when nothing to say).
    pub note: String,
}

/// The account's live picker from the CLI's `initialize` handshake (no Messages request), with
/// every pinned route it did not name appended; `Err(reason)`, one plain line, when the CLI is
/// missing, signed out, or the handshake fails (callers fall back to the pinned catalog).
pub async fn discover_models(env: &Env, settings: &Settings) -> Result<Vec<PickerRow>, String> {
    let stopped = || "the handshake with Claude Code did not finish".to_owned();
    let (env2, settings2) = (env.clone(), settings.clone());
    let status = tokio::task::spawn_blocking(move || setup_status(&env2, &settings2))
        .await
        .map_err(|_| stopped())?;
    if !status.logged_in {
        return Err("Claude Code is signed out".into());
    }
    let env2 = env.clone();
    let cli = tokio::task::spawn_blocking(move || resolve(&env2))
        .await
        .map_err(|_| stopped())?
        .ok_or("Claude Code was not found")?;
    let upstream = resolve_upstream(settings, env).map_err(|_| "the Claude route is not usable")?;
    let mut child = probe_env(env, settings, true);
    // Native serves the account's own picker only first-party: no relay unless an override or
    // an opted-in gateway keeps it behind one.
    let gate = if first_party(&child) && !upstream.opted_in {
        None
    } else {
        Some(
            super::relay::Admission::start(
                upstream.clone(),
                super::relay::Options {
                    timeout: Duration::from_secs(40),
                    queried: Vec::new(),
                    one_shot: false,
                    eager: false,
                    manifest: Vec::new(),
                    gzip: false,
                    shape: false,
                },
            )
            .await
            .map_err(|_| stopped())?,
        )
    };
    drop_api_credentials(&mut child);
    egress_env(&mut child, &upstream);
    if let Some(gate) = &gate {
        child.insert("ANTHROPIC_BASE_URL".into(), gate.url.clone());
    }
    let mut args = vec!["-p", "--model", "sonnet"];
    args.extend_from_slice(PROBE_FLAGS);
    let input = json!({"type": "control_request", "request_id": "hae-picker",
                       "request": {"subtype": "initialize"}})
    .to_string()
        + "\n";
    let out = probe(&cli, &args, &input, &child, Duration::from_secs(40))
        .await
        .ok_or("Claude Code did not answer in time")?;
    if gate.as_ref().is_some_and(|g| g.state().used) {
        return Err("the account's list is not available through a relay".into());
    }
    let response = rows(&out)
        .into_iter()
        .find(|r| r.get("type").and_then(Value::as_str) == Some("control_response"))
        .and_then(|r| r.get("response").cloned())
        .ok_or("Claude Code did not answer the handshake")?;
    picker_rows(&response).ok_or_else(|| "Claude Code named no models".to_owned())
}

/// The handshake's answer as picker rows (`discover_models` after the probe).
pub fn picker_rows(response: &Value) -> Option<Vec<PickerRow>> {
    let native = response.pointer("/response/models")?.as_array()?;
    if native.is_empty() {
        return None;
    }
    let plan = response
        .pointer("/response/account/subscriptionType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let fable = ["claude-fable-5", "claude-fable-5-1", "claude-fable-5-2"];
    let (credit_billed, credit_note): (&[&str], &str) = if plan.contains("pro") {
        (&fable, "usage credits")
    } else if plan.contains("team") || plan.contains("enterprise") {
        (&fable, "usage credits on standard seats")
    } else {
        (&[], "usage credits")
    };
    let text = |row: &Value, k: &str| row.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let announced: Vec<String> = native
        .iter()
        .map(|r| {
            let resolved = text(r, "resolvedModel");
            if resolved.is_empty() {
                text(r, "value")
            } else {
                resolved
            }
        })
        .collect();
    let long: Vec<&str> = announced
        .iter()
        .filter_map(|m| m.strip_suffix("[1m]"))
        .collect();
    let mut routes: Vec<PickerRow> = Vec::new();
    for (row, model) in native.iter().zip(&announced) {
        let base = model.strip_suffix("[1m]").unwrap_or(model);
        if base.is_empty() {
            continue;
        }
        let mut route = catalog::native_model(base).unwrap_or_else(|_| base.to_owned());
        let pinned = catalog::is_pinned_route(&route);
        if !pinned {
            if text(row, "resolvedModel").is_empty() {
                continue; // an alias row (`default`, `best`), not a model
            }
            if long.contains(&base) {
                route = format!("{base}[1m]");
            }
        }
        let display = text(row, "displayName").trim().to_owned();
        let head = display.split('(').next().unwrap_or("");
        let named = if head.chars().any(|c| c.is_ascii_digit())
            && !display.to_lowercase().starts_with("default")
        {
            display.clone()
        } else {
            String::new()
        };
        let description = text(row, "description");
        let label = if !named.is_empty() {
            named
        } else {
            let first = description
                .split('·')
                .next()
                .unwrap_or("")
                .trim()
                .to_owned();
            if first.is_empty() {
                route.clone()
            } else {
                first
            }
        };
        let i = match routes.iter().position(|r| r.id == route) {
            Some(i) => i,
            None => {
                routes.push(PickerRow {
                    id: route.clone(),
                    label,
                    note: if pinned {
                        String::new()
                    } else {
                        "unpinned".into()
                    },
                });
                routes.len() - 1
            }
        };
        let described = description.to_lowercase().contains("usage credit");
        if described || credit_billed.contains(&base) {
            let warning = if described {
                "usage credits"
            } else {
                credit_note
            };
            routes[i].note = if pinned {
                warning.to_owned()
            } else {
                format!("{warning} · unpinned")
            };
        }
    }
    if routes.is_empty() {
        return None;
    }
    for (route, canonical) in catalog::picker_routes() {
        if routes.iter().any(|r| r.id == route) {
            continue;
        }
        routes.push(PickerRow {
            id: route,
            label: catalog::label(canonical),
            note: if credit_billed.contains(&canonical) {
                credit_note.to_owned()
            } else {
                String::new()
            },
        });
    }
    Some(routes)
}

/// What the usage probe says when Claude Code reports no plan limits for the login.
pub const NO_LOGIN_USAGE: &str = "no Claude subscription login found (run `claude` and log in)";

/// Claude Code's own `get_usage` answer (`rate_limits`), behind an unused relay (zero
/// inference); `Err(reason)` when it cannot be had. `env` is a prepared child env.
pub async fn ask_usage(
    cli: &Path,
    mut child: Env,
    exported: &Env,
    upstream: &Upstream,
) -> Result<Value, String> {
    if !exported.contains_key("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC") {
        // With it the CLI skips the very fetch asked for (rate_limits: null).
        child.remove("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC");
    }
    egress_env(&mut child, upstream);
    // The whole answer: spawn, startup, the limits fetch and exit. 8 s refused a healthy CLI under
    // load (docs/bugs/T47-007.md); a hung CLI is still refused after this.
    let timeout = Duration::from_secs(30);
    let gate = super::relay::Admission::start(
        upstream.clone(),
        super::relay::Options {
            timeout,
            queried: Vec::new(),
            one_shot: false,
            eager: false,
            manifest: Vec::new(),
            gzip: false,
            shape: false,
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    child.insert("ANTHROPIC_BASE_URL".into(), gate.url.clone());
    let mut args = vec!["-p"];
    args.extend_from_slice(PROBE_FLAGS);
    let input = json!({"type": "control_request", "request_id": "hae-usage",
                       "request": {"subtype": "get_usage", "skip_behaviors": true}})
    .to_string()
        + "\n";
    let Some(out) = probe(cli, &args, &input, &child, timeout).await else {
        return Err("Claude Code did not answer in time".into());
    };
    let response = rows(&out)
        .into_iter()
        .filter(|r| r.get("type").and_then(Value::as_str) == Some("control_response"))
        .filter_map(|r| r.get("response").cloned())
        .find(|r| r.get("request_id").and_then(Value::as_str) == Some("hae-usage"))
        .ok_or("Claude Code gave no usage answer (needs a version with get_usage)")?;
    if response.get("subtype").and_then(Value::as_str) != Some("success") {
        return Err(
            "Claude Code refused the usage request (needs a version with get_usage)".into(),
        );
    }
    let body = response.get("response").cloned().unwrap_or(Value::Null);
    if let Some(limits) = body.get("rate_limits").filter(|l| l.is_object()) {
        return Ok(limits.clone());
    }
    if body.get("rate_limits_available") != Some(&Value::Bool(true)) {
        return Err(NO_LOGIN_USAGE.into());
    }
    if child.contains_key("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC") {
        return Err(
            "Claude Code skips the usage fetch with nonessential traffic off \
                    (CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC is exported)"
                .into(),
        );
    }
    Err("Claude Code returned no plan limits".into())
}

/// `/usage`'s plan limits: `Ok(lines)` or `Err(reason)` (`directsdk_setup.fetch_usage`).
pub async fn fetch_usage(env: &Env, settings: &Settings) -> Result<Vec<String>, String> {
    let env2 = env.clone();
    let cli = tokio::task::spawn_blocking(move || resolve(&env2))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| missing_hint(env))?;
    let upstream = resolve_upstream(settings, env)?;
    let mut child = probe_env(env, settings, false);
    drop_api_credentials(&mut child);
    let key = super::extra_usage::account_key(&child);
    let limits = ask_usage(&cli, child, env, &upstream).await?;
    super::extra_usage::observe_usage(&key, &limits, 100.0);
    Ok(usage_lines(&limits))
}

fn percent(v: Option<&Value>, fraction: bool) -> Option<f64> {
    let n = v?.as_f64().filter(|n| n.is_finite())?;
    Some(if fraction && n <= 1.0 { n * 100.0 } else { n })
}

/// The plan-limit body as `/usage` lines (`__init__.py::usage_windows`).
pub fn usage_lines(payload: &Value) -> Vec<String> {
    let reset = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map_or(String::new(), |s| format!(" (resets {})", s.trim()))
    };
    let used = |p: Option<f64>| p.map_or("?".to_owned(), |p| format!("{}%", p.round()));
    let mut windows = Vec::new();
    let limits: Vec<&Value> = payload
        .get("limits")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter(|e| e.is_object()).collect())
        .unwrap_or_default();
    for entry in &limits {
        let kind = entry.get("kind").and_then(Value::as_str);
        let model = entry
            .pointer("/scope/model/display_name")
            .and_then(Value::as_str);
        let label = match (kind, model) {
            (Some("session"), _) => "Current session".to_owned(),
            (Some("weekly_all"), _) => "Current week".to_owned(),
            (_, Some(name)) if !name.is_empty() => format!("{name} week"),
            (k, _) => k.unwrap_or("unknown").to_owned(),
        };
        windows.push(format!(
            "{label}: {}{}",
            used(percent(entry.get("percent"), false)),
            reset(entry.get("resets_at"))
        ));
    }
    if limits.is_empty() {
        for (key, label) in [
            ("five_hour", "Current session"),
            ("seven_day", "Current week"),
            ("seven_day_opus", "Opus week"),
            ("seven_day_sonnet", "Sonnet week"),
        ] {
            if let Some(w) = payload.get(key).filter(|w| w.is_object())
                && let Some(p) = percent(w.get("utilization"), true)
            {
                windows.push(format!(
                    "{label}: {}{}",
                    used(Some(p)),
                    reset(w.get("resets_at"))
                ));
            }
        }
    }
    if let Some(extra) = payload.get("extra_usage").filter(|e| e.is_object()) {
        let spent = percent(extra.get("used_credits"), false);
        let cap = percent(extra.get("monthly_limit"), false);
        let currency = extra
            .get("currency")
            .and_then(Value::as_str)
            .unwrap_or("USD");
        if extra.get("is_enabled") != Some(&Value::Bool(true)) {
            let reason = extra
                .get("disabled_reason")
                .and_then(Value::as_str)
                .filter(|r| !r.is_empty())
                .map_or(String::new(), |r| format!(" ({r})"));
            windows.push(format!("Extra usage: off{reason}"));
        } else if let (Some(s), Some(c)) = (spent, cap) {
            windows.push(format!("Extra usage: {s:.2} / {c:.2} {currency}"));
        } else {
            windows.push(format!(
                "Extra usage: on{}",
                spent.map_or(String::new(), |s| format!(", {s:.2} {currency} used"))
            ));
        }
    }
    let money = |v: Option<&Value>| -> Option<String> {
        let v = v?;
        let minor = v.get("amount_minor")?.as_f64()?;
        let exp = v
            .get("exponent")
            .and_then(Value::as_u64)
            .unwrap_or(2)
            .min(6) as i32;
        let currency = v.get("currency").and_then(Value::as_str).unwrap_or("USD");
        Some(format!(
            "{:.*} {currency}",
            exp as usize,
            minor / 10f64.powi(exp)
        ))
    };
    if let Some(spend) = payload.get("spend")
        && let Some(used) = money(spend.get("used"))
    {
        let of = money(spend.get("limit")).map_or(String::new(), |l| format!(" of {l}"));
        windows.push(format!("Usage credits spent: {used}{of}"));
    }
    let shares: Vec<String> = payload
        .pointer("/seven_day_breakdown/rows")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let p = percent(row.get("percent"), false)?;
            let name = row
                .get("display_name")
                .or_else(|| row.get("key"))
                .and_then(Value::as_str)?;
            Some(format!("{name} {}%", p.round()))
        })
        .collect();
    if !shares.is_empty() {
        windows.push(format!("This week by surface: {}", shares.join(", ")));
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    /// CS2: under the test guard a real Claude Code is unreachable even when one is on `PATH` or
    /// in `/opt/homebrew/bin` (as on the owner's machine), and a broken pin does not fall back.
    #[test]
    fn the_test_guard_starts_only_an_absolute_pin() {
        let dir = tempfile::tempdir().unwrap();
        let on_path = dir.path().join("claude");
        std::fs::write(&on_path, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&on_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let home = dir.path().display().to_string();
        let path = format!("{home}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin");
        let missing = dir.path().join("gone").display().to_string();
        let fake = on_path.display().to_string();
        let base = [("HOME", home.as_str()), ("PATH", path.as_str())];
        let with = |extra: &[(&str, &str)]| env(&[&base[..], extra].concat());
        // Without the guard a broken pin falls back to `claude` on PATH (the original's behaviour).
        assert_eq!(
            resolve(&with(&[(OVERRIDE_ENV, &missing)])),
            Some(on_path.clone())
        );
        let guard = (NO_REAL_CLAUDE_ENV, "1");
        assert_eq!(resolve(&with(&[guard])), None);
        assert!(!installed(&with(&[guard])));
        assert_eq!(resolve(&with(&[guard, (OVERRIDE_ENV, &missing)])), None);
        assert_eq!(resolve(&with(&[guard, (OVERRIDE_ENV, "claude")])), None);
        assert_eq!(
            resolve(&with(&[guard, (OVERRIDE_ENV, &fake)])),
            Some(on_path.clone())
        );
        assert!(installed(&with(&[guard, (OVERRIDE_ENV, &fake)])));
    }

    #[test]
    fn config_dir_precedence_and_the_default_stays_unexported() {
        let settings = Settings(
            serde_json::from_value(json!({"claude_config_dir": " ~/.claude-work "})).unwrap(),
        );
        let mut e = env(&[
            ("HOME", "/h"),
            (OAUTH_TOKEN_ENV, "tok"),
            ("CLAUDE_CONFIG_DIR", "/x"),
        ]);
        apply_login(&mut e, &settings);
        assert_eq!(e["CLAUDE_CONFIG_DIR"], "/h/.claude-work");
        assert!(
            !e.contains_key(OAUTH_TOKEN_ENV),
            "the setting drops an inherited token"
        );
        let mut e = env(&[
            ("HOME", "/h"),
            (CONFIG_DIR_ENV, "~/.claude"),
            (OAUTH_TOKEN_ENV, "tok"),
        ]);
        apply_login(&mut e, &Settings::default());
        assert!(
            !e.contains_key("CLAUDE_CONFIG_DIR"),
            "the default login is never exported"
        );
        assert!(!e.contains_key(CONFIG_DIR_ENV));
        assert_eq!(e[OAUTH_TOKEN_ENV], "tok");
    }

    #[test]
    fn verdicts_and_plans() {
        let (ok, plan, metered) =
            subscription_verdict(&json!({"loggedIn": true, "subscriptionType": "max"}));
        assert!(ok && metered.is_none());
        assert_eq!(plan_label(&plan), "Claude Max");
        let (ok, _, metered) =
            subscription_verdict(&json!({"loggedIn": true, "authMethod": "api_key"}));
        assert!(!ok);
        assert_eq!(metered.as_deref(), Some("an Anthropic API key"));
        assert_eq!(plan_label("team_premium"), "Claude Team Premium");
    }

    #[test]
    fn gateway_settings_fail_closed() {
        let s = |v: Value| Settings(serde_json::from_value(v).unwrap());
        let e = Env::new();
        assert!(resolve_upstream(&s(json!({"upstream_url": "http://example.com"})), &e).is_err());
        assert!(
            resolve_upstream(&s(json!({"upstream_url": "https://u:p@example.com"})), &e).is_err()
        );
        assert!(resolve_upstream(&s(json!({"upstream_proxy": false})), &e).is_err());
        assert!(resolve_upstream(&s(json!({"upstream_proxy": "socks5://p:1"})), &e).is_err());
        assert!(resolve_upstream(&s(json!({"upstream_ca_file": "/nonexistent.pem"})), &e).is_err());
        let ok = resolve_upstream(&s(json!({"upstream_url": "http://127.0.0.1:9/"})), &e).unwrap();
        assert_eq!(ok.url, "http://127.0.0.1:9");
        assert!(ok.opted_in);
        let proxied = resolve_upstream(
            &s(json!({"upstream_proxy": "http://proxy.example:3128"})),
            &env(&[(PROXY_AUTH_ENV, "u:p w")]),
        )
        .unwrap();
        assert!(proxied.child_env.contains(&(
            "HTTPS_PROXY".into(),
            "http://u:p%20w@proxy.example:3128".into()
        )));
    }

    #[test]
    fn picker_rows_follow_the_account() {
        let response = json!({"response": {"account": {"subscriptionType": "pro"}, "models": [
            {"value": "default", "displayName": "Default (recommended)"},
            {"value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5"},
            {"value": "fable", "resolvedModel": "claude-fable-5-2", "displayName": "Fable 5.2"},
            {"value": "x", "resolvedModel": "claude-zeta-1[1m]", "displayName": "Zeta", "description": "Zeta 1 · new"},
        ]}});
        let rows = picker_rows(&response).unwrap();
        assert_eq!(
            rows[0],
            PickerRow {
                id: "claude-opus-5-5[1m]".into(),
                label: "Opus 5.5".into(),
                note: String::new()
            }
        );
        assert_eq!(
            rows[1].note, "usage credits",
            "Fable bills usage credits on Pro"
        );
        assert_eq!(
            rows[2],
            PickerRow {
                id: "claude-zeta-1[1m]".into(),
                label: "Zeta 1".into(),
                note: "unpinned".into()
            }
        );
        assert!(
            rows.iter().any(|r| r.id == "claude-opus-4-8[1m]"),
            "older pinned routes are appended"
        );
        assert!(rows.iter().all(|r| !r.id.contains("mythos")));
    }

    #[test]
    fn usage_lines_name_each_window() {
        let lines = usage_lines(&json!({
            "limits": [{"kind": "session", "percent": 42.4, "resets_at": "2026-12-16T18:00:00Z"},
                       {"kind": "weekly_model", "percent": 3, "scope": {"model": {"display_name": "Fable"}}}],
            "extra_usage": {"is_enabled": true, "used_credits": 1.5, "monthly_limit": 20, "currency": "USD"},
        }));
        assert_eq!(
            lines,
            [
                "Current session: 42% (resets 2026-12-16T18:00:00Z)",
                "Fable week: 3%",
                "Extra usage: 1.50 / 20.00 USD",
            ]
        );
    }
}
