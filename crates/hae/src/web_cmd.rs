//! `hae web search|fetch|sources|log|index|crawl` (WEB-ENGINE.md §1.3, WE12): the web engine from the
//! command line, with no model. Dispatched after the config is loaded and before the API key, like
//! `hae knowledge`. The engine is the one `hae_core::web::build` gives every front end (the same
//! robots, SSRF rules, domain lists, caps, cache, request log and index); the text is printed by the
//! functions `/web` uses (`hae_core::commands::web`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use hae_config::LoadedConfig;
use hae_core::commands::web as cmd;
use hae_core::web::WebStack;
use hae_web::engine::CheckOutcome;
use hae_web::{CancellationToken, Category, Format, Recency};

/// The session id of the command line's requests in the log.
const SESSION: &str = "cli";

#[derive(Subcommand)]
pub enum WebCommand {
    /// Search with the engine and print the ranked, cited passages (no model, no permission ask).
    Search {
        /// The query (several words are joined with spaces).
        #[arg(required = true, num_args = 1..)]
        query: Vec<String>,
        /// reference, docs, code, packages, qa, papers, security, standards or news.
        #[arg(long)]
        category: Option<String>,
        /// Ask only these registry sources (comma-separated ids, see `hae web sources`).
        #[arg(long, value_delimiter = ',')]
        sources: Vec<String>,
        /// Search inside this host only.
        #[arg(long)]
        site: Option<String>,
        /// day, week, month or year.
        #[arg(long)]
        recency: Option<String>,
        /// Do not read the result pages: the sources' own answers only.
        #[arg(long)]
        no_read: bool,
        /// Print the result as JSON (the `/v1/search` schema).
        #[arg(long)]
        json: bool,
    },
    /// Fetch one page under `webfetch`'s rules and print its text.
    Fetch {
        /// An http:// or https:// URL.
        url: String,
        /// Return the page's headings and the passages that best match this query.
        #[arg(long)]
        query: Option<String>,
        /// markdown, text or html (the sanitised DOM).
        #[arg(long, default_value = "markdown")]
        format: String,
    },
    /// List the registry's sources (id, categories, enabled, basis, state).
    Sources {
        /// Send one request to each usable source (its robots.txt first) and print ok or the failure.
        #[arg(long)]
        check: bool,
    },
    /// Print the request log file (`<state_dir>/web/log.jsonl`).
    Log {
        /// The last N records.
        #[arg(long, default_value_t = 50)]
        last: usize,
        /// Delete the log file and its rotated copy.
        #[arg(long)]
        clear: bool,
    },
    /// The local index of pages your sessions read (`<data_dir>/web/index`).
    Index {
        #[command(subcommand)]
        command: IndexCommand,
    },
    /// Run the opt-in crawler (`HaecceityBot`) in this process until the duration or the day's budget ends.
    Crawl {
        /// How long: `90s`, `2m`, `1h` (at most 2h).
        #[arg(long = "for", value_name = "DURATION", value_parser = duration)]
        duration: Duration,
    },
}

#[derive(Subcommand)]
pub enum IndexCommand {
    /// Pages, hosts and size.
    Stats,
    /// Remove every page (they come back as you search).
    Clear,
    /// Write your own copy of the index as JSON lines (url, title, fetched, text) to FILE.
    Export { file: PathBuf },
}

/// `90s`, `2m`, `1h`, a bare number of minutes; 1 s to 2 h.
fn duration(s: &str) -> Result<Duration, String> {
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = n.parse().map_err(|_| format!("not a duration: {s}"))?;
    let secs = match unit {
        "s" => n,
        "" | "m" => n * 60,
        "h" => n * 3600,
        _ => return Err(format!("not a duration: {s} (use 90s, 2m or 1h)")),
    };
    if !(1..=2 * 3600).contains(&secs) {
        return Err("the duration must be 1s to 2h".into());
    }
    Ok(Duration::from_secs(secs))
}

fn parse<T: serde::de::DeserializeOwned>(what: &str, value: &str) -> Result<T> {
    serde_json::from_value(serde_json::Value::String(value.to_ascii_lowercase()))
        .with_context(|| format!("unknown {what}: {value}"))
}

pub async fn run(
    command: WebCommand,
    loaded: &LoadedConfig,
    config_dir: Option<PathBuf>,
) -> Result<ExitCode> {
    let data = hae_config::data_dir().context("cannot determine the data directory")?;
    let state = hae_config::state_dir();
    if let WebCommand::Log { last, clear } = command {
        return log(
            &state.unwrap_or_else(|| data.clone()).join("web"),
            last,
            clear,
        );
    }
    let stack = hae_core::web::build(loaded, &data, state.as_deref(), config_dir.as_deref())?;
    for w in &stack.warnings {
        eprintln!("{}", hae_protocol::visible(w));
    }
    // Ctrl+C ends the process; the crawler's frontier is kill-safe (WE10).
    let cancel = CancellationToken::new();
    match command {
        WebCommand::Search {
            query,
            category,
            sources,
            site,
            recency,
            no_read,
            json,
        } => {
            let mut args = cmd::search_args(&query.join(" "));
            args.category = category
                .map(|c| parse::<Category>("category", &c))
                .transpose()?;
            args.recency = recency
                .map(|r| parse::<Recency>("recency", &r))
                .transpose()?;
            args.sources = sources;
            args.site = site;
            args.read = !no_read;
            let result = cmd::search(&stack, SESSION, args, &cancel)
                .await
                .map_err(anyhow::Error::msg)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result.to_json())?);
            } else {
                println!("{}", result.render());
            }
        }
        WebCommand::Fetch { url, query, format } => {
            let format = parse::<Format>("format", &format)?;
            let page = cmd::fetch(&stack, SESSION, &url, query, format, &cancel)
                .await
                .map_err(anyhow::Error::msg)?;
            println!("{}", page.render());
        }
        WebCommand::Sources { check: false } => println!("{}", cmd::sources(&stack.web).0),
        WebCommand::Sources { check: true } => return check(&stack, &cancel).await,
        WebCommand::Index { command } => index(&stack, command)?,
        WebCommand::Crawl { duration } => {
            let c = &loaded.config.web.crawl;
            let cfg = cmd::CrawlConfig {
                pages_per_day: c.pages_per_day,
                pages_per_host_per_day: c.pages_per_host_per_day,
            };
            let report = cmd::crawl(&stack, &data, cfg, duration, &cancel)
                .await
                .map_err(anyhow::Error::msg)?;
            println!("{}", cmd::crawl_text(&report));
        }
        WebCommand::Log { .. } => unreachable!("answered before the engine is built"),
    }
    Ok(ExitCode::SUCCESS)
}

/// `sources --check`: one request per source, in series, with the source's own probe input (its `robots.txt`
/// first, no read phase). The engine decides each outcome (`Web::check_source`): `fail` is a refused probe, a failed
/// answer or a broken mapping; `slow` is a timeout and does not fail the check (T47-005).
async fn check(stack: &WebStack, cancel: &CancellationToken) -> Result<ExitCode> {
    let mut failed = 0;
    for s in stack.web.registry().sources() {
        let id = hae_protocol::visible(&s.id);
        match stack.web.check_source(&s.id).await {
            CheckOutcome::Ok => println!("{id}: ok"),
            CheckOutcome::Fail(why) => {
                failed += 1;
                println!("{id}: fail ({})", hae_protocol::visible(&why));
            }
            CheckOutcome::Slow => println!(
                "{id}: slow (no answer within {} s)",
                hae_web::engine::SOURCE_TIMEOUT.as_secs()
            ),
            CheckOutcome::Skipped(why) => {
                println!("{id}: skipped ({})", hae_protocol::visible(&why))
            }
        }
        if cancel.is_cancelled() {
            break;
        }
    }
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn index(stack: &WebStack, command: IndexCommand) -> Result<()> {
    match command {
        IndexCommand::Stats => println!("{}", cmd::index_stats(stack).0),
        IndexCommand::Clear => {
            println!("{}", cmd::index_clear(stack).map_err(anyhow::Error::msg)?.0)
        }
        IndexCommand::Export { file } => {
            let Some(index) = &stack.index else {
                bail!(
                    "the local index is off (turned off in the web page, Settings › Web › Remember the pages it read, or it did not open)"
                );
            };
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
            let mut out = std::io::BufWriter::new(
                opts.open(&file)
                    .with_context(|| format!("cannot write {}", file.display()))?,
            );
            index.export(&mut out);
            out.flush()?;
            println!(
                "wrote {} (your own copy of pages you fetched; the pages keep their authors' rights)",
                file.display()
            );
        }
    }
    Ok(())
}

/// `log`: the file's last `last` records, escaped; `--clear` deletes it and its rotated copy.
fn log(dir: &Path, last: usize, clear: bool) -> Result<ExitCode> {
    let file = dir.join("log.jsonl");
    if clear {
        for f in [file.clone(), dir.join("log.jsonl.1")] {
            match std::fs::remove_file(&f) {
                Ok(()) => println!("removed {}", f.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => bail!("cannot remove {}: {e}", f.display()),
            }
        }
        return Ok(ExitCode::SUCCESS);
    }
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => bail!("cannot read {}: {e}", file.display()),
    };
    let rows: Vec<serde_json::Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    println!("{}", cmd::log_rows(&rows, last.max(1)).0);
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration("90s"), Ok(Duration::from_secs(90)));
        assert_eq!(duration("2m"), Ok(Duration::from_secs(120)));
        assert_eq!(duration("2"), Ok(Duration::from_secs(120)));
        assert_eq!(duration("1h"), Ok(Duration::from_secs(3600)));
        assert!(duration("3h").is_err());
        assert!(duration("0s").is_err());
        assert!(duration("2 m").is_err());
        assert!(duration("soon").is_err());
    }
}
