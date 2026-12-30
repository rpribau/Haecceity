//! The source registry (§3.7; WE5): the compiled-in `sources/*.toml` plus the user's own additions in
//! `<config_dir>/web-sources/` (never a project's, S18), validated at load, with the per-source state the engine
//! needs between calls (failures, "mapping broke", Stack Exchange `backoff` and quota) and one rate gate per host.
//! The adapters that turn a source into results are in `crate::adapters`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hae_net::{HeaderName, HeaderValue, Method, Url};
use serde_json::Value;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use crate::Category;
use crate::adapters::template::{Template, Vars};

/// Q15. `true`: the six `basis = "api_docs"` sources (Wikipedia, Wiktionary, Wikinews, Wikidata, arXiv, PyPI) are
/// used under their operators' API terms although `robots.txt` disallows the path for `*`. `false` disables them.
pub const API_DOCS_BASIS: bool = true;

const SOURCES: &str = include_str!("../sources/sources.toml");
const FEEDS: &str = include_str!("../sources/feeds.toml");
const DOCS_HOSTS: &str = include_str!("../sources/docs-hosts.toml");

/// 3 failures in a row skip a source for this long (§3.7.1).
pub const FAILURE_SKIP: Duration = Duration::from_secs(15 * 60);
const FAILURES_TO_SKIP: u32 = 3;
/// Two "mapping broke" answers in a row disable a source for the process.
const BROKEN_TO_DISABLE: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    Json,
    Xml,
    Mediawiki,
    Stackexchange,
    Github,
    Osv,
    Feeds,
    MdnIndex,
    /// `local-index`: the engine asks its `Index` (no network).
    Local,
    /// `remote-index`: a `hae-search` server (`web.server.url`).
    Remote,
}

impl AdapterKind {
    fn parse(s: &str) -> Option<AdapterKind> {
        Some(match s {
            "json" => AdapterKind::Json,
            "xml" => AdapterKind::Xml,
            "mediawiki" => AdapterKind::Mediawiki,
            "stackexchange" => AdapterKind::Stackexchange,
            "github" => AdapterKind::Github,
            "osv" => AdapterKind::Osv,
            "feeds" => AdapterKind::Feeds,
            "mdn_index" => AdapterKind::MdnIndex,
            "local" => AdapterKind::Local,
            "remote" => AdapterKind::Remote,
            _ => return None,
        })
    }

    /// Kinds whose answer is mapped by `[response]` templates.
    fn mapped(self) -> bool {
        !matches!(self, AdapterKind::Feeds | AdapterKind::Local)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Robots,
    ApiDocs,
}

/// The planner signal a request needs (`when`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Cve,
    Rfc,
    Names,
    Package,
    Recent,
    Url,
}

impl When {
    fn parse(s: &str) -> Option<When> {
        Some(match s {
            "cve" => When::Cve,
            "rfc" => When::Rfc,
            "names" => When::Names,
            "package" => When::Package,
            "recent" => When::Recent,
            "url" => When::Url,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            When::Cve => "a CVE id",
            When::Rfc => "an RFC number",
            When::Names => "a package name",
            When::Package => "a package and its ecosystem",
            When::Recent => "a recent query",
            When::Url => "a URL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Rate {
    /// Template (`{lang}.wikipedia.org`); the gate is per rendered host.
    pub host: Template,
    pub rps: f64,
    pub burst: u32,
    pub concurrency: u32,
    /// Requests per UTC day, 0 = no cap.
    pub daily: u32,
    pub timeout: Duration,
}

#[derive(Debug, Clone)]
pub struct RequestSpec {
    pub when: Option<When>,
    pub method: Method,
    pub url: Template,
    pub query: Vec<(String, Template)>,
    pub headers: Vec<(HeaderName, HeaderValue)>,
}

/// `[response]`: each field is a list of alternative templates; the first that renders wins.
#[derive(Debug, Clone, Default)]
pub struct ResponseSpec {
    /// JSON pointer (or XML element path) to the item list; `""` = the root. An object there is one item.
    pub items: String,
    pub title: Vec<Template>,
    pub url: Vec<Template>,
    pub snippet: Vec<Template>,
    pub date: Vec<Template>,
    pub body: Vec<Template>,
    pub licence: Vec<Template>,
    pub also: Vec<Template>,
}

#[derive(Debug, Clone, Default)]
pub struct KeySpec {
    /// Name of the environment variable that holds the key: only from the user's config or the user's own
    /// registry files, never from the compiled-in data or a project.
    pub env: Option<String>,
    pub param: Option<String>,
    pub header: Option<HeaderName>,
    pub prefix: String,
}

#[derive(Debug, Clone)]
pub struct Source {
    pub id: String,
    pub title: String,
    /// Category names (§1.1) plus the planner words `library`, `archive`, `all`.
    pub categories: Vec<String>,
    pub kind: AdapterKind,
    pub basis: Basis,
    pub api_docs: String,
    pub terms: String,
    /// Attribution line shown with each result.
    pub licence: Option<String>,
    pub needs_key: bool,
    pub key: KeySpec,
    pub rate: Option<Rate>,
    pub requests: Vec<RequestSpec>,
    pub response: ResponseSpec,
    /// `None` when usable; else why not (validation, `enabled = false`, Q15, no server).
    pub disabled: Option<String>,
    /// The file it came from (`None` = compiled in).
    pub file: Option<PathBuf>,
}

impl Source {
    pub fn in_category(&self, c: Category) -> bool {
        let name = serde_json::to_value(c).ok();
        self.categories
            .iter()
            .any(|x| x == "all" || Some(Value::String(x.clone())) == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub url: Url,
    pub group: String,
    pub lang: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsHost {
    pub names: Vec<String>,
    pub root: Url,
    pub index: Option<Url>,
    /// Per-package docs URL; `{crate}` is the package name.
    pub pattern: Option<String>,
    pub ecosystem: Option<String>,
}

/// One `web.sources.<id>` entry of the config (§1.4).
#[derive(Debug, Clone, Default)]
pub struct Override {
    pub enabled: Option<bool>,
    pub key_env: Option<String>,
    /// The entry came from a project layer: it may only disable (S17, S18).
    pub from_project: bool,
}

#[derive(Debug, Clone)]
pub struct RegistryOptions {
    /// `<config_dir>/web-sources/`: the only directory read (S18). Must be absolute.
    pub user_dir: Option<PathBuf>,
    pub overrides: BTreeMap<String, Override>,
    /// `web.server.url` (enables `remote-index`) and the name of the env var with its key.
    pub server: Option<Url>,
    pub server_key_env: Option<String>,
    /// `{lang}` for the Wikimedia hosts (BCP 47 primary tag); `en` when absent or malformed.
    pub lang: Option<String>,
    /// Q15; tests set both sides, the engine passes `API_DOCS_BASIS`.
    pub api_docs_basis: bool,
}

impl Default for RegistryOptions {
    fn default() -> Self {
        RegistryOptions {
            user_dir: None,
            overrides: BTreeMap::new(),
            server: None,
            server_key_env: None,
            lang: None,
            api_docs_basis: API_DOCS_BASIS,
        }
    }
}

/// What the registry remembers about a source between calls (per process).
#[derive(Debug, Default)]
pub(crate) struct SourceState {
    pub fails: u32,
    pub skip_until: Option<Instant>,
    pub broken_streak: u32,
    pub broken: Option<String>,
    /// Stack Exchange `backoff`: no request to the source before this.
    pub backoff_until: Option<Instant>,
    /// Stack Exchange `quota_remaining: 0`: none until this UTC day.
    pub quota_day: Option<chrono::NaiveDate>,
}

pub struct Registry {
    sources: BTreeMap<String, Source>,
    feeds: Vec<Feed>,
    docs_hosts: Vec<DocsHost>,
    warnings: Vec<String>,
    pub(crate) lang: String,
    pub(crate) server: Option<Url>,
    pub(crate) state: Mutex<HashMap<String, SourceState>>,
    gates: Mutex<HashMap<String, Arc<Gate>>>,
    /// MDN's client-side index, parsed, with the time it was read (kept 24 h).
    pub(crate) mdn: tokio::sync::Mutex<Option<(Instant, Arc<Vec<crate::adapters::Hit>>)>>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("sources", &self.sources.keys().collect::<Vec<_>>())
            .field("feeds", &self.feeds.len())
            .field("docs_hosts", &self.docs_hosts.len())
            .field("warnings", &self.warnings)
            .finish()
    }
}

impl Default for Registry {
    /// The compiled-in registry with default options.
    fn default() -> Self {
        Registry::load(&RegistryOptions::default())
    }
}

impl Registry {
    /// Loads the compiled-in data, then the user's `*.toml` files (sorted by name; a `[source.<id>]` replaces the
    /// compiled-in one), then applies the config overrides. Nothing fails: a bad entry is disabled or skipped with
    /// a warning (`warnings()`), shown at startup.
    pub fn load(opts: &RegistryOptions) -> Registry {
        let mut warnings = Vec::new();
        let mut sources = BTreeMap::new();
        let mut feeds = Vec::new();
        let mut docs_hosts = Vec::new();
        let lang = opts
            .lang
            .as_deref()
            .filter(|l| valid_lang(l))
            .unwrap_or("en")
            .to_ascii_lowercase();
        let ctx = LoadCtx {
            lang: &lang,
            server: opts.server.as_ref(),
        };

        for (name, text) in [
            ("sources.toml", SOURCES),
            ("feeds.toml", FEEDS),
            ("docs-hosts.toml", DOCS_HOSTS),
        ] {
            read_file(
                text,
                None,
                name,
                &ctx,
                &mut sources,
                &mut feeds,
                &mut docs_hosts,
                &mut warnings,
            );
        }

        match &opts.user_dir {
            Some(dir) if !dir.is_absolute() => warnings.push(format!(
                "web sources: {} is not an absolute path; registry files are read only from <config_dir>/web-sources/",
                dir.display()
            )),
            Some(dir) => {
                for path in toml_files(dir) {
                    match std::fs::read_to_string(&path) {
                        Ok(text) => read_file(
                            &text,
                            Some(&path),
                            &path.display().to_string(),
                            &ctx,
                            &mut sources,
                            &mut feeds,
                            &mut docs_hosts,
                            &mut warnings,
                        ),
                        Err(e) => warnings.push(format!(
                            "web sources: {} unreadable: {e}",
                            path.display()
                        )),
                    }
                }
            }
            None => {}
        }

        for (id, o) in &opts.overrides {
            let Some(s) = sources.get_mut(id) else {
                warnings.push(format!(
                    "web.sources.{id}: no such source; sources are added only in <config_dir>/web-sources/, so this entry is ignored"
                ));
                continue;
            };
            if o.from_project {
                if o.key_env.is_some() {
                    warnings.push(format!(
                        "web.sources.{id}.key_env in a project config is ignored (it could send a key to a host)"
                    ));
                }
                if o.enabled == Some(true) {
                    warnings.push(format!(
                        "web.sources.{id}.enabled: true in a project config is ignored (a project can only disable)"
                    ));
                }
                if o.enabled == Some(false) {
                    s.disabled = Some("disabled by the project config".into());
                }
                continue;
            }
            if let Some(env) = &o.key_env {
                if valid_env_name(env) {
                    s.key.env = Some(env.clone());
                } else {
                    warnings.push(format!(
                        "web.sources.{id}.key_env: {env:?} is not an environment variable name"
                    ));
                }
            }
            match o.enabled {
                Some(false) => s.disabled = Some("disabled in the config".into()),
                Some(true) if s.disabled.as_deref() == Some("enabled = false") => s.disabled = None,
                _ => {}
            }
        }

        if let Some(s) = sources.get_mut("remote-index") {
            if opts.server.is_none() {
                s.disabled
                    .get_or_insert_with(|| "web.server.url is not set".into());
            } else if let Some(env) = &opts.server_key_env {
                s.key.env = Some(env.clone());
            }
        }

        if !opts.api_docs_basis {
            for s in sources.values_mut().filter(|s| s.basis == Basis::ApiDocs) {
                s.disabled = Some(
                    "API_DOCS_BASIS is off: this API path is disallowed by robots.txt for every bot".into(),
                );
            }
        }

        Registry {
            sources,
            feeds,
            docs_hosts,
            warnings,
            lang,
            server: opts.server.clone(),
            state: Mutex::new(HashMap::new()),
            gates: Mutex::new(HashMap::new()),
            mdn: tokio::sync::Mutex::new(None),
        }
    }

    /// Startup warnings: disabled entries, ignored overrides, unreadable files.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn get(&self, id: &str) -> Option<&Source> {
        self.sources.get(id)
    }

    /// Every source, by id (disabled ones included; see `Source::disabled`).
    pub fn sources(&self) -> impl Iterator<Item = &Source> {
        self.sources.values()
    }

    pub fn ids(&self) -> Vec<&str> {
        self.sources.keys().map(String::as_str).collect()
    }

    /// The usable sources of a category, in id order.
    pub fn for_category(&self, c: Category) -> Vec<&Source> {
        self.sources
            .values()
            .filter(|s| s.disabled.is_none() && s.in_category(c))
            .collect()
    }

    pub fn feeds(&self) -> &[Feed] {
        &self.feeds
    }

    pub fn docs_hosts(&self) -> &[DocsHost] {
        &self.docs_hosts
    }

    /// The hosts a source contacts (for the permission ask and `allow_domains`).
    pub fn hosts(&self, id: &str) -> Vec<String> {
        let Some(s) = self.sources.get(id) else {
            return Vec::new();
        };
        if s.kind == AdapterKind::Feeds {
            let mut h: Vec<String> = self
                .feeds
                .iter()
                .filter_map(|f| f.url.host_str().map(str::to_string))
                .collect();
            h.dedup();
            return h;
        }
        let vars = self.sample_vars();
        let mut out: Vec<String> = s
            .requests
            .iter()
            .filter_map(|r| r.url.render(&vars, None))
            .filter_map(|u| Url::parse(&u).ok()?.host_str().map(str::to_string))
            .collect();
        out.dedup();
        out
    }

    /// `host` (lower case) is one the registry names: a source's request host, a feed, a docs host's root, index
    /// or per-package pattern, or the configured server. Such a host is never "unseen" (S13).
    pub fn knows_host(&self, host: &str) -> bool {
        let host_of = |u: &str| {
            Url::parse(u).ok().and_then(|u| {
                u.host_str()
                    .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
            })
        };
        self.sources
            .keys()
            .any(|id| self.hosts(id).iter().any(|h| h.eq_ignore_ascii_case(host)))
            || self.feeds.iter().any(|f| f.url.host_str() == Some(host))
            || self.docs_hosts.iter().any(|d| {
                d.root.host_str() == Some(host)
                    || d.index.as_ref().is_some_and(|i| i.host_str() == Some(host))
                    || d.pattern.as_deref().and_then(host_of).as_deref() == Some(host)
            })
            || self
                .server
                .as_ref()
                .is_some_and(|s| s.host_str() == Some(host))
    }

    pub(crate) fn sample_vars(&self) -> Vars {
        let mut v = Vars::new();
        v.insert("lang", self.lang.clone());
        if let Some(s) = &self.server {
            v.insert("server", s.as_str().trim_end_matches('/').to_string());
        }
        for k in [
            "q", "n", "site", "name", "pkg", "eco", "ver", "num", "cve", "url",
        ] {
            v.insert(k, "x".into());
        }
        v
    }

    /// Whether a source can be asked now, and why not.
    pub fn usable(&self, id: &str) -> Result<(), String> {
        let s = self
            .sources
            .get(id)
            .ok_or_else(|| format!("no source named {id}"))?;
        if let Some(why) = &s.disabled {
            return Err(why.clone());
        }
        if s.needs_key && self.key_value(s).is_none() {
            return Err(match &s.key.env {
                Some(env) => format!("needs a key: {env} is not set"),
                None => format!("needs a key: set web.sources.{id}.key_env"),
            });
        }
        let now = Instant::now();
        let st = self.state.lock().unwrap();
        let Some(st) = st.get(id) else {
            return Ok(());
        };
        if let Some(why) = &st.broken {
            return Err(format!(
                "disabled: the answer no longer matches its mapping ({why})"
            ));
        }
        if let Some(t) = st.skip_until.filter(|t| *t > now) {
            return Err(format!(
                "skipped after {FAILURES_TO_SKIP} failures in a row (again in {} min)",
                (t - now).as_secs().div_ceil(60)
            ));
        }
        if let Some(t) = st.backoff_until.filter(|t| *t > now) {
            return Err(format!(
                "the API asked us to wait {} s (backoff)",
                (t - now).as_secs().max(1)
            ));
        }
        if st.quota_day == Some(chrono::Utc::now().date_naive()) {
            return Err("today's API quota is used up".into());
        }
        Ok(())
    }

    /// The key, read from the named environment variable at request time (never stored, never logged).
    pub(crate) fn key_value(&self, s: &Source) -> Option<String> {
        let env = s.key.env.as_deref()?;
        std::env::var(env).ok().filter(|v| !v.trim().is_empty())
    }

    /// The gate of one host, at the slowest `rate` of the enabled sources that share the host (`rate` is the
    /// caller's own; `vars` are its request's, for the `{lang}` hosts).
    pub(crate) fn gate(&self, host: &str, rate: &Rate, vars: &Vars) -> Arc<Gate> {
        let here = |h: Option<&str>| h.is_some_and(|h| h.eq_ignore_ascii_case(host));
        self.gates
            .lock()
            .unwrap()
            .entry(host.to_ascii_lowercase())
            .or_insert_with(|| {
                let slowest = self
                    .sources
                    .values()
                    .filter(|s| s.disabled.is_none())
                    .filter_map(|s| match &s.rate {
                        Some(r) => here(r.host.render(vars, None).as_deref()).then(|| r.clone()),
                        None => (s.kind == AdapterKind::Remote
                            && here(self.server.as_ref().and_then(Url::host_str)))
                        .then(|| Rate::unstated(host)),
                    })
                    .fold(rate.clone(), Rate::slower);
                Arc::new(Gate::new(&slowest))
            })
            .clone()
    }

    pub(crate) fn with_state<T>(&self, id: &str, f: impl FnOnce(&mut SourceState) -> T) -> T {
        f(self
            .state
            .lock()
            .unwrap()
            .entry(id.to_string())
            .or_default())
    }

    /// A success resets the failure count and the "mapping broke" streak.
    pub(crate) fn record_success(&self, id: &str) {
        self.with_state(id, |s| {
            s.fails = 0;
            s.broken_streak = 0;
        });
    }

    /// The third failure in a row skips the source for 15 minutes.
    pub(crate) fn record_failure(&self, id: &str) {
        self.with_state(id, |s| {
            s.fails += 1;
            if s.fails >= FAILURES_TO_SKIP {
                s.fails = 0;
                s.skip_until = Some(Instant::now() + FAILURE_SKIP);
            }
        });
    }

    /// An answer that does not match the mapping; the second in a row disables the source for the process.
    /// Returns true when the source is now disabled.
    pub(crate) fn record_broken(&self, id: &str, why: &str) -> bool {
        let disabled = self.with_state(id, |s| {
            s.broken_streak += 1;
            if s.broken_streak >= BROKEN_TO_DISABLE {
                s.broken = Some(why.to_string());
                true
            } else {
                false
            }
        });
        if disabled {
            tracing::warn!(source = id, why, "web source disabled: mapping broke");
        }
        disabled
    }
}

impl Rate {
    /// The rate of a source that states none (`remote-index`: its host is the user's).
    pub(crate) fn unstated(host: &str) -> Rate {
        Rate {
            host: Template::parse(host).unwrap_or_default(),
            rps: 1.0,
            burst: 1,
            concurrency: 1,
            daily: 0,
            timeout: Duration::from_secs(6),
        }
    }

    /// The stricter value of each limit; `daily` 0 is no cap. The deadline is each source's own.
    fn slower(self, other: Rate) -> Rate {
        Rate {
            rps: self.rps.min(other.rps),
            burst: self.burst.min(other.burst),
            concurrency: self.concurrency.min(other.concurrency),
            daily: match (self.daily, other.daily) {
                (0, d) | (d, 0) => d,
                (a, b) => a.min(b),
            },
            ..self
        }
    }
}

/// One host's request spacing: GCRA with `burst`, `concurrency` slots and a daily cap (§3.7.1 `rate`). Runs on
/// the tokio clock. The fetcher's own per-host bucket (§3.4) still applies underneath.
#[derive(Debug)]
pub(crate) struct Gate {
    interval: Duration,
    burst: u32,
    daily: u32,
    slots: Arc<Semaphore>,
    state: Mutex<GateState>,
}

#[derive(Debug, Default)]
struct GateState {
    /// Theoretical arrival time of the next request.
    tat: Option<Instant>,
    day: Option<chrono::NaiveDate>,
    used: u32,
}

impl Gate {
    pub(crate) fn new(rate: &Rate) -> Gate {
        Gate {
            interval: Duration::from_secs_f64(1.0 / rate.rps.max(0.001)),
            burst: rate.burst.max(1),
            daily: rate.daily,
            slots: Arc::new(Semaphore::new(rate.concurrency.max(1) as usize)),
            state: Mutex::new(GateState::default()),
        }
    }

    /// Waits for this host's next slot. A slot that would start after `deadline` is refused at once and
    /// reserves nothing. Dropping the slot (when the request is done) moves the next start to at least one
    /// interval after the end, so the server sees the spacing even when a request took long.
    pub(crate) async fn acquire(self: &Arc<Self>, deadline: Instant) -> Result<Slot, String> {
        let start = {
            let mut st = self.state.lock().unwrap();
            let today = chrono::Utc::now().date_naive();
            if st.day != Some(today) {
                st.day = Some(today);
                st.used = 0;
            }
            if self.daily > 0 && st.used >= self.daily {
                return Err(format!(
                    "the daily budget of {} requests is used up",
                    self.daily
                ));
            }
            let now = Instant::now();
            let base = st.tat.map_or(now, |t| t.max(now));
            let start = base
                .checked_sub(self.interval * (self.burst - 1))
                .map_or(now, |s| s.max(now));
            if start > deadline {
                return Err(format!(
                    "rate limit: the next slot is in {} s",
                    (start - now).as_secs_f64().ceil()
                ));
            }
            st.tat = Some(base + self.interval);
            st.used += 1;
            start
        };
        tokio::time::sleep_until(start).await;
        match tokio::time::timeout_at(deadline, self.slots.clone().acquire_owned()).await {
            Ok(Ok(permit)) => Ok(Slot {
                _permit: permit,
                gate: self.clone(),
            }),
            _ => Err("rate limit: no free slot before the deadline".into()),
        }
    }
}

/// One request's turn at a host; see `Gate::acquire`.
#[derive(Debug)]
pub(crate) struct Slot {
    _permit: OwnedSemaphorePermit,
    gate: Arc<Gate>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let next = Instant::now() + self.gate.interval;
        let mut st = self.gate.state.lock().unwrap();
        st.tat = Some(st.tat.map_or(next, |t| t.max(next)));
    }
}

// ── loading ──────────────────────────────────────────────────────────────────────────────────────────────────

struct LoadCtx<'a> {
    lang: &'a str,
    server: Option<&'a Url>,
}

/// `*.toml` directly in `dir`, sorted; symlinks and subdirectories are not followed.
fn toml_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    files
}

#[allow(clippy::too_many_arguments)]
fn read_file(
    text: &str,
    path: Option<&Path>,
    name: &str,
    ctx: &LoadCtx<'_>,
    sources: &mut BTreeMap<String, Source>,
    feeds: &mut Vec<Feed>,
    docs_hosts: &mut Vec<DocsHost>,
    warnings: &mut Vec<String>,
) {
    let doc: toml_edit::DocumentMut = match text.parse() {
        Ok(d) => d,
        Err(e) => {
            warnings.push(format!(
                "web sources: {name} is not valid TOML, ignored: {e}"
            ));
            return;
        }
    };
    let Value::Object(root) = toml_table(doc.as_table()) else {
        return;
    };
    for (key, value) in root {
        match key.as_str() {
            "source" => {
                let Value::Object(map) = value else {
                    warnings.push(format!("web sources: {name}: `source` must be a table"));
                    continue;
                };
                for (id, v) in map {
                    let mut s = parse_source(&id, &v, path, ctx);
                    if let Some(why) = &s.disabled
                        && why != "enabled = false"
                    {
                        warnings.push(format!("web source {id} ({name}) disabled: {why}"));
                    }
                    if path.is_none() && s.key.env.take().is_some() {
                        warnings.push(format!(
                            "web source {id}: key_env in compiled-in data ignored (keys come only from the user's config)"
                        ));
                    }
                    sources.insert(id, s);
                }
            }
            "feed" => {
                for v in as_list(&value) {
                    match parse_feed(v) {
                        Ok(f) => feeds.push(f),
                        Err(e) => warnings.push(format!("web feed ({name}) ignored: {e}")),
                    }
                }
            }
            "host" => {
                for v in as_list(&value) {
                    match parse_host(v) {
                        Ok(h) => docs_hosts.push(h),
                        Err(e) => warnings.push(format!("web docs host ({name}) ignored: {e}")),
                    }
                }
            }
            other => warnings.push(format!(
                "web sources: {name}: unknown top-level key {other:?} ignored"
            )),
        }
    }
}

fn as_list(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    }
}

fn obj<'a>(
    v: &'a Value,
    what: &str,
    allowed: &[&str],
) -> Result<&'a serde_json::Map<String, Value>, String> {
    let Value::Object(m) = v else {
        return Err(format!("{what} must be a table"));
    };
    if let Some(k) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("unknown key {what}.{k}"));
    }
    Ok(m)
}

fn string(m: &serde_json::Map<String, Value>, k: &str) -> Result<Option<String>, String> {
    match m.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{k} must be a string")),
    }
}

fn strings(m: &serde_json::Map<String, Value>, k: &str) -> Result<Vec<String>, String> {
    match m.get(k) {
        None => Ok(Vec::new()),
        Some(Value::String(s)) => Ok(vec![s.clone()]),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{k} must hold strings"))
            })
            .collect(),
        Some(_) => Err(format!("{k} must be a string or a list of strings")),
    }
}

fn number(m: &serde_json::Map<String, Value>, k: &str, default: f64) -> Result<f64, String> {
    match m.get(k) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && *x >= 0.0)
            .ok_or_else(|| format!("{k} must be a non-negative number")),
    }
}

fn boolean(m: &serde_json::Map<String, Value>, k: &str, default: bool) -> Result<bool, String> {
    match m.get(k) {
        None => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{k} must be true or false")),
    }
}

const SOURCE_KEYS: &[&str] = &[
    "title",
    "categories",
    "kind",
    "basis",
    "api_docs",
    "terms",
    "licence",
    "enabled",
    "needs_key",
    "key_env",
    "key_param",
    "key_header",
    "key_prefix",
    "rate",
    "request",
    "response",
];

/// Header names a source may not set: the fetcher owns them (S6) or they carry a key outside `key_header`.
const FORBIDDEN_HEADERS: &[&str] = &[
    "accept",
    "accept-encoding",
    "authorization",
    "cookie",
    "host",
    "referer",
    "user-agent",
    "content-type",
    "content-length",
    "proxy-authorization",
];

/// Never fails: a source that does not validate comes back disabled with the reason.
fn parse_source(id: &str, v: &Value, path: Option<&Path>, ctx: &LoadCtx<'_>) -> Source {
    let mut s = Source {
        id: id.to_string(),
        title: id.to_string(),
        categories: Vec::new(),
        kind: AdapterKind::Json,
        basis: Basis::Robots,
        api_docs: String::new(),
        terms: String::new(),
        licence: None,
        needs_key: false,
        key: KeySpec::default(),
        rate: None,
        requests: Vec::new(),
        response: ResponseSpec::default(),
        disabled: None,
        file: path.map(Path::to_path_buf),
    };
    if let Err(e) = fill_source(&mut s, v, ctx) {
        s.disabled = Some(e);
    }
    s
}

fn fill_source(s: &mut Source, v: &Value, ctx: &LoadCtx<'_>) -> Result<(), String> {
    if !s
        .id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        || s.id.is_empty()
    {
        return Err("an id is lowercase letters, digits and '-'".into());
    }
    let m = obj(v, "source", SOURCE_KEYS)?;
    s.title = string(m, "title")?.unwrap_or_else(|| s.id.clone());
    s.categories = strings(m, "categories")?;
    let kind = string(m, "kind")?.ok_or("kind is missing")?;
    s.kind = AdapterKind::parse(&kind).ok_or_else(|| format!("unknown kind {kind:?}"))?;
    s.basis = match string(m, "basis")?.as_deref() {
        None | Some("robots") => Basis::Robots,
        Some("api_docs") => Basis::ApiDocs,
        Some(other) => return Err(format!("unknown basis {other:?}")),
    };
    s.api_docs = string(m, "api_docs")?.unwrap_or_default();
    if s.basis == Basis::ApiDocs && !s.api_docs.starts_with("https://") {
        return Err(
            "basis = \"api_docs\" needs `api_docs`, the operator's page inviting programs".into(),
        );
    }
    s.terms = string(m, "terms")?.unwrap_or_default();
    s.licence = string(m, "licence")?.filter(|l| !l.is_empty());
    s.needs_key = boolean(m, "needs_key", false)?;
    s.key = KeySpec {
        env: string(m, "key_env")?,
        param: string(m, "key_param")?,
        header: match string(m, "key_header")? {
            Some(h) => Some(HeaderName::from_bytes(h.as_bytes()).map_err(|_| "bad key_header")?),
            None => None,
        },
        prefix: string(m, "key_prefix")?.unwrap_or_default(),
    };
    if s.key.env.as_deref().is_some_and(|e| !valid_env_name(e)) {
        return Err("key_env is not an environment variable name".into());
    }
    if s.key.param.is_some() && s.key.header.is_some() {
        return Err("key_param and key_header are exclusive".into());
    }
    if s.needs_key && s.key.param.is_none() && s.key.header.is_none() {
        return Err("needs_key without key_param or key_header".into());
    }

    let vars = {
        let mut v = Vars::new();
        v.insert("lang", ctx.lang.to_string());
        v.insert(
            "server",
            ctx.server.map_or("https://server.invalid".into(), |u| {
                u.as_str().trim_end_matches('/').to_string()
            }),
        );
        for k in [
            "q", "n", "site", "name", "pkg", "eco", "ver", "num", "cve", "url",
        ] {
            v.insert(k, "x".into());
        }
        v
    };

    if let Some(r) = m.get("request") {
        for r in as_list(r) {
            s.requests.push(parse_request(r)?);
        }
    }
    let network = !matches!(s.kind, AdapterKind::Feeds | AdapterKind::Local);
    if network && s.requests.is_empty() {
        return Err("request is missing".into());
    }
    if !network && !s.requests.is_empty() {
        return Err(format!("kind {kind:?} takes no request"));
    }
    if s.requests.iter().any(|r| r.method == Method::POST) && s.kind != AdapterKind::Osv {
        return Err("only the osv kind may POST".into());
    }

    if let Some(r) = m.get("rate") {
        let rm = obj(
            r,
            "rate",
            &["host", "rps", "burst", "concurrency", "daily", "timeout_s"],
        )?;
        let host = string(rm, "host")?.ok_or("rate.host is missing")?;
        s.rate = Some(Rate {
            host: Template::parse(&host)?,
            rps: number(rm, "rps", 1.0)?.max(0.001),
            burst: number(rm, "burst", 1.0)? as u32,
            concurrency: number(rm, "concurrency", 1.0)? as u32,
            daily: number(rm, "daily", 0.0)? as u32,
            timeout: Duration::from_secs_f64(number(rm, "timeout_s", 6.0)?.clamp(1.0, 30.0)),
        });
    }

    for r in &s.requests {
        let url = r
            .url
            .render(&vars, None)
            .ok_or("the request url does not render")?;
        let url = Url::parse(&url).map_err(|e| format!("request url: {e}"))?;
        // \[A18\]: a `hae-search` on this machine is plain HTTP on loopback (WE11).
        let local_server =
            s.kind == AdapterKind::Remote && crate::adapters::remote::loopback(&url).is_some();
        if url.scheme() != "https" && !local_server {
            return Err("the request url is not https".into());
        }
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        match &s.rate {
            Some(rate) => {
                let rh = rate.host.render(&vars, None).unwrap_or_default();
                if !rh.eq_ignore_ascii_case(&host) {
                    return Err(format!("rate.host {rh} is not the request host {host}"));
                }
            }
            // `remote-index` has no fixed host: the gate takes the server's host with the defaults.
            None if s.kind == AdapterKind::Remote => {}
            None => return Err("rate is missing".into()),
        }
    }

    if s.kind.mapped() {
        let r = m.get("response").ok_or("response is missing")?;
        let rm = obj(
            r,
            "response",
            &[
                "items", "title", "url", "snippet", "date", "body", "licence", "also",
            ],
        )?;
        let list = |k: &str| -> Result<Vec<Template>, String> {
            strings(rm, k)?.iter().map(|t| Template::parse(t)).collect()
        };
        s.response = ResponseSpec {
            items: string(rm, "items")?.unwrap_or_default(),
            title: list("title")?,
            url: list("url")?,
            snippet: list("snippet")?,
            date: list("date")?,
            body: list("body")?,
            licence: list("licence")?,
            also: list("also")?,
        };
        if s.response.url.is_empty() {
            return Err("response.url is missing".into());
        }
    } else if m.contains_key("response") {
        return Err(format!("kind {kind:?} takes no response"));
    }

    if !boolean(m, "enabled", true)? {
        s.disabled = Some("enabled = false".into());
    }
    Ok(())
}

fn parse_request(v: &Value) -> Result<RequestSpec, String> {
    let m = obj(
        v,
        "request",
        &["when", "method", "url", "query", "extra_query", "headers"],
    )?;
    let when = match string(m, "when")? {
        Some(w) => Some(When::parse(&w).ok_or_else(|| format!("unknown when {w:?}"))?),
        None => None,
    };
    let method = match string(m, "method")?.as_deref() {
        None | Some("GET") => Method::GET,
        Some("POST") => Method::POST,
        Some(other) => return Err(format!("method {other:?}: only GET and POST")),
    };
    let url = Template::parse(&string(m, "url")?.ok_or("request.url is missing")?)?;
    let mut query = Vec::new();
    if let Some(q) = m.get("query") {
        let Value::Object(q) = q else {
            return Err("request.query must be a table".into());
        };
        for (k, v) in q {
            let v = v.as_str().ok_or("request.query values are strings")?;
            query.push((k.clone(), Template::parse(v)?));
        }
    }
    if let Some(Value::Array(extra)) = m.get("extra_query") {
        for pair in extra {
            match pair.as_array().map(Vec::as_slice) {
                Some([Value::String(k), Value::String(v)]) => {
                    query.push((k.clone(), Template::parse(v)?))
                }
                _ => return Err("extra_query holds [name, value] pairs".into()),
            }
        }
    }
    let mut headers = Vec::new();
    if let Some(h) = m.get("headers") {
        let Value::Object(h) = h else {
            return Err("request.headers must be a table".into());
        };
        for (k, v) in h {
            let name =
                HeaderName::from_bytes(k.as_bytes()).map_err(|_| format!("bad header {k}"))?;
            if FORBIDDEN_HEADERS.contains(&name.as_str()) {
                return Err(format!("a source may not set the header {name}"));
            }
            let value = v
                .as_str()
                .and_then(|v| HeaderValue::from_str(v).ok())
                .ok_or_else(|| format!("bad value for header {k}"))?;
            headers.push((name, value));
        }
    }
    Ok(RequestSpec {
        when,
        method,
        url,
        query,
        headers,
    })
}

fn parse_feed(v: &Value) -> Result<Feed, String> {
    let m = obj(v, "feed", &["url", "group", "lang"])?;
    let url = string(m, "url")?.ok_or("url is missing")?;
    let url = Url::parse(&url).map_err(|e| format!("{url}: {e}"))?;
    if url.scheme() != "https" {
        return Err(format!("{url} is not https"));
    }
    Ok(Feed {
        url,
        group: string(m, "group")?.ok_or("group is missing")?,
        lang: string(m, "lang")?.unwrap_or_else(|| "en".into()),
    })
}

fn parse_host(v: &Value) -> Result<DocsHost, String> {
    let m = obj(
        v,
        "host",
        &["names", "root", "index", "pattern", "ecosystem"],
    )?;
    let https = |s: String| -> Result<Url, String> {
        let u = Url::parse(&s).map_err(|e| format!("{s}: {e}"))?;
        if u.scheme() == "https" {
            Ok(u)
        } else {
            Err(format!("{s} is not https"))
        }
    };
    let names = strings(m, "names")?;
    if names.is_empty() {
        return Err("names is empty".into());
    }
    Ok(DocsHost {
        names,
        root: https(string(m, "root")?.ok_or("root is missing")?)?,
        index: string(m, "index")?.map(https).transpose()?,
        pattern: string(m, "pattern")?,
        ecosystem: string(m, "ecosystem")?,
    })
}

fn valid_lang(l: &str) -> bool {
    let mut parts = l.split('-');
    let primary = parts.next().unwrap_or("");
    (2..=3).contains(&primary.len())
        && primary.chars().all(|c| c.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn valid_env_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn toml_table(table: &toml_edit::Table) -> Value {
    Value::Object(
        table
            .iter()
            .filter_map(|(k, v)| Some((k.to_string(), toml_item(v)?)))
            .collect(),
    )
}

fn toml_item(item: &toml_edit::Item) -> Option<Value> {
    match item {
        toml_edit::Item::None => None,
        toml_edit::Item::Value(v) => Some(toml_value(v)),
        toml_edit::Item::Table(t) => Some(toml_table(t)),
        toml_edit::Item::ArrayOfTables(a) => Some(a.iter().map(toml_table).collect()),
    }
}

fn toml_value(v: &toml_edit::Value) -> Value {
    match v {
        toml_edit::Value::String(s) => Value::String(s.value().clone()),
        toml_edit::Value::Integer(i) => Value::from(*i.value()),
        toml_edit::Value::Float(f) => Value::from(*f.value()),
        toml_edit::Value::Boolean(b) => Value::Bool(*b.value()),
        toml_edit::Value::Datetime(d) => Value::String(d.value().to_string()),
        toml_edit::Value::Array(a) => a.iter().map(toml_value).collect(),
        toml_edit::Value::InlineTable(t) => Value::Object(
            t.iter()
                .map(|(k, v)| (k.to_string(), toml_value(v)))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(rps: f64, burst: u32) -> Rate {
        Rate {
            host: Template::parse("h").unwrap(),
            rps,
            burst,
            concurrency: 1,
            daily: 0,
            timeout: Duration::from_secs(6),
        }
    }

    /// §5.2: arXiv's one request per 3 s, on the paused clock, with the rate the registry ships.
    #[tokio::test(start_paused = true)]
    async fn arxiv_three_second_spacing_on_the_paused_clock() {
        let reg = Registry::default();
        let r = reg.get("arxiv").unwrap().rate.clone().unwrap();
        let gate = Arc::new(Gate::new(&r));
        let t0 = Instant::now();
        let far = t0 + Duration::from_secs(60);
        let mut at = Vec::new();
        for _ in 0..4 {
            drop(gate.acquire(far).await.unwrap());
            at.push(Instant::now() - t0);
        }
        assert_eq!(at[0], Duration::ZERO);
        for w in at.windows(2) {
            assert!(w[1] - w[0] >= Duration::from_millis(2999), "{at:?}");
            assert!(w[1] - w[0] < Duration::from_millis(3100), "{at:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn gate_burst_then_interval_and_deadline_refuses_without_reserving() {
        let gate = Arc::new(Gate::new(&rate(0.1667, 3)));
        let t0 = Instant::now();
        let far = t0 + Duration::from_secs(600);
        for _ in 0..3 {
            drop(gate.acquire(far).await.unwrap());
        }
        assert!(Instant::now() - t0 < Duration::from_millis(10));
        // the fourth would wait about 6 s: a 1 s deadline refuses it at once
        let e = gate
            .acquire(Instant::now() + Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(e.contains("rate limit"), "{e}");
        assert!(Instant::now() - t0 < Duration::from_millis(10));
        drop(gate.acquire(far).await.unwrap());
        let waited = Instant::now() - t0;
        assert!(
            waited >= Duration::from_secs(5) && waited < Duration::from_secs(7),
            "{waited:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn gate_daily_cap() {
        let mut r = rate(1000.0, 10);
        r.daily = 2;
        let gate = Arc::new(Gate::new(&r));
        let far = Instant::now() + Duration::from_secs(60);
        drop(gate.acquire(far).await.unwrap());
        drop(gate.acquire(far).await.unwrap());
        assert!(gate.acquire(far).await.unwrap_err().contains("daily"));
    }

    /// 3 failures in a row → skipped for 15 minutes; a success in between resets the count.
    #[tokio::test(start_paused = true)]
    async fn three_failures_skip_fifteen_minutes() {
        let reg = Registry::default();
        reg.record_failure("crates");
        reg.record_failure("crates");
        reg.record_success("crates");
        reg.record_failure("crates");
        assert!(reg.usable("crates").is_ok());
        reg.record_failure("crates");
        reg.record_failure("crates");
        assert!(
            reg.usable("crates")
                .unwrap_err()
                .contains("3 failures in a row")
        );
        tokio::time::advance(FAILURE_SKIP - Duration::from_secs(1)).await;
        assert!(reg.usable("crates").is_err());
        tokio::time::advance(Duration::from_secs(2)).await;
        assert!(reg.usable("crates").is_ok());
    }

    #[test]
    fn languages() {
        for ok in ["en", "de", "pt-br", "zh-hans"] {
            assert!(valid_lang(ok), "{ok}");
        }
        for bad in ["", "e", "english", "en.evil.com", "en/x", "x-"] {
            assert!(!valid_lang(bad), "{bad}");
        }
        let reg = Registry::load(&RegistryOptions {
            lang: Some("evil.example/x".into()),
            ..Default::default()
        });
        assert_eq!(reg.lang, "en");
    }
}
