//! The orchestration (§2.1, §3.8-§3.10; WE9): `Web::plan` over the registry wrapped by the allow/deny lists,
//! `Web::search` (fan-out ≤ 6 sources, discovery, local index, fuse, read, rank), `Web::fetch` (one page,
//! framed), the URL provenance guard (S13), the secret filter on URLs (S14/S19), the counters (S20) and the
//! index record rule (WE8's exchange rows, `response_recordable`).
//!
//! Every text the model sees leaves through `SearchResult::render` / `FetchResult::render` (WE7): nothing here
//! formats page text.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::join_all;
use hae_net::{Accept, CallId, Net, NetError, RedirectPolicy, Refusal, Request, Role};
use url::Url;

use crate::adapters::{Hit, Package, SourceError, SourceQuery};
use crate::discover::{Budget, LINK_SOURCE, follow_links};
use crate::extract::{self, Extracted, Input};
use crate::injection::clean_line;
use crate::planner::{self, Catalog, DISCOVERY, LOCAL_INDEX, PlanCtx, REMOTE_INDEX};
use crate::rank::{self, SourceList, canonical_key, source_weight};
use crate::registry::{DocsHost, Registry, RegistryOptions};
use crate::result::{Coverage, Outcome, ResultItem, url_line};
use crate::{
    CallCtx, DateTime, FetchArgs, FetchRefused, FetchResult, Format, Index, Page, Passage, Plan,
    QueryRefused, SearchArgs, SearchResult, Web, WebConfig, secrets,
};

/// S20: page reads per `web_search`.
pub const MAX_READS: usize = 8;
/// S20: requests in all per `web_search` (counted from the request log, `robots.txt` included).
pub const MAX_REQUESTS: usize = 40;
/// §3.9: each source answers within this, or it is named as failed.
pub const SOURCE_TIMEOUT: Duration = Duration::from_secs(6);
/// A page read of the read phase.
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// §2.3: a stored copy is used for the read phase when at most this old.
pub const INDEX_FRESH: chrono::TimeDelta = chrono::TimeDelta::days(7);
/// S13 \[A8\]: a host label this long, or more labels than this, is a possible channel.
pub const LONG_LABEL: usize = 24;
pub const MAX_LABELS: usize = 4;
/// S13: a path longer than this is a possible channel.
pub const LONG_PATH: usize = 200;
/// `webfetch`'s refusal when the page is a JavaScript shell after every fallback (§1.1).
pub const NEEDS_JS: &str = "this page needs JavaScript; see https://github.com/rpribau/Haecceity/blob/main/docs/MCP.md for the browser preset";
/// S15: `/web off` or `web.enabled: false`.
pub const WEB_OFF: &str = "web is off (/web on for this chat, or Settings › Web in the web page)";

/// WE8's exchange-level record rows (§3.11, §4.4): only a 2xx answer without `Cache-Control: no-store`, fetched
/// without a source key, may reach `Index::record`. `hae_index::policy::response_recordable` is this
/// function (one rule, one place: `hae-index` depends on this crate, not the other way).
pub fn response_recordable(status: u16, no_store: bool, sent_source_key: bool) -> bool {
    (200..300).contains(&status) && !no_store && !sent_source_key
}

/// What the engine remembers per session (a subagent counts under its parent's id).
#[derive(Debug, Default)]
pub(crate) struct SessionState {
    enabled: Option<bool>,
    searches: u32,
    turn_searches: u32,
    turn_fetches: u32,
    /// S13: exact URLs the engine showed (ranked results, links of pages read from a URL the model did not
    /// shape) or that the person typed, by [`seen_key`]. A source or a page chose these, so they carry no data the
    /// model chose. A redirect target never lands here (T45-033).
    seen: HashSet<String>,
    /// S13, reading and sending: hosts the person typed in their own message or approved in an unseen ask
    /// (T45-026), by [`host_key`]. Nothing a page says lands here.
    trusted_hosts: HashSet<String>,
}

/// The key of the seen-host set: lower case, no trailing dot.
fn host_key(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
}

/// S13 \[A8\]: a host that could carry data to its authoritative DNS server: a label of 24+ characters or more
/// than 4 labels.
pub fn odd_host(host: &str) -> bool {
    let labels: Vec<&str> = host.trim_end_matches('.').split('.').collect();
    labels.len() > MAX_LABELS || labels.iter().any(|l| l.chars().count() >= LONG_LABEL)
}

/// S13: the shapes that can carry data out: a query string, a fragment with `=`, a path over 200 characters,
/// or an odd host.
pub fn unseen_shape(url: &Url) -> bool {
    url.query().is_some()
        || url.fragment().is_some_and(|f| f.contains('='))
        || url.path().chars().count() > LONG_PATH
        || url.host_str().is_some_and(odd_host)
}

/// The target of an S12 refusal line (`redirected to <url>; …`).
fn redirect_target(line: &str) -> Option<Url> {
    line.strip_prefix("redirected to ")
        .and_then(|r| r.split(';').next())
        .and_then(|u| Url::parse(u).ok())
}

/// The key of the seen-URL set: the URL without its fragment.
fn seen_key(url: &Url) -> String {
    let mut u = url.clone();
    u.set_fragment(None);
    u.to_string()
}

/// The registry as the planner sees it, with the allow/deny lists applied (S16): a source whose hosts fall
/// outside them is skipped with the reason, so the coverage line names it.
struct Listed<'a> {
    registry: &'a Registry,
    cfg: &'a WebConfig,
}

fn host_refusal(cfg: &WebConfig, host: &str) -> Option<String> {
    if cfg.deny.matches(host, None) {
        Some(format!("{host} is on your deny list"))
    } else if !cfg.allow.0.is_empty() && !cfg.allow.matches(host, None) {
        Some(format!("{host} is not on the allow list"))
    } else {
        None
    }
}

impl Catalog for Listed<'_> {
    fn source_hosts(&self, source: &str, lang: &str) -> Result<Vec<String>, String> {
        let hosts = self.registry.source_hosts(source, lang)?;
        match hosts.iter().find_map(|h| host_refusal(self.cfg, h)) {
            Some(why) => Err(why),
            None => Ok(hosts),
        }
    }

    fn docs_hosts(&self) -> &[DocsHost] {
        Catalog::docs_hosts(self.registry)
    }
}

/// One URL's facts from the source that gave it.
#[derive(Debug, Clone)]
struct Info {
    title: String,
    snippet: Option<String>,
    date: Option<DateTime>,
    body: Option<String>,
    licence: Option<String>,
    source: String,
    primary: bool,
}

/// The live page reads of one search.
#[derive(Debug, Default)]
struct Reads {
    /// Reads tried (S20: at most [`MAX_READS`]).
    count: usize,
    /// Pages read, by the host that served them.
    hosts: HashMap<String, usize>,
}

/// How the refusal line of [`NetError::RateLimited`] starts.
const RATE_LIMITED: &str = "rate-limited by ";

/// OSV's ecosystem name for the planner's.
fn osv_ecosystem(eco: &str) -> Option<&'static str> {
    Some(match eco {
        "rust" => "crates.io",
        "python" => "PyPI",
        "javascript" => "npm",
        "go" => "Go",
        "ruby" => "RubyGems",
        "java" => "Maven",
        "php" => "Packagist",
        "dotnet" => "NuGet",
        "elixir" => "Hex",
        "dart" => "Pub",
        _ => return None,
    })
}

/// The one-line `webfetch` refusal of §1.1 for a fetcher error; network text through `clean_line`.
pub fn refusal_line(e: &NetError) -> String {
    let c = |s: &str| clean_line(s, 120);
    match e {
        NetError::Refused(r) => match r {
            Refusal::Denied(_)
            | Refusal::NotAllowed(_)
            | Refusal::Unresolved(_)
            | Refusal::ContentType(_) => c(&r.to_string()),
            other => format!("refused: {}", c(&other.to_string())),
        },
        NetError::Robots { host, path } => format!(
            "blocked by robots.txt: {} asks bots not to fetch {}",
            c(host),
            c(path)
        ),
        NetError::Signals(_) => {
            "the site asks that its pages not be used as AI input (Content-Signal ai-input=no)"
                .into()
        }
        NetError::Blocked { .. } => {
            "blocked by the site's bot protection; not retried. Open it in a browser.".into()
        }
        NetError::RateLimited { host, retry_after } => format!(
            "{RATE_LIMITED}{}; try again after {} s",
            c(host),
            retry_after.as_secs().max(1)
        ),
        NetError::Redirected { to } => format!(
            "redirected to {}; call webfetch again with that URL to follow",
            url_line(to)
        ),
        NetError::TooLarge => "the page is over the size cap; not read".into(),
        NetError::Timeout => "timed out; the site did not answer in time".into(),
        NetError::Http { status } => format!("the site answered HTTP {status}"),
        NetError::Io(e) => c(e),
    }
}

/// What `hae web sources --check` says of one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// Answered (with results or none).
    Ok,
    /// Asked and failed: a refused probe, a failed answer, a broken mapping, or no route to the host.
    Fail(String),
    /// No answer within `SOURCE_TIMEOUT`: slow, not a failure of the source's shape.
    Slow,
    /// Not asked: off, unkeyed, in backoff, refused by the lists, or the local index. Never about the probe's input.
    Skipped(String),
}

impl Web {
    pub fn new(
        net: Arc<Net>,
        cfg: WebConfig,
        index: Option<Arc<dyn Index>>,
    ) -> anyhow::Result<Web> {
        let registry = Registry::load(&RegistryOptions {
            user_dir: cfg.user_sources_dir.clone(),
            overrides: cfg.overrides.clone(),
            server: cfg.server.clone(),
            server_key_env: cfg.server_key_env.clone(),
            lang: cfg.lang.clone(),
            api_docs_basis: cfg.api_docs_basis,
        });
        Ok(Web {
            net,
            registry,
            index,
            cfg,
            discovery: crate::discover::Discovery::new(),
            sessions: Default::default(),
            pdf: extract::PdfRunner::default(),
        })
    }

    /// Startup warnings of the registry (disabled entries, ignored overrides).
    pub fn warnings(&self) -> &[String] {
        self.registry.warnings()
    }

    pub fn net(&self) -> &Arc<Net> {
        &self.net
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn index(&self) -> Option<&Arc<dyn Index>> {
        self.index.as_ref()
    }

    pub fn config(&self) -> &WebConfig {
        &self.cfg
    }

    fn session<R>(&self, session: &str, f: impl FnOnce(&mut SessionState) -> R) -> R {
        let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        f(map.entry(session.to_owned()).or_default())
    }

    /// No network; `Plan::hosts()` feeds the permission ask.
    pub fn plan(&self, args: &SearchArgs) -> Result<Plan, QueryRefused> {
        let lang = self.registry.lang.clone();
        let ctx = PlanCtx {
            lang: &lang,
            key_values: &self.cfg.key_values,
            local_index: self.index.is_some(),
            remote_index: self.cfg.server.is_some(),
            year: chrono::Datelike::year(&chrono::Utc::now()),
        };
        let listed = Listed {
            registry: &self.registry,
            cfg: &self.cfg,
        };
        let mut plan = planner::plan(args, &ctx, &listed)?;
        // Discovery roots and named pages outside the lists are not contacted (S16).
        let cfg = &self.cfg;
        plan.discover.retain(|t| {
            let why = t.root.host_str().and_then(|h| host_refusal(cfg, h));
            if let Some(why) = &why {
                plan.coverage.push(Coverage {
                    source: format!("{DISCOVERY}:{}", t.root.host_str().unwrap_or("")),
                    outcome: Outcome::Skipped(why.clone()),
                });
            }
            why.is_none()
        });
        plan.pages
            .retain(|u| u.host_str().is_some_and(|h| host_refusal(cfg, h).is_none()));
        if plan.discover.is_empty() {
            plan.sources.retain(|s| s != DISCOVERY);
        }
        let mut hosts: Vec<String> = plan
            .hosts
            .iter()
            .filter(|h| host_refusal(cfg, h).is_none())
            .cloned()
            .collect();
        if !self.cfg.api_docs_basis {
            hosts.extend(
                self.substitutes(&plan)
                    .iter()
                    .filter_map(|u| u.host_str().map(str::to_owned)),
            );
            hosts.sort();
            hosts.dedup();
        }
        plan.hosts = hosts;
        Ok(plan)
    }

    /// Q15 "no" (WE5's note): the page reads that stand in for the six `api_docs` sources when the plan wanted
    /// them: the PyPI project page, `arxiv.org/abs` pages, the exact `/wiki/<Title>` read.
    fn substitutes(&self, plan: &Plan) -> Vec<Url> {
        let skipped = |id: &str| {
            plan.coverage
                .iter()
                .any(|c| c.source == id && matches!(c.outcome, Outcome::Skipped(_)))
        };
        let mut out = Vec::new();
        if skipped("pypi") {
            for name in plan.signals.packages.iter().take(3) {
                out.extend(Url::parse(&format!("https://pypi.org/project/{name}/")).ok());
            }
        }
        if skipped("arxiv") {
            for id in arxiv_ids(&plan.query).into_iter().take(3) {
                out.extend(Url::parse(&format!("https://arxiv.org/abs/{id}")).ok());
            }
        }
        if skipped("wikipedia") {
            let title = wiki_title(&plan.query);
            if !title.is_empty() {
                let lang = &self.registry.lang;
                out.extend(Url::parse(&format!("https://{lang}.wikipedia.org/wiki/{title}")).ok());
            }
        }
        out.retain(|u| {
            u.host_str()
                .is_some_and(|h| host_refusal(&self.cfg, h).is_none())
        });
        out
    }

    /// S15: whether the tools are offered to `session` (`/web on|off`, else `web.enabled`).
    pub fn enabled(&self, session: &str) -> bool {
        self.session(session, |s| s.enabled)
            .unwrap_or(self.cfg.enabled)
    }

    /// `/web on|off` for one session.
    pub fn set_enabled(&self, session: &str, on: bool) {
        self.session(session, |s| s.enabled = Some(on));
    }

    /// A new turn of `session`: the per-turn counters start again (S20).
    pub fn new_turn(&self, session: &str) {
        self.session(session, |s| {
            s.turn_searches = 0;
            s.turn_fetches = 0;
        });
    }

    /// S20: one `web_search` of the model; `Err` is the line the model gets.
    pub fn take_search(&self, session: &str) -> Result<(), String> {
        let (turn, total) = (self.cfg.searches_per_turn, self.cfg.searches_per_session);
        self.session(session, |s| {
            if s.turn_searches >= turn {
                return Err(format!(
                    "limit reached: {turn} web searches this turn; answer with what you have"
                ));
            }
            if s.searches >= total {
                return Err(format!(
                    "limit reached: {total} web searches this session; answer with what you have"
                ));
            }
            s.turn_searches += 1;
            s.searches += 1;
            Ok(())
        })
    }

    /// S20: one `webfetch` of the model.
    pub fn take_fetch(&self, session: &str) -> Result<(), String> {
        let turn = self.cfg.fetches_per_turn;
        self.session(session, |s| {
            if s.turn_fetches >= turn {
                return Err(format!(
                    "limit reached: {turn} page fetches this turn; answer with what you have"
                ));
            }
            s.turn_fetches += 1;
            Ok(())
        })
    }

    /// S13: the engine showed this exact URL (a ranked result, a link of a page read). The URL only: neither a
    /// page nor a result makes its host seen (T45-026, T45-032).
    pub fn mark_seen(&self, session: &str, url: &Url) {
        self.session(session, |s| {
            s.seen.insert(seen_key(url));
        });
    }

    /// S13: the person typed this host in their own message (or a `/web` command), or approved an ask that
    /// named it with the unseen marker: a query may go there (T45-026).
    pub fn mark_trusted(&self, session: &str, host: &str) {
        self.session(session, |s| {
            s.trusted_hosts.insert(host_key(host));
        });
    }

    /// S13: every host the person wrote in `text`, their own message (a URL's host, a `site:` token, a bare
    /// host as the planner reads one), is trusted ([`mark_trusted`](Self::mark_trusted)).
    pub fn note_typed(&self, session: &str, text: &str) {
        for h in planner::typed_hosts(text) {
            self.mark_trusted(session, &h);
        }
    }

    /// S13 (T45-033): `url` has a shape that can carry data ([`unseen_shape`]) and was not shown or typed as is in
    /// this session, so the model may have chosen that data. A page read from such a URL may echo it, in a link or
    /// a redirect, so neither is seen.
    fn model_shaped(&self, session: &str, url: &Url) -> bool {
        unseen_shape(url) && !self.session(session, |s| s.seen.contains(&seen_key(url)))
    }

    /// S13, the reading rule (T45-026, T45-032): true when a GET of `url` (`webfetch`, a page a query names) could
    /// carry model-chosen data to something the person has not seen, so the ask must carry
    /// [`WEBFETCH_UNSEEN`](hae_protocol::WEBFETCH_UNSEEN) (which `UNATTENDED` refuses under `--auto`). With no
    /// ask the model reads: a URL with no data shape (T45-010's limit); the exact URL a ranked result showed, or
    /// the person typed or approved; any URL on a registry host (the hosts the adapters build requests to); any
    /// URL on a host the person typed or approved. A host that only appeared in a result, an index entry or a
    /// package's homepage lends nothing to other URLs on it.
    pub fn reads_unseen(&self, session: &str, url: &Url) -> bool {
        let host = url.host_str().map(host_key);
        self.model_shaped(session, url)
            && !host.as_deref().is_some_and(|h| self.registry.knows_host(h))
            && !host
                .as_ref()
                .is_some_and(|h| self.session(session, |s| s.trusted_hosts.contains(h)))
    }

    /// S13, the sending rule (T45-010, T45-024, T45-026): true when the query (the model's text) would go to
    /// `host` (a planned source, the `site` argument, a `site:` token, a bare host or a URL's origin in the
    /// query, any discovery root) and the person has not chosen that host: it could carry data to its DNS
    /// server (\[A8\]), or it is neither a registry host (sources, feeds, docs hosts, the configured server) nor a
    /// host the person typed in their own message or approved in an unseen ask. A host learned from page
    /// content (a link, a redirect target, a result, a canonical, a feed) never counts.
    pub fn sends_unseen(&self, session: &str, host: &str) -> bool {
        let key = host_key(host);
        odd_host(&key)
            || !(self.registry.knows_host(&key)
                || self.session(session, |s| s.trusted_hosts.contains(&key)))
    }

    /// S13 for a `webfetch` URL: [`reads_unseen`](Self::reads_unseen) of the URL as typed.
    pub fn needs_unseen_ask(&self, session: &str, url: &Url) -> bool {
        self.reads_unseen(session, url)
    }

    /// S13 for a search: every page the query names, and every host the plan sends the query to or discovers on
    /// (the planner lists them all in `hosts`, the dialog's `contacts:` line), through the one rule.
    pub fn search_needs_unseen_ask(&self, session: &str, plan: &Plan) -> bool {
        plan.pages.iter().any(|u| self.reads_unseen(session, u))
            || plan
                .hosts()
                .iter()
                .chain(plan.signals.site.as_ref())
                .any(|h| self.sends_unseen(session, h))
    }

    /// S14/S19: the refusal line when `text` (a query, a whole URL with its host) holds a secret.
    pub fn refuse_secret(&self, text: &str) -> Option<String> {
        secrets::scan(text, &self.cfg.key_values).map(secrets::refusal_line)
    }

    /// S19 for a URL: as typed and as parsed (parsing lower-cases the host, so a key written as a host label
    /// keeps its case only as typed; T45-014's limit).
    pub fn refuse_secret_url(&self, typed: &str) -> Option<String> {
        self.refuse_secret(typed).or_else(|| {
            Url::parse(typed.trim())
                .ok()
                .and_then(|u| self.refuse_secret(u.as_str()))
        })
    }

    fn requests_of(&self, call: &str) -> Vec<hae_net::LogEntry> {
        self.net
            .log()
            .recent()
            .into_iter()
            .filter(|e| e.call.as_deref() == Some(call))
            .collect()
    }

    fn source_query(&self, plan: &Plan, id: &str, call: &CallId) -> SourceQuery {
        let sig = &plan.signals;
        SourceQuery {
            text: plan.query_for(id).to_owned(),
            n: plan.max_results,
            lang: Some(self.registry.lang.clone()),
            stack_site: plan.stackexchange_site.clone(),
            names: sig.packages.iter().take(3).cloned().collect(),
            package: sig.packages.first().and_then(|name| {
                Some(Package {
                    ecosystem: osv_ecosystem(sig.ecosystem.as_deref()?)?.to_owned(),
                    name: name.clone(),
                    version: None,
                })
            }),
            cve: sig.cves.first().cloned(),
            rfc: sig.rfcs.first().copied(),
            recent: plan.recency_boost,
            url: sig.urls.first().and_then(|u| Url::parse(u).ok()),
            feed_groups: plan.feed_groups.clone(),
            no_read: !plan.read,
            call: Some(call.clone()),
        }
    }

    fn docs_host(&self, url: &Url) -> bool {
        let host = url.host_str().unwrap_or("");
        self.registry
            .docs_hosts()
            .iter()
            .any(|d| d.root.host_str() == Some(host))
    }

    /// Never fails: failures go in the coverage.
    pub async fn search(&self, plan: Plan, ctx: &CallCtx) -> SearchResult {
        let started = Instant::now();
        let call = CallId {
            session: ctx.session.clone(),
            call: ctx.call.clone(),
        };
        let now = chrono::Utc::now();
        let mut coverage = plan.coverage.clone();
        let mut lists: Vec<SourceList> = Vec::new();
        let mut info: HashMap<String, Info> = HashMap::new();
        let note = |info: &mut HashMap<String, Info>, url: &Url, i: Info| {
            info.entry(canonical_key(url)).or_insert(i);
        };
        let first_network = plan
            .sources
            .iter()
            .find(|s| !matches!(s.as_str(), LOCAL_INDEX | REMOTE_INDEX))
            .cloned();
        let (mut attempted, mut offline) = (0u32, 0u32);

        // 1. Registry sources, concurrently, each within its deadline.
        let ids: Vec<&String> = plan
            .sources
            .iter()
            .filter(|s| !matches!(s.as_str(), LOCAL_INDEX | DISCOVERY))
            .collect();
        let answers = join_all(ids.iter().map(|id| {
            let q = self.source_query(&plan, id, &call);
            async move {
                let r =
                    tokio::time::timeout(SOURCE_TIMEOUT, self.registry.query(&self.net, id, &q))
                        .await;
                (id.as_str(), r)
            }
        }))
        .await;
        for (id, r) in answers {
            let hits: Vec<Hit> = match r {
                Ok(Ok(h)) => {
                    attempted += 1;
                    h
                }
                Ok(Err(e)) => {
                    if !matches!(e, SourceError::Skipped(_)) {
                        attempted += 1;
                    }
                    offline += u32::from(matches!(e, SourceError::Offline(_)));
                    coverage.push(Coverage {
                        source: id.to_owned(),
                        outcome: e.outcome(),
                    });
                    continue;
                }
                Err(_) => {
                    attempted += 1;
                    coverage.push(Coverage {
                        source: id.to_owned(),
                        outcome: Outcome::Failed("no answer within 6 s".into()),
                    });
                    continue;
                }
            };
            coverage.push(Coverage {
                source: id.to_owned(),
                outcome: if hits.is_empty() {
                    Outcome::NoResult
                } else {
                    Outcome::Results(hits.len() as u32)
                },
            });
            let licence = self.registry.get(id).and_then(|s| s.licence.clone());
            let mut urls = Vec::new();
            for h in &hits {
                urls.push(h.url.clone());
                note(
                    &mut info,
                    &h.url,
                    Info {
                        title: h.title.clone(),
                        snippet: h.snippet.clone(),
                        date: h.date,
                        body: h.body.clone(),
                        licence: h.licence.clone().or_else(|| licence.clone()),
                        source: id.to_owned(),
                        primary: self.docs_host(&h.url),
                    },
                );
            }
            for h in &hits {
                for a in &h.also {
                    urls.push(a.clone());
                    note(
                        &mut info,
                        a,
                        Info {
                            title: h.title.clone(),
                            snippet: None,
                            date: None,
                            body: None,
                            licence: None,
                            source: id.to_owned(),
                            primary: true,
                        },
                    );
                }
            }
            let docs = urls.first().is_some_and(|u| self.docs_host(u));
            lists.push(SourceList {
                source: id.to_owned(),
                weight: source_weight(plan.class, id, first_network.as_deref() == Some(id), docs),
                urls,
            });
        }

        // 2. Discovery on the named or inferred hosts (one budget for the call).
        if !plan.discover.is_empty() {
            let budget = Budget::default();
            let want = usize::from(plan.max_results);
            let mut found = 0u32;
            for target in &plan.discover {
                attempted += 1;
                let cands = self
                    .discovery
                    .run(
                        &self.net,
                        target,
                        &plan.query,
                        want,
                        &budget,
                        Some(call.clone()),
                    )
                    .await;
                found += cands.len() as u32;
                let mut urls = Vec::new();
                for c in cands {
                    note(
                        &mut info,
                        &c.url,
                        Info {
                            title: c.title.clone(),
                            snippet: c.snippet.clone(),
                            date: c.date,
                            body: None,
                            licence: None,
                            source: DISCOVERY.into(),
                            primary: true,
                        },
                    );
                    urls.push(c.url);
                }
                lists.push(SourceList {
                    source: DISCOVERY.into(),
                    weight: source_weight(
                        plan.class,
                        DISCOVERY,
                        first_network.as_deref() == Some(DISCOVERY),
                        true,
                    ),
                    urls,
                });
            }
            coverage.push(Coverage {
                source: DISCOVERY.into(),
                outcome: if found == 0 {
                    Outcome::NoResult
                } else {
                    Outcome::Results(found)
                },
            });
        }

        // 3. The local index (no network); a host on the deny list never comes back (WE8 deviation 5).
        if let (Some(index), true) = (&self.index, plan.sources.iter().any(|s| s == LOCAL_INDEX)) {
            let hits: Vec<_> = index
                .search(&plan.index_query())
                .into_iter()
                .filter(|h| {
                    h.url
                        .host_str()
                        .is_some_and(|host| host_refusal(&self.cfg, host).is_none())
                })
                .collect();
            coverage.push(Coverage {
                source: LOCAL_INDEX.into(),
                outcome: if hits.is_empty() {
                    Outcome::NoResult
                } else {
                    Outcome::Results(hits.len() as u32)
                },
            });
            let mut urls = Vec::new();
            for h in hits {
                note(
                    &mut info,
                    &h.url,
                    Info {
                        title: h.title.clone(),
                        snippet: None,
                        date: h.published,
                        body: None,
                        licence: None,
                        source: LOCAL_INDEX.into(),
                        primary: false,
                    },
                );
                urls.push(h.url);
            }
            lists.push(SourceList {
                source: LOCAL_INDEX.into(),
                weight: source_weight(plan.class, LOCAL_INDEX, false, false),
                urls,
            });
        }

        // 4. Pages the query names, and the Q15 substitutes.
        let mut pages = plan.pages.clone();
        if !self.cfg.api_docs_basis {
            pages.extend(self.substitutes(&plan));
        }
        if !pages.is_empty() {
            for u in &pages {
                note(
                    &mut info,
                    u,
                    Info {
                        title: String::new(),
                        snippet: None,
                        date: None,
                        body: None,
                        licence: None,
                        source: "page".into(),
                        primary: true,
                    },
                );
            }
            lists.insert(
                0,
                SourceList {
                    source: "page".into(),
                    weight: rank::W_FIRST,
                    urls: pages,
                },
            );
        }

        // 5. Fuse, then read the best pages.
        let fused = rank::fuse(&lists);
        let consider = (usize::from(plan.max_results) * 2).max(MAX_READS);
        let mut candidates: Vec<rank::Candidate> = Vec::new();
        let mut read_pages: Vec<Page> = Vec::new();
        let mut seen_urls: HashSet<Url> = HashSet::new();
        let mut reads = Reads::default();
        // S16 (T45-019): a host the lists refuse never comes back, whichever source named it.
        let listed = |u: &Url| {
            u.host_str()
                .is_some_and(|h| host_refusal(&self.cfg, h).is_none())
        };
        for f in fused.iter().filter(|f| listed(&f.url)).take(consider) {
            seen_urls.insert(f.url.clone());
            let i = info.get(&canonical_key(&f.url)).cloned();
            let (cand, page) = self
                .candidate(
                    &plan,
                    &call,
                    &f.url,
                    f.score,
                    i,
                    &mut reads,
                    now,
                    &mut coverage,
                )
                .await;
            read_pages.extend(page);
            candidates.extend(cand);
        }
        // §3.8 bounded link-following: only links whose anchor text shares query terms, depth 1.
        if plan.read && reads.count < MAX_READS {
            let refs: Vec<&Page> = read_pages.iter().collect();
            let links = follow_links(&refs, &plan.query, &seen_urls);
            for c in links
                .into_iter()
                .filter(|c| listed(&c.url))
                .take(MAX_READS - reads.count)
            {
                let i = Info {
                    title: c.title.clone(),
                    snippet: None,
                    date: None,
                    body: None,
                    licence: None,
                    source: LINK_SOURCE.into(),
                    primary: false,
                };
                let (cand, _) = self
                    .candidate(
                        &plan,
                        &call,
                        &c.url,
                        0.0,
                        Some(i),
                        &mut reads,
                        now,
                        &mut coverage,
                    )
                    .await;
                candidates.extend(cand);
            }
        }

        let results = rank::rank(
            &plan.query,
            plan.class,
            now,
            candidates,
            usize::from(plan.max_results),
        );
        // S13: what the engine showed, and the links of the pages it showed, are seen as exact URLs; no host is
        // (T45-032). A page the query names with a data shape was shaped by the model: neither it nor its links
        // (dropped in `candidate`) are seen (T45-033).
        for r in &results {
            if r.source != "page" || !unseen_shape(&r.url) {
                self.mark_seen(&ctx.session, &r.url);
            }
            if let Some(p) = read_pages.iter().find(|p| p.url == r.url) {
                for l in &p.links {
                    self.mark_seen(&ctx.session, l);
                }
            }
        }
        let log = self.requests_of(&ctx.call);
        let hosts: HashSet<&str> = log.iter().map(|e| e.host.as_str()).collect();
        // [A10]: every source that was asked failed at DNS or connect.
        let offline = results.is_empty() && attempted > 0 && offline == attempted;
        SearchResult {
            query: plan.query.clone(),
            class: serde_json::to_value(plan.class)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default(),
            results,
            coverage,
            requests: log.len() as u32,
            hosts: hosts.len() as u32,
            elapsed: started.elapsed(),
            offline,
            error: None,
        }
    }

    /// One fused URL as a ranking candidate: the source's own body, a fresh index copy, a live read (within the
    /// read and request caps, when `plan.read`), or the snippet. Returns the page read live, for link-following.
    /// A page the query names is model-typed: a redirect off its host is not followed (S12, T45-010) and goes in
    /// `coverage` with its target.
    #[allow(clippy::too_many_arguments)]
    async fn candidate(
        &self,
        plan: &Plan,
        call: &CallId,
        url: &Url,
        fused: f64,
        info: Option<Info>,
        reads: &mut Reads,
        now: DateTime,
        coverage: &mut Vec<Coverage>,
    ) -> (Option<rank::Candidate>, Option<Page>) {
        let info = info.unwrap_or(Info {
            title: String::new(),
            snippet: None,
            date: None,
            body: None,
            licence: None,
            source: "page".into(),
            primary: false,
        });
        let mut item = ResultItem {
            url: url.clone(),
            title: info.title.clone(),
            host: url.host_str().unwrap_or("").to_owned(),
            date: info.date,
            fetched: None,
            source: info.source.clone(),
            licence: info.licence.clone(),
            passages: Vec::new(),
        };
        let mut live = None;
        if let Some(body) = &info.body {
            item.passages = passages_of(url, body, now);
            item.fetched = Some(now);
        } else if plan.read {
            // T45-011: only a copy fetched from the cited URL's own host.
            let stored = self
                .index
                .as_ref()
                .and_then(|i| i.get(url))
                .filter(|p| crate::index::same_host(&p.url, url));
            match stored.filter(|p| now - p.fetched <= INDEX_FRESH) {
                Some(p) => {
                    item.passages = passages_of(url, &p.markdown, p.fetched);
                    if item.title.is_empty() {
                        item.title = p.title.clone();
                    }
                    item.fetched = Some(p.fetched);
                }
                None if reads.count < MAX_READS
                    && self.requests_of(&call.call).len() < MAX_REQUESTS - 2 =>
                {
                    reads.count += 1;
                    let named = plan.pages.contains(url);
                    // T45-033: a page read from a URL the model shaped may echo that data in its links.
                    let echo = named && self.model_shaped(&call.session, url);
                    let redirects = if named {
                        RedirectPolicy::ReturnCrossHost
                    } else {
                        RedirectPolicy::FollowChecked
                    };
                    match self
                        .read(
                            url,
                            &info.source,
                            Some(call.clone()),
                            READ_TIMEOUT,
                            redirects,
                        )
                        .await
                    {
                        Err(line) if named && redirect_target(&line).is_some() => {
                            // As for `webfetch`: the target is not seen (T45-033); a fetch of it is read anew.
                            coverage.push(Coverage {
                                source: "page".into(),
                                outcome: Outcome::Skipped(line),
                            });
                        }
                        Err(line) => {
                            if let Some(c) = self.one_page_of(url, &line, reads).await
                                && !coverage.contains(&c)
                            {
                                coverage.push(c);
                            }
                        }
                        Ok(x) => {
                            if let Some(h) = x.page.url.host_str() {
                                *reads.hosts.entry(h.to_owned()).or_default() += 1;
                            }
                            // T45-011: the text is cited under the URL of the host that served it.
                            if !crate::index::same_host(&x.page.url, url) {
                                item.host = x.page.url.host_str().unwrap_or("").to_owned();
                                item.url = x.page.url.clone();
                            }
                            item.passages = crate::passages::passages(&x.blocks);
                            if item.title.is_empty() || info.source == LINK_SOURCE {
                                item.title = x.page.title.clone();
                            }
                            item.date = item.date.or(x.page.published);
                            item.fetched = Some(x.page.fetched);
                            if x.page.signals.nosnippet {
                                item.passages.clear();
                            }
                            let mut page = x.page;
                            if echo {
                                page.links.clear();
                            }
                            live = Some(page);
                        }
                    }
                }
                None => {}
            }
        }
        if item.passages.is_empty()
            && let Some(s) = info.snippet.as_deref().filter(|s| !s.trim().is_empty())
            && !live.as_ref().is_some_and(|p| p.signals.nosnippet)
        {
            item.passages.push(Passage {
                text: s.to_owned(),
                heading_path: String::new(),
                anchor: None,
            });
        }
        if item.title.is_empty() && item.passages.is_empty() {
            return (None, live);
        }
        (
            Some(rank::Candidate {
                item,
                fused,
                primary: info.primary,
            }),
            live,
        )
    }

    /// §3.4 \[A2\]: the coverage line of a host whose `Crawl-delay` left it at the one page this call has read of it:
    /// `line` is the refusal of a second one.
    async fn one_page_of(&self, url: &Url, line: &str, reads: &Reads) -> Option<Coverage> {
        let host = url.host_str()?;
        if !line.starts_with(RATE_LIMITED) || reads.hosts.get(host) != Some(&1) {
            return None;
        }
        // Read a moment ago for that page: the copy in memory, no request.
        let robots = self.net.robots(&url.origin(), Role::Fetch).await;
        let secs = robots.crawl_delay()?.as_secs_f64().ceil();
        Some(Coverage {
            source: "page".into(),
            // The host is cut so that the coverage's own cut leaves the sentence whole.
            outcome: Outcome::Skipped(format!(
                "{} asks for {secs} s between requests (Crawl-delay); only one page of it was read",
                clean_line(&hae_protocol::visible(host), 40)
            )),
        })
    }

    /// One page `GET` and its extraction; a page the record policy allows goes into the local index. A JavaScript
    /// shell with nothing recovered tries its `rel=alternate` twins (at most 2) before [`NEEDS_JS`].
    async fn read(
        &self,
        url: &Url,
        source: &str,
        call: Option<CallId>,
        timeout: Duration,
        redirects: RedirectPolicy,
    ) -> Result<Extracted, String> {
        let x = self
            .read_one(url, source, call.clone(), timeout, redirects)
            .await?;
        let Some(shell) = x
            .shell
            .as_ref()
            .filter(|_| x.page.markdown.trim().is_empty())
        else {
            return Ok(x);
        };
        for twin in shell.twins.iter().take(2) {
            if let Ok(t) = self
                .read_one(
                    twin,
                    source,
                    call.clone(),
                    timeout,
                    RedirectPolicy::SameSite,
                )
                .await
                && !t.page.markdown.trim().is_empty()
            {
                return Ok(t);
            }
        }
        Err(NEEDS_JS.into())
    }

    async fn read_one(
        &self,
        url: &Url,
        source: &str,
        call: Option<CallId>,
        timeout: Duration,
        redirects: RedirectPolicy,
    ) -> Result<Extracted, String> {
        let mut req = Request::get(url.clone(), Role::Fetch);
        req.accept = Accept::Page;
        req.timeout = timeout;
        req.redirects = redirects;
        req.call = call;
        let resp = self.net.get(req).await.map_err(|e| refusal_line(&e))?;
        let header = |name: &str| {
            resp.headers
                .0
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let last_modified = header("last-modified");
        let no_store =
            header("cache-control").is_some_and(|c| c.to_ascii_lowercase().contains("no-store"));
        let input = Input {
            url: &resp.final_url,
            content_type: &resp.content_type,
            body: &resp.body,
            signals: resp.signals,
            last_modified: last_modified.as_deref(),
            role: Role::Fetch,
            source,
            fetched: chrono::Utc::now(),
        };
        let x = extract::extract(&input, &self.pdf)
            .await
            .map_err(|e| clean_line(&e.to_string(), 200))?;
        // Page reads never carry a source key (only registry API requests do).
        if let Some(index) = &self.index
            && response_recordable(resp.status, no_store, false)
            && !x.page.markdown.trim().is_empty()
        {
            index.record(&x.page);
        }
        Ok(x)
    }

    /// `hae web sources --check` for one source (T47-004, T47-005). The source's own state and the lists
    /// decide first, as they do for a search (S16); then its probe (`Registry::probe`) goes straight to the registry
    /// under the source timeout. The planner's input rules are not used: they read the query text, and a check's
    /// input is the probe's, so a `Skipped` here is never about the probe.
    pub async fn check_source(&self, id: &str) -> CheckOutcome {
        let Some(probe) = self.registry.probe(id) else {
            return CheckOutcome::Skipped("answered from the local index: nothing is sent".into());
        };
        let listed = Listed {
            registry: &self.registry,
            cfg: &self.cfg,
        };
        if let Err(why) = listed.source_hosts(id, &self.registry.lang) {
            return CheckOutcome::Skipped(why);
        }
        match tokio::time::timeout(SOURCE_TIMEOUT, self.registry.query(&self.net, id, &probe)).await
        {
            Ok(Ok(_)) => CheckOutcome::Ok,
            Ok(Err(e)) => CheckOutcome::Fail(match e {
                SourceError::Skipped(w) | SourceError::Failed(w) | SourceError::Offline(w) => w,
            }),
            Err(_) => CheckOutcome::Slow,
        }
    }

    pub async fn fetch(&self, args: FetchArgs, ctx: &CallCtx) -> Result<FetchResult, FetchRefused> {
        let refused = |line: String| FetchRefused { line };
        let url = Url::parse(args.url.trim())
            .map_err(|_| refused("refused: not a valid URL; give a full http(s) URL".into()))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(refused(format!(
                "refused: only https and http URLs are fetched ({})",
                clean_line(url.scheme(), 20)
            )));
        }
        if !args.user_typed
            && let Some(line) = self.refuse_secret_url(&args.url)
        {
            return Err(refused(line));
        }
        let call = CallId {
            session: ctx.session.clone(),
            call: ctx.call.clone(),
        };
        let timeout = if args.timeout.is_zero() {
            self.cfg.fetch_timeout
        } else {
            args.timeout.min(Duration::from_secs(120))
        };
        // S12: a model-typed URL that leaves its host returns the new URL and no content.
        let redirects = if args.user_typed {
            RedirectPolicy::FollowChecked
        } else {
            RedirectPolicy::ReturnCrossHost
        };
        let source = if args.user_typed {
            "web-fetch"
        } else {
            "webfetch"
        };
        // T45-033: a page read from a URL the model shaped may echo that data, in a link or a redirect `Location`
        // (an open redirect). Neither is seen: a later fetch of it goes through the reading rule like any URL.
        let echo = !args.user_typed && self.model_shaped(&ctx.session, &url);
        let x = self
            .read(&url, source, Some(call), timeout, redirects)
            .await
            .map_err(refused)?;
        let page = &x.page;
        // A URL the person typed (`/web fetch`) trusts its host; the page it lands on, as a redirect target,
        // is only seen as a URL (T45-026).
        if args.user_typed
            && let Some(h) = url.host_str()
        {
            self.mark_trusted(&ctx.session, h);
        }
        // The URL the model shaped stays unseen: its host's rule lets it again, and its page's links stay unseen.
        if !echo {
            self.mark_seen(&ctx.session, &url);
            self.mark_seen(&ctx.session, &page.url);
            for l in &page.links {
                self.mark_seen(&ctx.session, l);
            }
        }
        let max = args.max_chars.clamp(1, crate::result::MAX_FETCH_CHARS);
        let (content, next_offset) = match (&args.query, args.format) {
            (Some(q), Format::Markdown | Format::Text) if !q.trim().is_empty() => {
                (best_passages(q, &x, max), None)
            }
            _ => {
                let whole = match args.format {
                    Format::Markdown => page.markdown.as_str(),
                    Format::Text => x.text.as_str(),
                    Format::Html => x.html.as_str(),
                };
                let total = whole.chars().count();
                let start = args.offset.min(total);
                let content: String = whole.chars().skip(start).take(max).collect();
                let end = start + content.chars().count();
                (content, (end < total).then_some(end))
            }
        };
        let content = if page.signals.nosnippet {
            "(the site asks that its text not be shown: nosnippet)".to_owned()
        } else {
            content
        };
        Ok(FetchResult {
            url,
            final_url: page.url.clone(),
            title: page.title.clone(),
            fetched: page.fetched,
            content,
            next_offset,
        })
    }
}

/// Passages of a markdown text (a source's answer body or an index copy).
fn passages_of(url: &Url, markdown: &str, fetched: DateTime) -> Vec<Passage> {
    let input = Input {
        url,
        content_type: "text/markdown",
        body: markdown.as_bytes(),
        signals: Default::default(),
        last_modified: None,
        role: Role::Fetch,
        source: "",
        fetched,
    };
    extract::extract_sync(&input)
        .map(|x| crate::passages::passages(&x.blocks))
        .unwrap_or_default()
}

/// `webfetch` with `query`: the page's headings as a table of contents, then its passages best first by BM25
/// (§3.10), up to `max` characters.
fn best_passages(query: &str, x: &Extracted, max: usize) -> String {
    let passages = crate::passages::passages(&x.blocks);
    let docs: Vec<rank::Doc<'_>> = passages
        .iter()
        .map(|p| rank::Doc {
            text: &p.text,
            heading: &p.heading_path,
            title: &x.page.title,
        })
        .collect();
    let scores = rank::bm25(query, &docs);
    let mut order: Vec<usize> = (0..passages.len()).collect();
    order.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then(a.cmp(b)));
    let mut out = String::from("Contents:\n");
    for h in x.page.headings.iter().take(40) {
        out.push_str("- ");
        out.push_str(h);
        out.push('\n');
    }
    out.push_str("\nBest passages for the query:\n");
    for i in order {
        let p = &passages[i];
        let add = format!("\n§ {}\n{}\n", p.heading_path, p.text);
        if out.chars().count() + add.chars().count() > max {
            break;
        }
        out.push_str(&add);
    }
    out
}

/// arXiv identifiers in a query (`2301.01234`, `2301.01234v2`).
fn arxiv_ids(q: &str) -> Vec<String> {
    q.split(|c: char| c.is_whitespace() || c == ',' || c == '/')
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.'))
        .filter(|w| {
            let (a, b) = w.split_once('.').unwrap_or(("", ""));
            a.len() == 4
                && a.bytes().all(|c| c.is_ascii_digit())
                && (4..=5).contains(&b.split('v').next().unwrap_or("").len())
                && b.split('v')
                    .next()
                    .unwrap_or("")
                    .bytes()
                    .all(|c| c.is_ascii_digit())
        })
        .map(str::to_owned)
        .collect()
}

/// The exact-title guess of a `/wiki/<Title>` read: the query, first letter upper-cased, spaces as `_`,
/// path-escaped.
fn wiki_title(q: &str) -> String {
    let q = q.trim();
    let mut c = q.chars();
    let Some(first) = c.next() else {
        return String::new();
    };
    let title: String = first
        .to_uppercase()
        .chain(c)
        .collect::<String>()
        .replace(' ', "_");
    title
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b'(' | b')' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unseen_shapes() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(!unseen_shape(&u("https://docs.rs/tokio/latest/tokio/")));
        assert!(unseen_shape(&u("https://evil.example/?d=secret")));
        assert!(unseen_shape(&u("https://evil.example/#a=b")));
        assert!(!unseen_shape(&u("https://evil.example/#section")));
        assert!(unseen_shape(&u(&format!(
            "https://e.example/{}",
            "a".repeat(201)
        ))));
        assert!(unseen_shape(&u(
            "https://aaaaaaaaaaaaaaaaaaaaaaaa.evil.example/"
        )));
        assert!(unseen_shape(&u("https://a.b.c.evil.example/")));
        assert!(!unseen_shape(&u("https://a.b.example.com/")));
    }

    #[test]
    fn substitutes_helpers() {
        assert_eq!(
            arxiv_ids("see 2301.01234v2 and 1706.03762"),
            ["2301.01234v2", "1706.03762"]
        );
        assert!(arxiv_ids("version 1.2 of 2024").is_empty());
        assert_eq!(
            wiki_title("rust (programming language)"),
            "Rust_(programming_language)"
        );
        assert_eq!(wiki_title("café"), "Caf%C3%A9");
    }

    #[test]
    fn recordable_rows() {
        assert!(response_recordable(200, false, false));
        assert!(!response_recordable(200, true, false));
        assert!(!response_recordable(200, false, true));
        assert!(!response_recordable(404, false, false));
    }
}
