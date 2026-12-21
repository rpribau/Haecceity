//! The query planner (§3.9; WE6): rules, no model call, no network.
//!
//! `plan` refuses a query (secret filter S19, length cap, empty), extracts its signals, picks one class (first
//! match in the order of the §3.9 table), then at most [`MAX_NETWORK`] network sources (a discovery host counts as
//! one) plus the index sources, and builds each source's query text. The registry is reached through [`Catalog`],
//! which WE9 implements over WE5's `Registry`.

use std::collections::BTreeMap;

use url::Url;

use crate::discover::Target;
use crate::index::IndexQuery;
use crate::result::{Coverage, Outcome};
use crate::secrets;
use crate::{Category, Recency, SearchArgs};

/// S20: network sources per `web_search` (a discovery host counts as one).
pub const MAX_NETWORK: usize = 6;
/// §3.9 step 1: query length cap, in characters.
pub const MAX_QUERY_CHARS: usize = 300;
/// The two sources that never touch the network.
pub const LOCAL_INDEX: &str = "local-index";
pub const REMOTE_INDEX: &str = "remote-index";
/// The source id under which discovery hosts appear in `Plan::sources` and the coverage.
pub const DISCOVERY: &str = "discovery";

/// The query class; first match in the order of the §3.9 table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Named,
    Security,
    Standards,
    Papers,
    Error,
    Library,
    Packages,
    Recent,
    Comparison,
    Reference,
    Fallback,
}

/// What a search will do, decided before any request.
#[derive(Debug, Clone)]
pub struct Plan {
    pub query: String,
    pub class: Class,
    /// Registry ids, at most 6 network sources plus `local-index` (and `remote-index`). Discovery hosts appear
    /// once as [`DISCOVERY`] and count toward the 6.
    pub sources: Vec<String>,
    /// Every host the plan may contact, for the permission ask.
    pub hosts: Vec<String>,
    pub max_results: u8,
    pub read: bool,
    /// Roots to run discovery on (§3.8), in order; each counts as one network source.
    pub discover: Vec<Target>,
    /// Pages the query names (a URL, `owner/repo`): read directly.
    pub pages: Vec<Url>,
    /// The query text for each planned source (`{q}` of its template); missing = `query`.
    pub queries: BTreeMap<String, String>,
    /// What the planner read out of the query.
    pub signals: QuerySignals,
    /// `feeds` groups (§3.7.3), when `feeds` is planned.
    pub feed_groups: Vec<String>,
    /// The Stack Exchange site, when `stackexchange` is planned.
    pub stackexchange_site: Option<String>,
    /// §3.10: the freshness factor applies (class `recent` or a `recency` argument).
    pub recency_boost: bool,
    pub recency: Option<Recency>,
    /// Plan-time coverage: sources skipped (why) and not tried (over the cap). The engine adds the outcomes of
    /// the sources it ran.
    pub coverage: Vec<Coverage>,
}

impl Plan {
    pub fn hosts(&self) -> &[String] {
        &self.hosts
    }

    /// The `{q}` text for `source`.
    pub fn query_for(&self, source: &str) -> &str {
        self.queries
            .get(source)
            .map_or(self.query.as_str(), String::as_str)
    }

    /// Network sources in the plan (discovery counted once per host).
    pub fn network_count(&self) -> usize {
        self.sources
            .iter()
            .filter(|s| !is_index(s) && s.as_str() != DISCOVERY)
            .count()
            + self.discover.len()
    }

    /// The local-index query: terms and phrases only (§3.11).
    pub fn index_query(&self) -> IndexQuery {
        IndexQuery {
            terms: self.signals.terms.clone(),
            phrases: self.signals.phrases.clone(),
            host: self.signals.site.clone(),
            kind: None,
            since: None,
            limit: usize::from(self.max_results.max(1)) * 4,
        }
    }
}

/// The query is not sent: a secret (S19), the length cap, or an empty query. `reason` is shown to the model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct QueryRefused {
    pub reason: String,
}

/// One entry of the documentation alias table (`sources/docs-hosts.toml`, §3.7.4): WE5's type.
pub use crate::registry::DocsHost;

/// What the planner needs from the registry: implemented for WE5's [`Registry`] below; tests use a small one.
pub trait Catalog {
    /// The hosts `source` contacts with `{lang}` filled in, or the reason it cannot run now (unknown id,
    /// disabled, needs a key, outside `allow_domains`, skipped after failures). Called for index sources too,
    /// and as `feeds:<group>` for each feed group the plan reads.
    fn source_hosts(&self, source: &str, lang: &str) -> Result<Vec<String>, String>;
    /// The alias table.
    fn docs_hosts(&self) -> &[DocsHost];
}

/// The registry as the planner sees it. `{lang}` comes from the registry's own `RegistryOptions::lang`
/// (`PlanCtx::lang` is not used here). `allow_domains`/`deny_domains` are not the registry's: WE9 wraps this to
/// refuse a source whose hosts fall outside the lists (S16), so the coverage line names it.
impl Catalog for crate::Registry {
    fn source_hosts(&self, source: &str, _lang: &str) -> Result<Vec<String>, String> {
        if let Some(group) = source.strip_prefix("feeds:") {
            self.usable("feeds")?;
            let mut hosts: Vec<String> = self
                .feeds()
                .iter()
                .filter(|f| f.group == group)
                .filter_map(|f| f.url.host_str().map(str::to_owned))
                .collect();
            hosts.sort();
            hosts.dedup();
            return Ok(hosts);
        }
        self.usable(source)?;
        Ok(self.hosts(source))
    }

    fn docs_hosts(&self) -> &[DocsHost] {
        crate::Registry::docs_hosts(self)
    }
}

/// Settings of one plan.
#[derive(Debug, Clone)]
pub struct PlanCtx<'a> {
    /// `{lang}` for the Wikimedia hosts.
    pub lang: &'a str,
    /// Values of the key variables (S19).
    pub key_values: &'a [String],
    /// `index.record`/an open local index: plan `local-index`.
    pub local_index: bool,
    /// `web.server.url` is set: plan `remote-index`.
    pub remote_index: bool,
    /// The current year (a year ≥ it marks a `recent` query); passed in so plans are deterministic.
    pub year: i32,
}

/// Everything the planner read out of the query.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct QuerySignals {
    pub urls: Vec<String>,
    pub hosts: Vec<String>,
    pub site: Option<String>,
    pub repos: Vec<String>,
    pub cves: Vec<String>,
    pub rfcs: Vec<u32>,
    pub dois: Vec<String>,
    pub packages: Vec<String>,
    pub ecosystem: Option<String>,
    pub phrases: Vec<String>,
    pub error: bool,
    /// Lower-case terms without stop words (for discovery and the index).
    pub terms: Vec<String>,
}

fn is_index(s: &str) -> bool {
    s == LOCAL_INDEX || s == REMOTE_INDEX
}

fn refused(reason: impl Into<String>) -> QueryRefused {
    QueryRefused {
        reason: reason.into(),
    }
}

/// T45-025: true when `text` holds a character that is never visible and never needed. Kept, as orthography and
/// emoji need them: a joiner (ZWNJ, ZWJ, the Mongolian vowel separator, CGJ) between two visible characters (in an
/// emoji sequence the one before may carry its variation selector), a ZWNJ or ZWJ after a virama or a joining
/// letter whatever follows, the tag characters of an RGI subdivision flag (T45-031), one variation selector (VS1-256, a Mongolian
/// FVS) right after a visible character, and the bidi marks LRM, RLM and ALM of mixed-direction text. Refused:
/// every other default-ignorable character (tag characters, zero-width space, word joiner, BOM, bidi embeddings,
/// overrides and isolates, fillers, soft hyphen), runs of joiners or selectors (a selector run is the "emoji
/// smuggling" byte carrier), and control characters other than whitespace. What is kept is shown escaped in every
/// ask and removed before S19 matches, so a key split by a joiner is still found.
pub fn unneeded_invisible(text: &str) -> bool {
    use hae_protocol::text::default_ignorable;
    let chars: Vec<char> = text.chars().collect();
    let shown = |c: char| !c.is_whitespace() && !c.is_control() && !default_ignorable(c);
    let selector = |c: char| matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}' | '\u{180B}'..='\u{180D}' | '\u{180F}');
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i).copied());
    // T45-031: a joiner a script needs whatever follows it: after a virama (Malayalam's old chillu `ന്‍`, at a word
    // end) or after a letter of a joining script (Persian `می‌ `, bidi class AL: Arabic, Syriac, Thaana, N'Ko).
    let script_joiner = |p: Option<char>| {
        p.is_some_and(|p| {
            unicode_normalization::char::canonical_combining_class(p) == 9
                || (p.is_alphabetic() && unicode_bidi::bidi_class(p) == unicode_bidi::BidiClass::AL)
        })
    };
    let flag_tags = flag_tag_spans(&chars);
    chars.iter().enumerate().any(|(i, &c)| {
        let prev = at(i.checked_sub(1));
        match c {
            '\u{200C}' | '\u{200D}' if script_joiner(prev) => false,
            '\u{E0020}'..='\u{E007F}' if flag_tags.iter().any(|r| r.contains(&i)) => false,
            '\u{200C}' | '\u{200D}' | '\u{180E}' | '\u{034F}' => {
                let base = match prev {
                    Some(p) if selector(p) => at(i.checked_sub(2)),
                    p => p,
                };
                !(base.is_some_and(shown) && at(Some(i + 1)).is_some_and(shown))
            }
            c if selector(c) => !prev.is_some_and(shown),
            '\u{200E}' | '\u{200F}' | '\u{061C}' => false,
            c if default_ignorable(c) => true,
            c => c.is_control() && !c.is_whitespace(),
        }
    })
}

/// T45-031: the tag characters of an emoji subdivision flag in its RGI form (England, Scotland, Wales: U+1F3F4, an
/// ISO 3166-2 code as tag characters, two region letters and one to three letters or digits, U+E007F), as index
/// ranges into `chars`. Any other tag character stays refused.
fn flag_tag_spans(chars: &[char]) -> Vec<std::ops::Range<usize>> {
    let tag = |c: &char| matches!(c, '\u{E0061}'..='\u{E007A}' | '\u{E0030}'..='\u{E0039}');
    let letter = |c: Option<&char>| c.is_some_and(|c| matches!(c, '\u{E0061}'..='\u{E007A}'));
    let mut spans = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        if *c != '\u{1F3F4}' {
            continue;
        }
        let start = i + 1;
        let n = chars[start..].iter().take_while(|c| tag(c)).count();
        if (3..=5).contains(&n)
            && letter(chars.get(start))
            && letter(chars.get(start + 1))
            && chars.get(start + n) == Some(&'\u{E007F}')
        {
            spans.push(start..start + n + 1);
        }
    }
    spans
}

/// §3.9: refuse, extract, classify, pick, build. No network.
pub fn plan(
    args: &SearchArgs,
    ctx: &PlanCtx<'_>,
    catalog: &dyn Catalog,
) -> Result<Plan, QueryRefused> {
    // T45-013: what is asked is what is sent. Whitespace (newlines too) becomes one space; a query or `site`
    // holding an invisible character no script or emoji needs is refused rather than shown garbled (T45-025).
    if unneeded_invisible(&args.query) || args.site.as_deref().is_some_and(unneeded_invisible) {
        return Err(refused(
            "refused: the query holds invisible or control characters; write it in plain text",
        ));
    }
    let query = args.query.split_whitespace().collect::<Vec<_>>().join(" ");
    let query = query.as_str();
    if query.is_empty() {
        return Err(refused("refused: the query is empty"));
    }
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(refused(format!(
            "refused: the query is over {MAX_QUERY_CHARS} characters; shorten it"
        )));
    }
    for text in std::iter::once(query).chain(args.site.as_deref()) {
        if let Some(kind) = secrets::scan(text, ctx.key_values) {
            return Err(refused(secrets::refusal_line(kind)));
        }
    }

    let lower = query.to_lowercase();
    let mut sig = signals(query, &lower, catalog);
    if let Some(site) = args.site.as_deref() {
        let site = site.trim().trim_end_matches('/').to_ascii_lowercase();
        if !site.is_empty() {
            sig.site = Some(site);
        }
    }
    let class = match args.category {
        Some(c) => category_class(c),
        None => classify(query, &lower, &sig, ctx.year, catalog),
    };

    let mut b = Builder {
        catalog,
        sig: &sig,
        lower: &lower,
        candidates: Vec::new(),
        feed_groups: Vec::new(),
        se_site: None,
    };
    if args.sources.is_empty() {
        b.class_sources(class);
    } else {
        for s in &args.sources {
            b.push(Cand::Source(s.trim().to_ascii_lowercase()));
        }
    }
    if b.feed_groups.is_empty() && b.has_source("feeds") {
        b.feed_groups = feed_groups(&lower);
    }
    if b.se_site.is_none() && b.has_source("stackexchange") {
        b.se_site = Some(stackexchange_site(&lower, sig.ecosystem.as_deref()).into());
    }

    let mut plan = Plan {
        query: query.to_owned(),
        class,
        sources: Vec::new(),
        hosts: Vec::new(),
        max_results: args.max_results.clamp(1, 8),
        read: args.read,
        discover: Vec::new(),
        pages: Vec::new(),
        queries: BTreeMap::new(),
        signals: sig.clone(),
        feed_groups: std::mem::take(&mut b.feed_groups),
        stackexchange_site: b.se_site.take(),
        recency_boost: class == Class::Recent || args.recency.is_some(),
        recency: args.recency,
        coverage: Vec::new(),
    };

    let mut network = 0usize;
    let mut hosts: Vec<String> = Vec::new();
    for cand in std::mem::take(&mut b.candidates) {
        match cand {
            Cand::Page(u) => {
                // The page named in the query is read directly; it is part of the plan, not a source.
                hosts.extend(u.host_str().map(str::to_owned));
                plan.pages.push(u);
            }
            Cand::Discover(root) => {
                if network >= MAX_NETWORK {
                    plan.coverage.push(Coverage {
                        source: format!("{DISCOVERY}:{}", root.root.host_str().unwrap_or("")),
                        outcome: Outcome::NotTried,
                    });
                    continue;
                }
                network += 1;
                hosts.extend(root.root.host_str().map(str::to_owned));
                plan.discover.push(root);
                if !plan.sources.iter().any(|s| s == DISCOVERY) {
                    plan.sources.push(DISCOVERY.into());
                }
            }
            Cand::Source(id) => {
                if plan.sources.contains(&id) {
                    continue;
                }
                let text = match source_query(&id, query, &sig, class) {
                    Ok(t) => t,
                    Err(why) => {
                        plan.coverage.push(Coverage {
                            source: id,
                            outcome: Outcome::Skipped(why.into()),
                        });
                        continue;
                    }
                };
                let index = is_index(&id);
                if !index && network >= MAX_NETWORK {
                    plan.coverage.push(Coverage {
                        source: id,
                        outcome: Outcome::NotTried,
                    });
                    continue;
                }
                let looked_up = if id == "feeds" {
                    // `feeds:<group>`: the hosts of the feed groups the plan reads.
                    plan.feed_groups
                        .iter()
                        .map(|g| catalog.source_hosts(&format!("feeds:{g}"), ctx.lang))
                        .collect::<Result<Vec<_>, _>>()
                        .map(|v| v.concat())
                } else {
                    catalog.source_hosts(&id, ctx.lang)
                };
                match looked_up {
                    Ok(h) => {
                        if !index {
                            network += 1;
                        }
                        hosts.extend(h);
                        if text != query {
                            plan.queries.insert(id.clone(), text);
                        }
                        plan.sources.push(id);
                    }
                    Err(why) => plan.coverage.push(Coverage {
                        source: id,
                        outcome: Outcome::Skipped(why),
                    }),
                }
            }
        }
    }
    if ctx.local_index {
        add_index(&mut plan, &mut hosts, catalog, ctx, LOCAL_INDEX);
    }
    if ctx.remote_index {
        add_index(&mut plan, &mut hosts, catalog, ctx, REMOTE_INDEX);
    }
    hosts.sort();
    hosts.dedup();
    plan.hosts = hosts;
    debug_assert!(plan.network_count() <= MAX_NETWORK);
    Ok(plan)
}

fn add_index(
    plan: &mut Plan,
    hosts: &mut Vec<String>,
    catalog: &dyn Catalog,
    ctx: &PlanCtx<'_>,
    id: &str,
) {
    if plan.sources.iter().any(|s| s == id) {
        return;
    }
    match catalog.source_hosts(id, ctx.lang) {
        Ok(h) => {
            hosts.extend(h);
            plan.sources.push(id.into());
        }
        Err(why) => plan.coverage.push(Coverage {
            source: id.into(),
            outcome: Outcome::Skipped(why),
        }),
    }
}

/// A model `category` picks the class directly (§3.9: it overrides steps 3-4).
fn category_class(c: Category) -> Class {
    match c {
        Category::Reference => Class::Reference,
        Category::Docs | Category::Code => Class::Library,
        Category::Packages => Class::Packages,
        Category::Qa => Class::Error,
        Category::Papers => Class::Papers,
        Category::Security => Class::Security,
        Category::Standards => Class::Standards,
        Category::News => Class::Recent,
    }
}

enum Cand {
    Source(String),
    Discover(Target),
    Page(Url),
}

struct Builder<'a> {
    catalog: &'a dyn Catalog,
    sig: &'a QuerySignals,
    lower: &'a str,
    candidates: Vec<Cand>,
    feed_groups: Vec<String>,
    se_site: Option<String>,
}

impl Builder<'_> {
    fn push(&mut self, c: Cand) {
        self.candidates.push(c);
    }
    fn src(&mut self, id: &str) {
        self.push(Cand::Source(id.into()));
    }
    fn has_source(&self, id: &str) -> bool {
        self.candidates
            .iter()
            .any(|c| matches!(c, Cand::Source(s) if s == id))
    }
    fn discover(&mut self, root: Url) {
        self.discover_target(Target { root, index: None });
    }
    fn discover_target(&mut self, root: Target) {
        let dup = self.candidates.iter().any(|c| match c {
            Cand::Discover(u) => u.root.host_str() == root.root.host_str(),
            _ => false,
        });
        if !dup {
            self.push(Cand::Discover(root));
        }
    }
    fn docs_of_ecosystem(&mut self) {
        for t in docs_roots(self.lower, self.sig, self.catalog) {
            self.discover_target(t);
        }
    }
    fn registry(&mut self) {
        match self.sig.ecosystem.as_deref().and_then(registry_of) {
            Some(r) => self.src(r),
            None => {
                for r in ["npm", "pypi", "crates"] {
                    self.src(r);
                }
            }
        }
    }

    /// Step 4: the §3.9 table, sources in priority order.
    fn class_sources(&mut self, class: Class) {
        let sig = self.sig;
        let lower = self.lower;
        match class {
            Class::Named => {
                if let Some(site) = &sig.site
                    && let Ok(u) = Url::parse(&format!("https://{site}/"))
                {
                    self.discover(u);
                }
                for u in &sig.urls {
                    if let Ok(u) = Url::parse(u) {
                        self.push(Cand::Page(u.clone()));
                        if let Some(root) = origin_root(&u) {
                            self.discover(root);
                        }
                    }
                }
                for h in &sig.hosts {
                    if let Ok(u) = Url::parse(&format!("https://{h}/")) {
                        self.discover(u);
                    }
                }
                if !sig.repos.is_empty() {
                    for r in &sig.repos {
                        if let Ok(u) = Url::parse(&format!("https://github.com/{r}")) {
                            self.push(Cand::Page(u));
                        }
                    }
                    self.src("github-repos");
                    self.src("github-issues");
                }
            }
            Class::Security => {
                self.src("nvd");
                self.src("osv");
                self.src("github-issues");
                self.src("feeds");
                self.feed_groups = vec!["security".into()];
            }
            Class::Standards => {
                if !sig.rfcs.is_empty() {
                    self.src("rfc");
                }
                self.src("ietf");
                self.src("mdn");
                if has_any(
                    lower,
                    &["w3c", "html", "css", "dom", "whatwg", "aria", "svg"],
                ) {
                    for root in [
                        "https://www.w3.org/TR/",
                        "https://html.spec.whatwg.org/multipage/",
                    ] {
                        self.discover(Url::parse(root).expect("static url"));
                    }
                }
                self.src("wikipedia");
            }
            Class::Papers => {
                self.src("arxiv");
                self.src("openalex");
                self.src("crossref");
                self.src("europepmc");
                if has_any(lower, ML_WORDS) {
                    self.src("huggingface");
                }
            }
            Class::Error => {
                self.src("stackexchange");
                self.src("github-issues");
                self.docs_of_ecosystem();
                self.src("hn");
            }
            Class::Library => {
                self.docs_of_ecosystem();
                if sig.ecosystem.as_deref().and_then(registry_of).is_some() {
                    self.registry();
                }
                if has_any(lower, WEB_WORDS) || sig.ecosystem.as_deref() == Some("javascript") {
                    self.src("mdn");
                }
                self.src("github-repos");
                self.src("stackexchange");
            }
            Class::Packages => {
                self.registry();
                self.src("github-repos");
                if has_any(lower, &["image", "docker", "container"]) {
                    self.src("dockerhub");
                }
            }
            Class::Recent => {
                self.src("feeds");
                self.src("hn");
                self.src("wikinews");
                self.src("wikipedia");
                if has_any(lower, UK_WORDS) {
                    self.src("govuk");
                }
            }
            Class::Comparison => {
                self.src("hn");
                self.src("stackexchange");
                self.src("wikipedia");
                self.src("github-repos");
            }
            Class::Reference => {
                self.src("wikipedia");
                self.src("wikidata");
                if has_any(
                    lower,
                    &["define", "definition", "meaning", "etymology", "synonym"],
                ) {
                    self.src("wiktionary");
                }
                self.src("archive");
            }
            Class::Fallback => {
                self.src("wikipedia");
                self.src("hn");
                self.src("stackexchange");
            }
        }
    }
}

fn origin_root(u: &Url) -> Option<Url> {
    Url::parse(&format!("{}/", u.origin().ascii_serialization())).ok()
}

/// Step 5: the `{q}` text for one source, or why it cannot run on this query.
fn source_query(
    id: &str,
    query: &str,
    sig: &QuerySignals,
    class: Class,
) -> Result<String, &'static str> {
    let base = if class == Class::Error {
        strip_error_noise(query)
    } else {
        strip_named(query)
    };
    Ok(match id {
        "rfc" => sig
            .rfcs
            .first()
            .map(u32::to_string)
            .ok_or("needs an RFC number in the query")?,
        "pypi" | "homebrew" => sig
            .packages
            .first()
            .cloned()
            .ok_or("needs an exact package name")?,
        "osv" => sig
            .packages
            .first()
            .cloned()
            .filter(|_| sig.ecosystem.is_some())
            .ok_or("needs a package name and its ecosystem")?,
        "nvd" if !sig.cves.is_empty() => sig.cves[0].clone(),
        "github-issues" if !sig.repos.is_empty() => {
            let rest = strip_repo(&base, &sig.repos[0]);
            format!("repo:{} {rest}", sig.repos[0]).trim().to_owned()
        }
        "github-repos" if !sig.repos.is_empty() => sig.repos[0].clone(),
        _ => base,
    })
}

// ---------------------------------------------------------------- signals

const STOP: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for", "from", "how",
    "i", "in", "is", "it", "of", "on", "or", "the", "this", "to", "what", "when", "where", "which",
    "who", "why", "with", "you", "my", "me", "use", "using", "get", "vs", "not",
];

const ML_WORDS: &[&str] = &[
    "llm",
    "transformer",
    "transformers",
    "bert",
    "gpt",
    "diffusion",
    "fine-tune",
    "fine-tuning",
    "embedding",
    "embeddings",
    "huggingface",
    "hugging face",
    "neural",
    "model weights",
    "lora",
];
const WEB_WORDS: &[&str] = &[
    "javascript",
    "css",
    "html",
    "dom",
    "fetch api",
    "web api",
    "browser",
    "typescript",
    "js",
];
const UK_WORDS: &[&str] = &[
    "uk", "britain", "british", "england", "gov.uk", "hmrc", "nhs",
];

/// Ecosystem words (lower case, matched on word boundaries) → ecosystem name.
const ECOSYSTEMS: &[(&str, &[&str])] = &[
    (
        "rust",
        &[
            "rust", "rustc", "cargo", "crate", "crates", "tokio", "serde", "std::", "clippy",
            "rustup",
        ],
    ),
    (
        "python",
        &[
            "python",
            "python3",
            "pip",
            "pypi",
            "django",
            "flask",
            "numpy",
            "pandas",
            "asyncio",
            "pytest",
            "fastapi",
            "traceback",
        ],
    ),
    (
        "javascript",
        &[
            "javascript",
            "node",
            "nodejs",
            "node.js",
            "npm",
            "typescript",
            "react",
            "vue",
            "yarn",
            "pnpm",
            "deno",
            "webpack",
            "vite",
        ],
    ),
    ("ruby", &["ruby", "gem", "rails", "rubygems", "bundler"]),
    (
        "dotnet",
        &["c#", ".net", "dotnet", "nuget", "csharp", "asp.net"],
    ),
    (
        "php",
        &["php", "composer", "laravel", "symfony", "packagist"],
    ),
    ("elixir", &["elixir", "erlang", "hex.pm"]),
    ("dart", &["dart", "flutter", "pub.dev"]),
    ("go", &["golang", "go.mod", "go get", "goroutine"]),
    (
        "java",
        &["java", "maven", "gradle", "jvm", "kotlin", "spring boot"],
    ),
    ("docker", &["docker", "dockerfile", "docker compose"]),
    ("homebrew", &["brew", "homebrew"]),
    (
        "shell",
        &[
            "bash",
            "zsh",
            "linux",
            "ubuntu",
            "debian",
            "systemd",
            "shell script",
        ],
    ),
];

fn registry_of(eco: &str) -> Option<&'static str> {
    Some(match eco {
        "rust" => "crates",
        "python" => "pypi",
        "javascript" => "npm",
        "ruby" => "rubygems",
        "dotnet" => "nuget",
        "php" => "packagist",
        "elixir" => "hex",
        "dart" => "pubdev",
        "docker" => "dockerhub",
        "homebrew" => "homebrew",
        _ => return None,
    })
}

fn stackexchange_site(lower: &str, eco: Option<&str>) -> &'static str {
    if has_any(lower, &["ubuntu", "apt-get"]) {
        "askubuntu"
    } else if has_any(
        lower,
        &[
            "nginx",
            "apache2",
            "dns server",
            "server fault",
            "load balancer",
        ],
    ) {
        "serverfault"
    } else if eco == Some("shell") {
        "unix"
    } else if has_any(
        lower,
        &["windows 11", "windows 10", "macos", "bios", "driver"],
    ) {
        "superuser"
    } else {
        "stackoverflow"
    }
}

fn feed_groups(lower: &str) -> Vec<String> {
    let mut g = Vec::new();
    if has_any(
        lower,
        &[
            "security",
            "breach",
            "ransomware",
            "vulnerability",
            "malware",
            "cve",
        ],
    ) {
        g.push("security");
    }
    if has_any(
        lower,
        &[
            "science", "nasa", "space", "physics", "climate", "research", "arxiv",
        ],
    ) {
        g.push("science");
    }
    if has_any(
        lower,
        &[
            "election",
            "war",
            "government",
            "president",
            "world",
            "politics",
            "minister",
        ],
    ) {
        g.push("world");
    }
    if has_any(lower, &["market", "stocks", "economy", "business"]) {
        g.push("business");
    }
    if has_any(
        lower,
        &[
            "football", "sport", "sports", "match", "league", "tennis", "olympics",
        ],
    ) {
        g.push("sport");
    }
    if g.is_empty() {
        g.push("tech");
    }
    g.into_iter().map(String::from).collect()
}

/// `phrase` occurs in `lower` on word boundaries.
pub(crate) fn has(lower: &str, phrase: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    lower.match_indices(phrase).any(|(i, _)| {
        let before = lower[..i].chars().next_back();
        let after = lower[i + phrase.len()..].chars().next();
        let p0 = phrase.chars().next();
        let p1 = phrase.chars().next_back();
        (!word(p0) || !word(before)) && (!word(p1) || !word(after))
    })
}

fn has_any(lower: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| has(lower, p))
}

/// Lower-case terms of `text` without stop words (≥ 2 characters), in order, deduplicated.
pub fn terms(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| w.chars().count() >= 2 && !STOP.contains(w))
    {
        if !out.iter().any(|o| o == w) {
            out.push(w.to_owned());
        }
    }
    out
}

/// File extensions that look like top-level domains (`main.rs`, `setup.py`, `README.md`).
const CODE_EXTS: &[&str] = &[
    "rs", "py", "md", "sh", "js", "ts", "go", "rb", "pl", "cc", "cpp", "java", "kt", "json",
    "toml", "yaml", "yml", "txt", "lock", "html", "css", "xml", "log", "so", "dll", "exe", "zip",
    "gz", "tar", "pdf", "png", "jpg", "h", "c", "ini", "cfg", "conf", "env", "mod",
];
const NOT_REPOS: &[&str] = &[
    "and/or",
    "either/or",
    "client/server",
    "read/write",
    "input/output",
    "true/false",
    "yes/no",
    "on/off",
    "tcp/ip",
    "i/o",
    "he/she",
    "his/her",
    "w/o",
    "n/a",
    "km/h",
    "s/mime",
];

fn signals(query: &str, lower: &str, catalog: &dyn Catalog) -> QuerySignals {
    let mut s = QuerySignals::default();
    let alias_hosts: Vec<String> = catalog
        .docs_hosts()
        .iter()
        .filter_map(|d| d.root.host_str().map(str::to_owned))
        .collect();
    for raw in query.split_whitespace() {
        let tok = raw.trim_matches(|c: char| "\"'()[]{}<>,;".contains(c));
        let tok = tok.trim_end_matches(['.', ':', '?', '!']);
        let tl = tok.to_ascii_lowercase();
        if tl.starts_with("http://") || tl.starts_with("https://") {
            if let Ok(u) = Url::parse(tok) {
                push_unique(&mut s.urls, u.to_string());
            }
            continue;
        }
        if let Some(site) = tl.strip_prefix("site:") {
            if host_shaped(site) {
                s.site = Some(site.to_owned());
            }
            continue;
        }
        if let Some(rest) = tl.strip_prefix("github.com/")
            && repo_shaped(rest)
        {
            push_unique(&mut s.repos, rest.trim_end_matches('/').to_owned());
            continue;
        }
        if host_shaped(&tl)
            && (alias_hosts.contains(&tl)
                || tl.starts_with("www.")
                || !tl
                    .rsplit('.')
                    .next()
                    .is_some_and(|ext| CODE_EXTS.contains(&ext)))
            && known_suffix(&tl)
        {
            push_unique(&mut s.hosts, tl.clone());
            continue;
        }
        if repo_shaped(tok) && !NOT_REPOS.contains(&tl.as_str()) && !tl.contains("::") {
            push_unique(&mut s.repos, tok.to_owned());
        }
        if let Some(cve) = cve(tok) {
            push_unique(&mut s.cves, cve);
        }
        if let Some(n) = tl.strip_prefix("rfc").and_then(|n| n.parse::<u32>().ok()) {
            push_unique(&mut s.rfcs, n);
        }
        if let Some(doi) = doi(tok) {
            push_unique(&mut s.dois, doi);
        }
    }
    // "RFC 9309" (two words)
    let words: Vec<&str> = lower.split_whitespace().collect();
    for w in words.windows(2) {
        if w[0] == "rfc"
            && let Ok(n) = w[1]
                .trim_matches(|c: char| !c.is_ascii_digit())
                .parse::<u32>()
        {
            push_unique(&mut s.rfcs, n);
        }
    }
    s.ecosystem = ECOSYSTEMS
        .iter()
        .find(|(_, words)| has_any(lower, words))
        .map(|(e, _)| (*e).to_owned())
        .or_else(|| alias_match(lower, catalog).and_then(|d| d.ecosystem.clone()));
    // Not from inside a quoted phrase: `"use of undeclared crate"` names no package.
    let unquoted: String = lower.split('"').step_by(2).collect::<Vec<_>>().join(" ");
    s.packages = packages(&unquoted.split_whitespace().collect::<Vec<_>>());
    s.phrases = quoted(query);
    s.error = error_shaped(query, lower);
    s.terms = terms(&strip_named(query));
    s
}

/// S13 (T45-026): the hosts a person wrote in their own message, read as [`signals`] reads a query: a URL's
/// host, a `site:` token, a bare host with a public suffix that is not a file name (`main.rs`).
pub fn typed_hosts(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split_whitespace() {
        let tok = raw.trim_matches(|c: char| "\"'`()[]{}<>,;".contains(c));
        let tok = tok.trim_end_matches(['.', ':', '?', '!']);
        let tl = tok.to_ascii_lowercase();
        if tl.starts_with("http://") || tl.starts_with("https://") {
            if let Some(h) = Url::parse(tok)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
            {
                push_unique(&mut out, h);
            }
            continue;
        }
        let (site, host) = match tl.strip_prefix("site:") {
            Some(h) => (true, h),
            None => (false, tl.as_str()),
        };
        let host = host.split('/').next().unwrap_or("");
        let bare = || {
            known_suffix(host)
                && (host.starts_with("www.")
                    || !host
                        .rsplit('.')
                        .next()
                        .is_some_and(|ext| CODE_EXTS.contains(&ext)))
        };
        if host_shaped(host) && (site || bare()) {
            push_unique(&mut out, host.to_owned());
        }
    }
    out
}

fn push_unique<T: PartialEq>(v: &mut Vec<T>, x: T) {
    if !v.contains(&x) {
        v.push(x);
    }
}

fn host_shaped(t: &str) -> bool {
    let labels: Vec<&str> = t.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|tld| tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()))
}

fn known_suffix(host: &str) -> bool {
    psl::suffix(host.as_bytes()).is_some_and(|s| s.is_known())
}

fn repo_shaped(t: &str) -> bool {
    let t = t.trim_end_matches('/');
    let Some((owner, repo)) = t.split_once('/') else {
        return false;
    };
    let ok = |s: &str, extra: &[u8]| {
        s.len() >= 2
            && s.len() <= 100
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || extra.contains(&b))
            && s.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
    };
    ok(owner, b"") && ok(repo, b"._") && owner.bytes().any(|b| b.is_ascii_lowercase())
}

fn cve(tok: &str) -> Option<String> {
    let up = tok.to_ascii_uppercase();
    let i = up.find("CVE-")?;
    let rest = &up[i + 4..];
    let (year, num) = rest.split_once('-')?;
    let num: String = num.chars().take_while(char::is_ascii_digit).collect();
    (year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()) && num.len() >= 4)
        .then(|| format!("CVE-{year}-{num}"))
}

fn doi(tok: &str) -> Option<String> {
    let t = tok
        .strip_prefix("doi:")
        .or_else(|| tok.strip_prefix("https://doi.org/"))
        .unwrap_or(tok);
    let (prefix, suffix) = t.split_once('/')?;
    let reg = prefix.strip_prefix("10.")?;
    (reg.len() >= 4 && reg.bytes().all(|b| b.is_ascii_digit() || b == b'.') && !suffix.is_empty())
        .then(|| t.to_owned())
}

/// Package names next to an ecosystem word: `crate X`, `X crate`, `npm X`, `pip install X`, `cargo add X`.
/// Words before `crate`/`package` that name a language or registry, not a package.
const REGISTRY_WORDS: &[&str] = &[
    "the", "a", "this", "that", "rust", "python", "npm", "node", "pypi", "pip", "cargo", "ruby",
    "go", "php", "dart", "dotnet", "nuget", "docker", "brew", "homebrew", "debian", "ubuntu", "my",
    "your", "new", "old", "or", "and",
];

fn packages(words: &[&str]) -> Vec<String> {
    let clean = |w: &str| {
        w.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || "-_.@/".contains(c)))
            .to_owned()
    };
    let name_ok = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.@/".contains(&b))
            && w.len() <= 214
            && w.bytes().any(|b| b.is_ascii_alphabetic())
            && !STOP.contains(&w)
            && ![
                "package", "packages", "crate", "crates", "library", "install", "add", "module",
            ]
            .contains(&w)
    };
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let next = words.get(i + 1).map(|w| clean(w));
        let after = match *w {
            // Only after a subcommand: `cargo build`, `npm run` name no package.
            "pip" | "npm" | "gem" | "cargo" | "brew" | "yarn" | "pnpm" | "composer" => {
                match next.as_deref() {
                    Some("install" | "add" | "i" | "require") => words.get(i + 2).map(|w| clean(w)),
                    _ => None,
                }
            }
            "crate" | "package" | "formula" => next.clone(),
            _ => None,
        };
        if let Some(p) = after.filter(|p| name_ok(p)) {
            push_unique(&mut out, p);
        }
        if matches!(*w, "crate" | "package" | "gem" | "formula") && i > 0 {
            let p = clean(words[i - 1]);
            if name_ok(&p) && !REGISTRY_WORDS.contains(&p.as_str()) {
                push_unique(&mut out, p);
            }
        }
    }
    out
}

fn quoted(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = q.split('"');
    it.next();
    while let (Some(inner), rest) = (it.next(), it.next()) {
        let inner = inner.trim();
        if !inner.is_empty() {
            out.push(inner.to_owned());
        }
        if rest.is_none() {
            break;
        }
    }
    out
}

fn error_shaped(q: &str, lower: &str) -> bool {
    q.contains("error[E")
        || q.contains("ERR_")
        || has_any(
            lower,
            &[
                "traceback",
                "panic",
                "panicked",
                "exception",
                "segmentation fault",
                "stack trace",
                "undefined reference",
            ],
        )
        || q.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
            w.len() == 5 && w.starts_with('E') && w[1..].bytes().all(|b| b.is_ascii_digit())
        })
        || q.lines().any(|l| {
            let l = l.trim_start();
            (l.starts_with("at ") && l.contains(':') && l.contains('('))
                || (l.starts_with("File \"") && l.contains("line"))
        })
        || quoted(q).iter().any(|p| p.chars().count() >= 30)
        || has(lower, "error:")
        || q.contains("ERR!")
        || q.split_whitespace().any(|w| {
            let w = w.to_ascii_lowercase();
            w.len() > 6 && (w.ends_with("error:") || w.ends_with("exception:"))
        })
        || q.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
            // `NullPointerException`, `ModuleNotFoundError`
            w.len() > 5
                && w.starts_with(|c: char| c.is_ascii_uppercase())
                && (w.ends_with("Exception") || w.ends_with("Error"))
        })
}

/// The alias entry whose `names` the query mentions (the longest name wins).
fn alias_match<'c>(lower: &str, catalog: &'c dyn Catalog) -> Option<&'c DocsHost> {
    catalog
        .docs_hosts()
        .iter()
        .flat_map(|d| d.names.iter().map(move |n| (n, d)))
        .filter(|(n, _)| has(lower, n))
        .max_by_key(|(n, _)| n.len())
        .map(|(_, d)| d)
}

/// The docs roots for a `library`/`error` query: an alias the query names, a package docs pattern, else the
/// ecosystem's first alias entry.
fn docs_roots(lower: &str, sig: &QuerySignals, catalog: &dyn Catalog) -> Vec<Target> {
    let mut out = Vec::new();
    let target = |d: &DocsHost| Target {
        root: d.root.clone(),
        index: d.index.clone(),
    };
    if let Some(d) = alias_match(lower, catalog) {
        out.push(target(d));
    }
    let eco = sig.ecosystem.as_deref();
    for d in catalog.docs_hosts() {
        if out.len() >= 2 || eco.is_none() || d.ecosystem.as_deref() != eco {
            continue;
        }
        match (&d.pattern, sig.packages.first()) {
            (Some(p), Some(pkg)) => {
                let u = p.replace("{crate}", pkg).replace("{package}", pkg);
                if let Ok(root) = Url::parse(&u) {
                    out.push(Target { root, index: None });
                }
            }
            (None, _) if out.is_empty() => out.push(target(d)),
            _ => {}
        }
    }
    out
}

/// Step 3: the first class of the §3.9 table whose signals the query has.
fn classify(query: &str, lower: &str, s: &QuerySignals, year: i32, catalog: &dyn Catalog) -> Class {
    if s.site.is_some() || !s.urls.is_empty() || !s.hosts.is_empty() || !s.repos.is_empty() {
        return Class::Named;
    }
    let versioned = lower
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|w| w.contains('.') && w.split('.').all(|p| !p.is_empty()));
    if !s.cves.is_empty()
        || has_any(
            lower,
            &[
                "vulnerability",
                "vulnerabilities",
                "advisory",
                "advisories",
                "cve",
                "exploit",
                "exploited",
            ],
        )
        || (has(lower, "security") && versioned)
    {
        return Class::Security;
    }
    let standard = has(lower, "standard")
        && !has_any(
            lower,
            &[
                "standard library",
                "standard input",
                "standard output",
                "standard error",
            ],
        );
    if !s.rfcs.is_empty()
        || standard
        || has_any(
            lower,
            &[
                "rfc",
                "spec",
                "specification",
                "w3c",
                "whatwg",
                "http header",
                "ecma-262",
                "ietf",
            ],
        )
    {
        return Class::Standards;
    }
    if !s.dois.is_empty()
        || has_any(
            lower,
            &[
                "paper",
                "papers",
                "arxiv",
                "et al",
                "doi",
                "preprint",
                "study",
                "studies",
                "meta-analysis",
                "clinical trial",
                "randomized",
                "patients",
                "disease",
                "vaccine",
                "symptoms",
                "treatment",
            ],
        )
    {
        return Class::Papers;
    }
    if s.error {
        return Class::Error;
    }
    let packages_signal = has_any(
        lower,
        &[
            "package",
            "packages",
            "crate",
            "crates",
            "library for",
            "libraries for",
            "npm",
            "pip install",
            "gem install",
            "cargo add",
            "module for",
            "docker image",
        ],
    );
    let code_shape = lower.contains("::")
        || has(lower, "import")
        || query.split_whitespace().any(member_access)
        || (has(lower, "how do i") && has(lower, "in"));
    // An ecosystem word marks `library` unless the query asks for a package (§3.9 lists `npm`/`crate` as
    // `packages` signals, which an ecosystem word would otherwise always shadow).
    let eco = s.ecosystem.is_some() || alias_match(lower, catalog).is_some();
    if code_shape || (eco && !packages_signal) {
        return Class::Library;
    }
    if packages_signal {
        return Class::Packages;
    }
    let recent_year = lower
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|w| (w.len() == 4).then(|| w.parse::<i32>().ok()).flatten())
        .any(|y| y >= year && y < year + 5);
    if recent_year
        || has_any(
            lower,
            &[
                "latest",
                "today",
                "this week",
                "news",
                "announced",
                "released",
                "yesterday",
                "breaking",
            ],
        )
    {
        return Class::Recent;
    }
    if has_any(
        lower,
        &[
            "best",
            "vs",
            "vs.",
            "versus",
            "compare",
            "comparison",
            "alternative to",
            "alternatives to",
            "recommend",
            "top 10",
            "top 5",
        ],
    ) {
        return Class::Comparison;
    }
    if proper_noun(query)
        || has_any(
            lower,
            &[
                "who is",
                "who was",
                "what is",
                "what are",
                "when did",
                "when was",
                "define",
                "definition of",
                "meaning of",
                "where is",
            ],
        )
    {
        return Class::Reference;
    }
    Class::Fallback
}

/// A capitalised word after the first in the original query (`lower` is only used to skip signals).
/// `Type.method`, `Array.prototype.flatMap`, `os.path.join()`: dotted identifiers ending in a lower-case name.
fn member_access(w: &str) -> bool {
    let w = w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '_' || c == ')'));
    let parts: Vec<&str> = w.split('.').collect();
    let ident = |p: &str| {
        let p = p.strip_suffix("()").unwrap_or(p);
        !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    };
    parts.len() >= 2
        && parts.iter().all(|p| ident(p))
        && parts[0].len() >= 2
        && parts[0]
            .bytes()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && parts
            .last()
            .and_then(|p| p.bytes().next())
            .is_some_and(|c| c.is_ascii_lowercase())
}

/// A capitalised word after the first one (`Who founded Mozilla`, `Ada Lovelace`); all-caps acronyms do not count.
fn proper_noun(query: &str) -> bool {
    query.split_whitespace().skip(1).any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        let mut cs = w.chars();
        cs.next().is_some_and(char::is_uppercase) && w.len() >= 2 && cs.any(char::is_lowercase)
    })
}

/// §3.9 step 5 for the `error` class: paths, line numbers, hex and addresses removed; quoted phrases kept quoted.
pub fn strip_error_noise(q: &str) -> String {
    let parts: Vec<String> = q
        .split('"')
        .enumerate()
        .filter_map(|(i, seg)| {
            let clean = collapse_spaces(
                &seg.split_whitespace()
                    .filter_map(denoise)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            match (i % 2 == 1 && i + 1 < q.split('"').count(), clean.is_empty()) {
                (_, true) => None,
                (true, false) => Some(format!("\"{clean}\"")),
                (false, false) => Some(clean),
            }
        })
        .collect();
    parts.join(" ")
}

/// One token of an error message without its noise, or `None` when all of it is noise.
fn denoise(tok: &str) -> Option<String> {
    let t = tok.trim_matches(|c: char| "'(),;".contains(c));
    // `src/main.rs:12:5`, `file.py:7` → drop the position
    let t = match t.split_once(':') {
        Some((a, b))
            if !a.is_empty()
                && b.split(':')
                    .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit())) =>
        {
            a
        }
        _ => t,
    };
    let last = t.rsplit(['/', '\\']).next().unwrap_or(t);
    let path = (t.contains('/')
        && (t.starts_with('/')
            || t.starts_with("./")
            || t.starts_with("~/")
            || t.matches('/').count() >= 2
            || last.contains('.')))
        || t.contains('\\');
    // A path keeps its file name (`src/main.rs` → `main.rs`): it is often what the error is about.
    if path && last.contains('.') && !last.starts_with('.') {
        return Some(last.to_owned());
    }
    let hex = t.len() > 2
        && t.as_bytes()[..2].eq_ignore_ascii_case(b"0x")
        && t.as_bytes()[2..].iter().all(u8::is_ascii_hexdigit);
    let number = t
        .trim_start_matches(':')
        .split(':')
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    let ip = t.parse::<std::net::IpAddr>().is_ok() || t.parse::<std::net::SocketAddr>().is_ok();
    (!(t.is_empty() || path || hex || number || ip || t.eq_ignore_ascii_case("line")))
        .then(|| t.to_owned())
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The query without `site:` tokens and URLs (they are planned as discovery, not sent as text).
fn strip_named(q: &str) -> String {
    collapse_spaces(
        &q.split_whitespace()
            .filter(|t| {
                let l = t.to_ascii_lowercase();
                !(l.starts_with("site:") || l.starts_with("http://") || l.starts_with("https://"))
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn strip_repo(q: &str, repo: &str) -> String {
    collapse_spaces(
        &q.split_whitespace()
            .filter(|t| !t.trim_end_matches('/').ends_with(repo))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

#[cfg(test)]
mod tests {
    use super::{denoise, unneeded_invisible};

    /// T52-001: a multi-byte char at byte 1 or 2 of a token must not split on `0x`.
    #[test]
    fn denoise_takes_multibyte_tokens() {
        for t in ["a€xyz", "é1", "中中中", "0x1F", "😀0xab"] {
            let _ = denoise(t);
        }
    }

    /// T45-025: honest text in any script passes; the carriers of hidden text do not.
    #[test]
    fn only_invisible_characters_nothing_needs_are_refused() {
        for honest in [
            "برنامه\u{200C}نویسی پایتون",  // Persian, ZWNJ
            "ශ්\u{200D}රී ලංකා",              // Sinhala, ZWJ after the virama
            "क्\u{200D}ष हिन्दी क्\u{200C}ष", // Hindi (Devanagari), ZWJ and ZWNJ
            "مرحبا \u{200F}بالعالم",       // Arabic with a right-to-left mark
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466} family", // emoji family sequence
            "\u{1F441}\u{FE0F}\u{200D}\u{1F5E8}\u{FE0F}", // eye in speech bubble: VS16 before the ZWJ
            "rust \u{2764}\u{FE0F} wasm 1\u{FE0F}\u{20E3}",
            "\u{845B}\u{E0100}\u{57CE}", // an ideographic variation sequence (IVS)
            "plain ascii",
            "കേരളത്തില്\u{200D}", // T45-031: Malayalam old chillu, ZWJ after the virama at the end
            "می\u{200C} خواهم", // T45-031: Persian, ZWNJ after a joining letter, before a space
            "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}", // T45-031: Scotland
        ] {
            assert!(!unneeded_invisible(honest), "{honest:?}");
        }
        let tags: String = "ignore"
            .chars()
            .map(|c| char::from_u32(0xE0000 + c as u32).unwrap())
            .collect();
        for hidden in [
            format!("tokio{tags}"),                            // T45-013: tag characters
            "nvapi-AbCd\u{200B}EfGh".to_owned(),               // T45-014: zero-width space
            "a\u{2060}b".to_owned(),                           // word joiner
            "\u{202E}gnp.exe".to_owned(),                      // bidi override
            "a\u{2066}b\u{2069}".to_owned(),                   // bidi isolate
            "\u{200D}tokio".to_owned(),                        // a joiner with nothing before it
            "tokio \u{200D} rust".to_owned(),                  // a joiner between spaces
            "a\u{200D}\u{200D}b".to_owned(),                   // a run of joiners
            "\u{1F600}\u{E0101}\u{E0102}\u{E0103}".to_owned(), // a selector run: the emoji-smuggling carrier
            "x\u{00AD}y".to_owned(),                           // soft hyphen
            "a\u{0007}b".to_owned(),                           // a control character
            "tokio\u{200D} rust".to_owned(), // a joiner after a Latin letter, at a word end
            "می\u{200C}\u{200C} rust".to_owned(), // a run after a joining letter
            format!("\u{1F3F4}{tags}\u{E007F}"), // T45-031: a tag run longer than a flag's code
            "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}".to_owned(), // no cancel tag
            "x\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}".to_owned(), // no black flag
        ] {
            assert!(unneeded_invisible(&hidden), "{hidden:?}");
        }
    }
}
