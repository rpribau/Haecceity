//! `/web` (WEB-ENGINE.md §1.2, WE12): the web engine's status, request log, sources, `on`/`off` for this
//! session, the local index; and the network subcommands `search` (alias `/search-web`, Q13), `fetch` and
//! `crawl`, which the engine task answers (`network`) because they await the engine. User commands are the
//! user's consent: no permission ask; robots, SSRF, the domain lists and the caps apply unchanged. The
//! `hae web` subcommands (`crates/hae/src/web_cmd.rs`) print with the same functions.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub use hae_index::CrawlConfig;
use hae_index::{CrawlBudget, CrawlReport, Crawler};
use hae_net::LogEntry;
use hae_protocol::commands::{CommandDef, Group, normalize};
use hae_protocol::{AgentEvent, Op, visible};
use hae_web::engine::WEB_OFF;
use hae_web::registry::Basis;
use hae_web::{
    CallCtx, CancellationToken, FetchArgs, FetchResult, Format, SearchArgs, SearchResult, Url, Web,
};
use serde_json::{Value, json};

use super::{Builtin, CommandCtx, Reply};
use crate::web::{SERVER_NOT_USED, WebStack};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "web",
        aliases: &["search-web"],
        summary: "the web engine: status, log, sources, on|off, search, fetch, index, crawl",
        group: Group::Diagnostics,
        args: "[log [n] | sources | on | off | search <query> | fetch <url> [query] | index [clear] | crawl <minutes>]",
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// The engine has no web stack (an embedder, or the stack did not build: see the log).
pub const NO_WEB: &str = "the web engine is not running here (it did not start; see the log)";
/// `/web log` without `n`.
pub const LOG_DEFAULT: usize = 20;
/// `/web crawl` at most (§1.2).
pub const CRAWL_MAX_MINUTES: u64 = 120;
const USAGE: &str = "usage: /web [log [n] | sources | on | off | search <query> | fetch <url> [query] | index [clear] | crawl <minutes>]";

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let stack = ctx.web.as_ref().ok_or(NO_WEB)?;
    let session = ctx.live.session_id.as_str();
    let (sub, rest) = split(args);
    match sub {
        "" => {
            let (text, data) = status(stack, Some(session));
            Ok(Reply::plain(text).with_data(data))
        }
        "log" => {
            let n = match rest {
                "" => LOG_DEFAULT,
                n => n
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("usage: /web log [n], n a positive number")?,
            };
            let entries = stack.net.log().recent();
            let (text, data) = log(&entries, n);
            Ok(Reply::plain(text).with_data(data))
        }
        "sources" => {
            let (text, data) = sources(&stack.web);
            Ok(Reply::plain(text).with_data(data))
        }
        "on" | "off" => {
            let on = sub == "on";
            stack.web.set_enabled(session, on);
            Ok(Reply::plain(if on {
                "web on for this session: the next request offers web_search and webfetch"
            } else {
                "web off for this session: the next request offers neither web_search nor webfetch"
            })
            .with_data(json!({ "enabled": on })))
        }
        "index" => match rest {
            "" => {
                let (text, data) = index_stats(stack);
                Ok(Reply::plain(text).with_data(data))
            }
            "clear" => index_clear(stack)
                .map(|(text, n)| Reply::plain(text).with_data(json!({ "removed": n }))),
            _ => Err("usage: /web index [clear]".into()),
        },
        // answered by the engine task (`network`); this line is only reached without one
        "search" | "fetch" | "crawl" => Err(format!("/web {sub} is not available here")),
        _ => Err(USAGE.into()),
    }
}

fn split(args: &str) -> (&str, &str) {
    let args = args.trim();
    match args.split_once(char::is_whitespace) {
        Some((a, b)) => (a, b.trim()),
        None => (args, ""),
    }
}

/// A `/web` network subcommand, taken from the command context so it runs without holding it.
pub(crate) struct Network {
    web: Option<Arc<WebStack>>,
    session: String,
    /// `<data_dir>`, from the session store's folder (`<data_dir>/sessions`).
    data_dir: Option<PathBuf>,
    crawl: CrawlConfig,
    job: Job,
}

enum Job {
    Search(String),
    Fetch(String),
    Crawl(String),
}

/// `Some` for `/web search|fetch|crawl …` and `/search-web …`: the engine awaits [`Network::answer`]
/// instead of the synchronous handler.
pub(crate) fn network(ctx: &CommandCtx, name: &str, args: &str) -> Option<Network> {
    if !COMMAND.def.answers_to(name) {
        return None;
    }
    let job = if normalize(name) == "search-web" {
        Job::Search(args.trim().to_owned())
    } else {
        match split(args) {
            ("search", rest) => Job::Search(rest.to_owned()),
            ("fetch", rest) => Job::Fetch(rest.to_owned()),
            ("crawl", rest) => Job::Crawl(rest.to_owned()),
            _ => return None,
        }
    };
    let crawl = &ctx.loaded.config.web.crawl;
    Some(Network {
        web: ctx.web.clone(),
        session: ctx.live.session_id.clone(),
        data_dir: (ctx.store.as_ref()).and_then(|s| s.dir.parent().map(Path::to_path_buf)),
        crawl: CrawlConfig {
            pages_per_day: crawl.pages_per_day,
            pages_per_host_per_day: crawl.pages_per_host_per_day,
        },
        job,
    })
}

impl Network {
    /// The one `CommandReply` (Interrupt cancels a search, a fetch or a crawl).
    pub(crate) async fn answer(self, cancel: &CancellationToken) -> (AgentEvent, Vec<Op>) {
        let result = match &self.web {
            None => Err(NO_WEB.to_owned()),
            Some(stack) => self.run(stack, cancel).await,
        };
        super::event("web".into(), result)
    }

    async fn run(&self, stack: &WebStack, cancel: &CancellationToken) -> Result<Reply, String> {
        match &self.job {
            Job::Search(query) => {
                if query.is_empty() {
                    return Err("usage: /web search <query>".into());
                }
                let result = search(stack, &self.session, search_args(query), cancel).await?;
                let data = json!({
                    "result": result.to_json(),
                    "requests": result.requests,
                    "hosts": result.hosts,
                });
                Ok(Reply::plain(result.render()).with_data(data))
            }
            Job::Fetch(rest) => {
                let (url, query) = split(rest);
                if url.is_empty() {
                    return Err("usage: /web fetch <url> [query]".into());
                }
                let query = (!query.is_empty()).then(|| query.to_owned());
                let page =
                    fetch(stack, &self.session, url, query, Format::Markdown, cancel).await?;
                let data = json!({
                    "url": hae_web::result::url_line(&page.final_url),
                    "chars": page.content.chars().count(),
                    "next_offset": page.next_offset,
                });
                Ok(Reply::plain(page.render()).with_data(data))
            }
            Job::Crawl(minutes) => {
                let minutes = minutes
                    .parse::<u64>()
                    .ok()
                    .filter(|m| (1..=CRAWL_MAX_MINUTES).contains(m))
                    .ok_or(format!(
                        "usage: /web crawl <minutes>, 1 to {CRAWL_MAX_MINUTES}"
                    ))?;
                let data_dir = self.data_dir.as_deref().ok_or("no data directory")?;
                let report = crawl(
                    stack,
                    data_dir,
                    self.crawl.clone(),
                    Duration::from_secs(minutes * 60),
                    cancel,
                )
                .await?;
                Ok(Reply::plain(crawl_text(&report)).with_data(json!({
                    "pages": report.pages,
                    "hosts": report.hosts,
                    "skipped": report.skipped,
                    "errors": report.errors.iter().map(|e| visible(e)).collect::<Vec<_>>(),
                })))
            }
        }
    }
}

/// `/web search <query>`'s arguments: the planner chooses the sources; 5 results; the read phase on.
pub fn search_args(query: &str) -> SearchArgs {
    SearchArgs {
        query: query.to_owned(),
        category: None,
        sources: Vec::new(),
        site: None,
        recency: None,
        max_results: 5,
        read: true,
    }
}

/// The engine with no model (§1.2): S15 (`web is off`), the plan (S19's secret filter refuses before any
/// request), the search. No per-turn count: user commands are the user's consent (WE9 deviation 7).
pub async fn search(
    stack: &WebStack,
    session: &str,
    args: SearchArgs,
    cancel: &CancellationToken,
) -> Result<SearchResult, String> {
    if !stack.web.enabled(session) {
        return Err(WEB_OFF.into());
    }
    let plan = stack.web.plan(&args).map_err(|e| e.reason)?;
    // S13 (T45-026): the person typed this query; its hosts are theirs.
    stack.web.note_typed(session, &args.query);
    let call = CallCtx {
        session: session.to_owned(),
        call: "web-command".into(),
        cancel: cancel.clone(),
    };
    tokio::select! {
        r = stack.web.search(plan, &call) => Ok(r),
        () = cancel.cancelled() => Err("interrupted".into()),
    }
}

/// One page, the `webfetch` rules with `user_typed` (§1.2); the URL is then seen in `session` (S13).
pub async fn fetch(
    stack: &WebStack,
    session: &str,
    url: &str,
    query: Option<String>,
    format: Format,
    cancel: &CancellationToken,
) -> Result<FetchResult, String> {
    if !stack.web.enabled(session) {
        return Err(WEB_OFF.into());
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("URL must start with http:// or https://".into());
    }
    let parsed = Url::parse(url).map_err(|e| format!("not a valid URL: {e}"))?;
    if let Some(line) = stack.web.refuse_secret_url(url) {
        return Err(line);
    }
    let args = FetchArgs {
        url: url.to_owned(),
        query,
        format,
        offset: 0,
        max_chars: hae_web::result::MAX_FETCH_CHARS,
        timeout: Duration::ZERO,
        user_typed: true,
    };
    let call = CallCtx {
        session: session.to_owned(),
        call: "web-command".into(),
        cancel: cancel.clone(),
    };
    let page = tokio::select! {
        r = stack.web.fetch(args, &call) => r.map_err(|r| r.line)?,
        () = cancel.cancelled() => return Err("interrupted".into()),
    };
    stack.web.mark_seen(session, &parsed);
    stack.web.mark_seen(session, &page.final_url);
    Ok(page)
}

/// The crawler in this process (§3.12) over the stack's one `Net` and its index, for `duration` or until
/// `cancel`; `<data_dir>/web/crawl.sqlite` is its frontier.
pub async fn crawl(
    stack: &WebStack,
    data_dir: &Path,
    cfg: CrawlConfig,
    duration: Duration,
    cancel: &CancellationToken,
) -> Result<CrawlReport, String> {
    let index = stack.index.clone().ok_or(
        "the local index is off (turned off in the web page, Settings › Web › Remember the pages it read, or it did not open): the crawler records into it",
    )?;
    let max_pages = cfg.pages_per_day;
    let crawler = Crawler::new(
        stack.net.clone(),
        index,
        &data_dir.join("web").join("crawl.sqlite"),
        cfg,
    )
    .map_err(|e| format!("the crawler did not start: {e:#}"))?;
    Ok(crawler
        .run(
            CrawlBudget {
                duration,
                max_pages,
            },
            cancel.clone(),
        )
        .await)
}

pub fn crawl_text(r: &CrawlReport) -> String {
    let mut out = format!(
        "crawled {} pages on {} hosts; {} left for later (robots, signals, limits, dead links)",
        r.pages, r.hosts, r.skipped
    );
    for e in &r.errors {
        out.push_str(&format!("\n  {}", visible(e)));
    }
    out
}

/// `/web`: on/off, sources up and skipped (why), the index, requests, the server, the bot page.
pub fn status(stack: &WebStack, session: Option<&str>) -> (String, Value) {
    let web = &stack.web;
    let on = session.map_or(web.config().enabled, |s| web.enabled(s));
    let registry = web.registry();
    let mut usable = 0;
    let mut skipped = Vec::new();
    for s in registry.sources() {
        match registry.usable(&s.id) {
            Ok(()) => usable += 1,
            Err(why) => skipped.push((visible(&s.id), visible(&why))),
        }
    }
    let entries = stack.net.log().recent();
    let mine = session.map_or(0, |s| {
        entries
            .iter()
            .filter(|e| e.session.as_deref() == Some(s))
            .count()
    });
    let server = web.config().server.as_ref().map(|u| u.to_string());
    let ua = hae_net::identity::user_agent(hae_net::Role::Fetch);
    let mut out = String::new();
    let scope = if session.is_some() {
        " for this session"
    } else {
        ""
    };
    out.push_str(&format!(
        "web: {}{scope} (your settings: {}){}\n",
        if on { "on" } else { "off" },
        if web.config().enabled { "on" } else { "off" },
        if session.is_some() {
            "; /web on|off"
        } else {
            ""
        },
    ));
    out.push_str(&format!(
        "sources: {usable} usable, {} skipped (/web sources)\n",
        skipped.len()
    ));
    for (id, why) in &skipped {
        out.push_str(&format!("  {id}: {why}\n"));
    }
    let (index_line, index) = index_line(stack);
    out.push_str(&format!("index: {index_line}\n"));
    match session {
        Some(_) => out.push_str(&format!(
            "requests: {mine} this session, {} this process (/web log)\n",
            entries.len()
        )),
        None => out.push_str(&format!("requests: {} this process\n", entries.len())),
    }
    out.push_str(&match &server {
        Some(u) => format!("server: {} (every query also goes there)\n", visible(u)),
        None if stack.warnings.iter().any(|w| w.contains(SERVER_NOT_USED)) => {
            format!("server: none ({SERVER_NOT_USED})\n")
        }
        None => "server: none\n".into(),
    });
    out.push_str(&format!(
        "bot page: {} (user agent {ua})",
        hae_net::identity::BOT_URL
    ));
    let data = json!({
        "enabled": on,
        "config_enabled": web.config().enabled,
        "sources": {
            "usable": usable,
            "skipped": skipped.iter().map(|(id, why)| json!({"id": id, "why": why})).collect::<Vec<_>>(),
        },
        "index": index,
        "requests": { "session": mine, "process": entries.len() },
        "server": server,
        "bot_url": hae_net::identity::BOT_URL,
        "user_agent": ua,
    });
    (out, data)
}

fn index_line(stack: &WebStack) -> (String, Value) {
    match stack.web.index() {
        None => (
            "off (turned off in the web page, Settings › Web › Remember the pages it read, or it did not open)".into(),
            Value::Null,
        ),
        Some(i) => {
            let s = i.stats();
            (
                format!("{} pages, {} hosts, {}", s.pages, s.hosts, size(s.bytes)),
                json!({ "pages": s.pages, "hosts": s.hosts, "bytes": s.bytes,
                        "oldest": s.oldest, "newest": s.newest }),
            )
        }
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} bytes"),
    }
}

/// `/web index`.
pub fn index_stats(stack: &WebStack) -> (String, Value) {
    let (line, data) = index_line(stack);
    (format!("local index: {line}"), json!({ "index": data }))
}

/// `/web index clear`: empties the index; the text says how many pages went.
pub fn index_clear(stack: &WebStack) -> Result<(String, u64), String> {
    let index = stack
        .index
        .as_ref()
        .ok_or("the local index is off (turned off in the web page, Settings › Web › Remember the pages it read, or it did not open)")?;
    let n = hae_web::Index::stats(index.as_ref()).pages;
    index.clear();
    Ok((
        format!(
            "removed {n} pages from the local index (public pages only; they come back as you search)"
        ),
        n,
    ))
}

/// `/web log [n]`: the last `n` requests of the ring, oldest first.
pub fn log(entries: &[LogEntry], n: usize) -> (String, Value) {
    let rows: Vec<Value> = entries
        .iter()
        .map(|e| serde_json::to_value(e).unwrap_or(Value::Null))
        .collect();
    log_rows(&rows, n)
}

/// The last `n` request records (the ring's, or `log.jsonl`'s lines), every string through `visible()`
/// (S23): the table text and the escaped rows.
pub fn log_rows(rows: &[Value], n: usize) -> (String, Value) {
    let shown = &rows[rows.len().saturating_sub(n)..];
    if shown.is_empty() {
        return ("no web requests logged".into(), json!({ "entries": [] }));
    }
    let mut out = format!(
        "last {} of {} requests (time, source, method, host+path, status, bytes, ms, cache, robots, outcome):\n",
        shown.len(),
        rows.len()
    );
    let mut escaped = Vec::new();
    for row in shown {
        let row = escape(row);
        let f = |k: &str| match &row[k] {
            Value::String(s) => s.clone(),
            Value::Null => "-".into(),
            v => v.to_string(),
        };
        let source = match &row["source"] {
            Value::String(s) => s.clone(),
            _ => f("role"),
        };
        out.push_str(&format!(
            "{}  {source}  {} {}{}  {}  {} B  {} ms  {}  {}  {}\n",
            f("t"),
            f("method"),
            f("host"),
            f("path"),
            f("status"),
            f("bytes"),
            f("ms"),
            f("cache"),
            f("robots"),
            f("outcome"),
        ));
        escaped.push(row);
    }
    out.pop();
    (out, json!({ "entries": escaped }))
}

/// Every string of a JSON value through `visible()`.
fn escape(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(visible(s)),
        Value::Array(a) => Value::Array(a.iter().map(escape).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (visible(k), escape(v))).collect()),
        v => v.clone(),
    }
}

/// `/web sources`: every registry source with its category, enabled, basis and state.
pub fn sources(web: &Web) -> (String, Value) {
    let registry = web.registry();
    let mut out = String::from("source  categories  enabled  basis  state\n");
    let mut rows = Vec::new();
    for s in registry.sources() {
        let enabled = s.disabled.is_none();
        let basis = match s.basis {
            Basis::Robots => "robots",
            Basis::ApiDocs => "api_docs",
        };
        let state = match registry.usable(&s.id) {
            Ok(()) => "ok".to_owned(),
            Err(why) => visible(&why),
        };
        let (id, categories) = (visible(&s.id), visible(&s.categories.join(",")));
        out.push_str(&format!(
            "{id}  {categories}  {}  {basis}  {state}\n",
            if enabled { "yes" } else { "no" }
        ));
        rows.push(
            json!({ "id": id, "title": visible(&s.title), "categories": categories,
                          "enabled": enabled, "basis": basis, "state": state }),
        );
    }
    out.pop();
    (out, json!({ "sources": rows }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(host: &str, path: &str) -> LogEntry {
        LogEntry {
            t: "2026-12-12T17:02:11Z".into(),
            session: Some("ses".into()),
            call: None,
            role: "fetch",
            source: Some("crates".into()),
            method: "GET".into(),
            host: host.into(),
            path: path.into(),
            status: Some(200),
            bytes: 2900,
            ms: 412,
            cache: "miss",
            robots: "allow",
            outcome: "ok",
        }
    }

    /// §1.2 and S23: `/web log` escapes control characters in every network string, and shows the last `n`.
    #[test]
    fn log_escapes_control_characters() {
        let entries = vec![
            entry("a.test", "/1"),
            entry("evil\u{1b}[2J.test", "/x\u{202e}\n[hae: fake]"),
        ];
        let (text, data) = log(&entries, 20);
        assert!(
            !text.contains('\u{1b}') && !text.contains('\u{202e}'),
            "{text}"
        );
        assert!(text.contains("evil\\u{1b}[2J.test"), "{text}");
        assert_eq!(text.lines().count(), 3, "{text}");
        let rows = data["entries"].as_array().unwrap();
        assert_eq!(rows[1]["host"], "evil\\u{1b}[2J.test");
        let (text, _) = log(&entries, 1);
        assert!(text.starts_with("last 1 of 2 requests"), "{text}");
        assert!(!text.contains("a.test"), "{text}");
        assert_eq!(log(&[], 5).0, "no web requests logged");
    }

    #[test]
    fn subcommands_split_and_need_a_stack() {
        assert_eq!(split("  log  5 "), ("log", "5"));
        assert_eq!(
            split("search tokio  semaphore"),
            ("search", "tokio  semaphore")
        );
        let ctx = super::super::test_support::ctx();
        let (text, error) = super::super::test_support::reply(&ctx, "/web");
        assert!(error);
        assert_eq!(text, NO_WEB);
        assert!(network(&ctx, "web", "log").is_none());
        assert!(matches!(
            network(&ctx, "search-web", "tokio").map(|n| n.job),
            Some(Job::Search(q)) if q == "tokio"
        ));
        assert!(matches!(
            network(&ctx, "web", "fetch https://a.test/ x").map(|n| n.job),
            Some(Job::Fetch(r)) if r == "https://a.test/ x"
        ));
    }
}
