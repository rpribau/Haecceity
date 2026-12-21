//! `hae-search` (§3.13): `serve` answers `/v1` from its own index and runs the `HaecceityBot` crawler; `remove`
//! takes a URL or host down. A non-loopback `--listen` is refused unless `search.toml` has at least one key.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use hae_index::{CrawlBudget, Crawler, IndexLimits, LocalIndex};
use hae_net::{DomainList, Lists, Net, NetConfig};
use hae_search::api::{self, App, Withheld};
use hae_search::config::Config;
use hae_search::keys::Keys;
use hae_web::{CancellationToken, Url};

#[derive(Parser)]
#[command(
    name = "hae-search",
    version,
    about = "Self-hosted Haecceity search server: answers /v1/search from its own index and crawls as HaecceityBot"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Serve the /v1 API and run the crawler.
    Serve {
        /// Address to listen on. Anything but loopback needs at least one key in --config.
        #[arg(long, default_value = "127.0.0.1:7878")]
        listen: SocketAddr,
        /// Data folder (index, crawl frontier, cache, request log, removed.txt).
        #[arg(long)]
        data: Option<PathBuf>,
        /// search.toml: keys (SHA-256 hashes: `printf %s "$KEY" | shasum -a 256`), crawl budgets, seeds, lists.
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Take a URL or a whole host down: delete its stored pages and never serve it again. Stop the server first.
    Remove {
        /// `https://host/path` or `host`.
        target: String,
        #[arg(long)]
        data: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let r = match Cli::parse().cmd {
        Cmd::Serve {
            listen,
            data,
            config,
        } => serve(listen, data, config.as_deref()),
        Cmd::Remove { target, data } => remove(&target, data),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hae-search: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `$XDG_DATA_HOME/hae-search`, else `~/.local/share/hae-search`.
fn data_dir(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    given
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(|d| PathBuf::from(d).join("hae-search")))
        .or_else(|| std::env::home_dir().map(|h| h.join(".local/share/hae-search")))
        .context("no --data and no home folder")
}

fn private_dir(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn read_withheld(data: &Path) -> anyhow::Result<Withheld> {
    match std::fs::read_to_string(data.join("removed.txt")) {
        Ok(t) => Ok(Withheld::parse(&t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Withheld::default()),
        Err(e) => Err(e).context("reading removed.txt"),
    }
}

#[tokio::main]
async fn serve(
    listen: SocketAddr,
    data: Option<PathBuf>,
    config: Option<&Path>,
) -> anyhow::Result<()> {
    let cfg = match config {
        Some(p) => Config::load(p)?,
        None => Config::default(),
    };
    // Checked before anything is created or opened.
    if !listen.ip().is_loopback() {
        anyhow::ensure!(
            !cfg.keys.is_empty(),
            "refusing to listen on {listen} without API keys: add a [[keys]] entry to search.toml (--config), or listen on 127.0.0.1"
        );
        eprintln!(
            "serving plain HTTP on {listen}: put TLS in front (reverse proxy); keys travel in clear otherwise"
        );
    }
    let data = data_dir(data)?;
    private_dir(&data)?;
    let mut lists = Lists {
        allow: DomainList(cfg.allow_domains.clone()),
        deny: DomainList(cfg.deny_domains.clone()),
    };
    // §4.4: arXiv's terms forbid storing and serving its e-prints; the server's crawler never fetches them.
    lists
        .deny
        .0
        .extend(["arxiv.org".to_string(), "*.arxiv.org".to_string()]);
    let seeds = cfg
        .seeds
        .iter()
        .map(|s| {
            api::check_seed(s, &lists)
                .map_err(|why| anyhow::anyhow!("seed {s:?} in search.toml refused: {why}"))
        })
        .collect::<anyhow::Result<Vec<Url>>>()?;
    let withheld = read_withheld(&data)?;
    let index = Arc::new(LocalIndex::open(
        &data.join("index"),
        IndexLimits::default(),
    )?);
    let mut deny = lists.deny.clone();
    deny.0.extend(withheld.deny_patterns());
    let net = Net::new(NetConfig {
        allow: lists.allow.clone(),
        deny,
        cache_dir: data.join("cache"),
        cache_max_bytes: 500 << 20,
        log_file: Some(data.join("log.jsonl")),
        global_inflight: 16,
    })?;
    let crawler = Arc::new(
        Crawler::new(
            net,
            index.clone(),
            &data.join("crawl.sqlite"),
            cfg.crawl.clone(),
        )?
        .without_pdfs(),
    );
    let gone = index.purge(&|h| withheld.host(h) || lists.deny.matches(h, None));
    if gone > 0 {
        tracing::info!("removed {gone} stored pages of removed or denied hosts");
    }
    crawler.seed(&seeds)?;
    let app = Arc::new(App {
        index: index.clone(),
        crawler: Some(crawler.clone()),
        keys: Keys::new(cfg.keys),
        lists,
        withheld,
        operator_contact: cfg.operator_contact,
    });
    let cancel = CancellationToken::new();
    let crawl = tokio::spawn(crawl_loop(crawler, app.clone(), cancel.clone()));
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    tracing::info!("hae-search on http://{listen}, data in {}", data.display());
    axum::serve(
        listener,
        api::router(app).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    cancel.cancel();
    let _ = crawl.await;
    index.flush();
    Ok(())
}

/// The continuous crawler: ten-minute runs; a minute's pause when a run found nothing to do. After each run the
/// removed URLs are deleted again, in case a recrawl stored one.
async fn crawl_loop(crawler: Arc<Crawler>, app: Arc<App>, cancel: CancellationToken) {
    while !cancel.is_cancelled() {
        let budget = CrawlBudget {
            duration: Duration::from_secs(600),
            max_pages: u32::MAX,
        };
        let report = crawler.run(budget, cancel.clone()).await;
        for u in app.withheld.urls() {
            let _ = app.index.remove(u);
        }
        if report.pages == 0 {
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = tokio::time::sleep(Duration::from_secs(60)) => {}
            }
        }
    }
}

fn remove(target: &str, data: Option<PathBuf>) -> anyhow::Result<()> {
    let data = data_dir(data)?;
    let index = LocalIndex::open(&data.join("index"), IndexLimits::default())?;
    let stopped =
        "the server is running (it holds the index); stop it, run remove again, then start it";
    let (line, n) = if target.contains("://") {
        let url = Url::parse(target).context("not a URL")?;
        (
            url.to_string(),
            usize::from(index.remove(&url).context(stopped)?),
        )
    } else {
        let host = Url::parse(&format!("https://{target}/"))
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .context("not a host name")?;
        // Fails, deleting nothing, when another process holds the writer.
        let root = index
            .remove(&Url::parse(&format!("https://{host}/"))?)
            .context(stopped)?;
        let suffix = format!(".{host}");
        let n = index.purge(&|h| h == host || h.ends_with(&suffix));
        (host, n + usize::from(root))
    };
    index.flush();
    drop(index);
    use std::io::Write;
    let path = data.join("removed.txt");
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    writeln!(opts.open(&path).context("opening removed.txt")?, "{line}")?;
    println!(
        "removed {n} stored page(s); {line} is never served again (listed in {})",
        path.display()
    );
    Ok(())
}
