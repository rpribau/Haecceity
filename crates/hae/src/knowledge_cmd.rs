//! `hae knowledge build|status|map|open <name>|more <name> <relation>|show <name>|find
//! [--all] <text> [--json]|purge [--yes]` (purge: KRET) (KC1, KNOWLEDGE-CORE.md §9; `map`, `more`, `show` UID-W4; `find
//! --all` TK1, KNOWLEDGE-CORE-2.md §4):
//! the project's knowledge store from the command line, for scripts and the e2e tests. Dispatched
//! after the config is loaded and before the API key, like `trust list`; it never calls a model.
//! The store is `<data_dir>/knowledge/<project hash>/core.sqlite` (§4.1); `build` runs the
//! deterministic extractors and applies their batches, the others only read.

use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use hae_config::LoadedConfig;
use hae_knowledge::query::for_human;
use hae_knowledge::{
    Answer, EXPIRED_KEEP_DAYS, NodeKind, Query, Relation, Scope, Seeds, SqliteStore, Stats, Store,
    registry, store_dir,
};
use hae_protocol::visible;

#[derive(Subcommand)]
pub enum KnowledgeCommand {
    /// Build or refresh the project's knowledge store from its files, git history and the memory
    /// files (deterministic; no model), then print its status.
    Build {
        /// Print `{"applied": …, "stats": …}`.
        #[arg(long)]
        json: bool,
    },
    /// Print the store's location, counts, size and last build.
    Status {
        /// Print `{"store": …, "stats": …}`.
        #[arg(long)]
        json: bool,
    },
    /// Open a node by label or key: its parents, groups of neighbours and evidence.
    Open {
        /// A label or key (`hae-core`, `file:src/main.rs`).
        #[arg(required = true, num_args = 1..)]
        name: Vec<String>,
        /// Print the answer as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The level-0 nodes' sizes, the links between them and their nesting (JSON, as the web
    /// page's map reads them).
    Map,
    /// One group of a node's neighbours, paged: `more pkg:. contains --offset 32`.
    More {
        /// A label or key.
        name: String,
        /// `contains`, `calls`, `imports`, …
        relation: String,
        /// The incoming group (`<-calls-`) instead of the outgoing one.
        #[arg(long = "in")]
        incoming: bool,
        /// `dependency`: a package's dependency group.
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long)]
        limit: Option<u32>,
        /// Print the answer as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The lines a node's evidence names (at most 200, scrubbed; what the map does not read,
    /// outside the project or in the knowledge store is refused).
    Show {
        #[arg(required = true, num_args = 1..)]
        name: Vec<String>,
    },
    /// Find the nodes that match some words, ranked.
    Find {
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
        /// Search every project registered on this machine (`<data_dir>/knowledge/me/
        /// registry.json`), each hit prefixed with its project's name.
        #[arg(long)]
        all: bool,
        /// Print the answer as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Your projects on this machine, their repositories, the links between them and, with a
    /// team, the cards your published sessions link to (`/knowledge me`).
    Me {
        /// Print the view as JSON (the `/knowledge me --json` shape).
        #[arg(long)]
        json: bool,
    },
    /// Delete an orphan store (a project whose folder is gone): `/knowledge status` lists them
    /// with their key and size. Asks first; nothing else deletes a store.
    Forget {
        /// The store's key (16 hex).
        key: String,
        /// Delete without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Delete every expired entry now (`/knowledge purge`); otherwise each goes 90 days after it
    /// expired. Asks first.
    Purge {
        /// Delete without asking.
        #[arg(long)]
        yes: bool,
    },
}

/// `hae knowledge build`: [`hae_core::knowledge::build_standalone`]. On a terminal one stderr
/// line follows what it reads (V0.3.1 §5.3), rewritten in place and cleared at the end; not on a
/// terminal the output is what it always was.
fn build(loaded: &LoadedConfig, data_dir: &Path, dir: &Path, json: bool) -> Result<ExitCode> {
    use std::io::{IsTerminal, Write};
    let progress = hae_core::knowledge::progress_for(&loaded.project_root);
    let shown = std::io::stderr().is_terminal().then(|| {
        let progress = progress.clone();
        let root = &loaded.project_root;
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut last = String::new();
            while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                let line = hae_tui::AppState::reading_words(&name, &progress.snapshot())
                    .unwrap_or_default();
                if line != last {
                    let mut err = std::io::stderr().lock();
                    let _ = write!(err, "\r\x1b[2K{line}");
                    let _ = err.flush();
                    last = line;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if !last.is_empty() {
                eprint!("\r\x1b[2K");
            }
        });
        (stop, thread)
    });
    let built =
        hae_core::knowledge::build_standalone(loaded, &loaded.project_root, data_dir, progress);
    if let Some((stop, thread)) = shown {
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = thread.join();
    }
    let built = built?;
    for note in &built.notes {
        eprintln!("{note}");
    }
    let (applied, stats) = (built.applied, built.stats);
    if json {
        println!(
            "{}",
            serde_json::json!({"applied": applied, "stats": stats})
        );
    } else {
        println!(
            "built: {} inserted, {} updated, {} expired, {} references resolved",
            applied.inserted, applied.updated, applied.expired, applied.resolved_refs
        );
        print_status(&dir.join("core.sqlite"), &stats);
    }
    Ok(ExitCode::SUCCESS)
}

/// T49-014: a verb that reads other projects or acts for the person refuses when a Haecceity
/// session started this process (`hae_config::UNDER_SESSION`, set on every child of a
/// session); in the person's own terminal it runs. Inside a session the same read is the
/// `knowledge`/`session_search` tool's forced ask, or the forced ask for this command.
pub fn refuse_under_session(verb: &str) -> Result<()> {
    if std::env::var_os(hae_config::UNDER_SESSION).is_some() {
        bail!(
            "`hae {verb}` reads other projects, acts for you or sends your key to a provider, \
             and a Haecceity session started this command; run it in your own terminal, or approve it when Haecceity asks"
        );
    }
    Ok(())
}

pub fn run(command: KnowledgeCommand, loaded: &LoadedConfig) -> Result<ExitCode> {
    let config = &loaded.config.knowledge;
    if !config.enabled {
        eprintln!("hae: the knowledge core is off (knowledge.enabled: false)");
        return Ok(ExitCode::SUCCESS);
    }
    let Some(data_dir) = hae_config::data_dir() else {
        bail!("no data directory (set HOME or XDG_DATA_HOME)");
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Neither reads this project's store (nor creates it).
    let command = match command {
        KnowledgeCommand::Me { json } => return me(loaded, &data_dir, json, now),
        KnowledgeCommand::Forget { key, yes } => return forget(&data_dir, &key, yes),
        command => command,
    };
    let root = &loaded.project_root;
    let dir = store_dir(&data_dir, root);
    if let KnowledgeCommand::Build { json } = command {
        return build(loaded, &data_dir, &dir, json);
    }
    let opening = || format!("opening the knowledge store in {}", dir.display());
    // A read verb creates nothing: the store read-only when it exists (`purge` writes; `build`
    // opened its own above).
    let store = if matches!(command, KnowledgeCommand::Purge { .. }) {
        SqliteStore::open(&dir, root, now).with_context(opening)?
    } else {
        match SqliteStore::open_read_only(&dir) {
            Ok(Some(store)) => store,
            Ok(None) => return no_store(command, &data_dir, root, now),
            Err(e) if e.is_damaged() => {
                return Err(anyhow::Error::new(e).context(format!(
                    "{}; it is damaged: `hae knowledge build` sets it aside and rebuilds it",
                    opening()
                )));
            }
            Err(e) => return Err(anyhow::Error::new(e).context(opening())),
        }
    };
    // FIND.md: a store this command brought up to the current format says why (read verbs never do).
    if let Some(note) = store.take_upgrade_note() {
        eprintln!("{note}");
    }
    match command {
        KnowledgeCommand::Build { .. } => unreachable!("built above"),
        KnowledgeCommand::Status { json } => {
            let stats = store.stats()?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({"store": store.path(), "stats": stats})
                );
            } else {
                print_status(&dir.join("core.sqlite"), &stats);
                if stats.nodes >= config.max_nodes {
                    println!(
                        "incomplete  knowledge.max_nodes ({}) reached: later symbols may be missing",
                        config.max_nodes
                    );
                }
                print_orphans(&data_dir);
            }
        }
        KnowledgeCommand::Open { name, json } => {
            let q = Query::Open {
                name: name.join(" "),
                limit: None,
            };
            print_answer(&store, &q, json)?;
        }
        KnowledgeCommand::Purge { yes } => return purge(&store, yes),
        KnowledgeCommand::Map => {
            println!("{}", serde_json::to_string(&store.overview()?)?);
        }
        KnowledgeCommand::More {
            name,
            relation,
            incoming,
            kind,
            offset,
            limit,
            json,
        } => {
            let Some(relation) = Relation::parse(&relation) else {
                bail!("unknown relation {}", visible(&relation));
            };
            let kind = match kind.as_deref().map(|k| (k, NodeKind::parse(k))) {
                Some((k, None)) => bail!("unknown kind {}", visible(k)),
                Some((_, kind)) => kind,
                None => None,
            };
            let q = Query::More {
                name,
                relation,
                outgoing: !incoming,
                kind,
                offset,
                limit,
            };
            print_answer(&store, &q, json)?;
        }
        KnowledgeCommand::Show { name } => {
            let q = Query::Open {
                name: name.join(" "),
                limit: Some(1),
            };
            let Answer::Opened(o) = store.answer(&q, &Seeds::default())? else {
                bail!("not one node: open it by its key");
            };
            let Some(path) = o.node.evidence.path.as_deref() else {
                bail!("{} has no lines in a file", visible(&o.node.key));
            };
            let secrets = hae_core::commands::secrets_of(loaded);
            let cfg = hae_core::knowledge::extract_config(config, root, secrets);
            let shown = hae_core::knowledge::show_lines(
                &cfg,
                Some(&data_dir),
                path,
                o.node.evidence.start,
                o.node.evidence.end,
            )
            .map_err(|e| anyhow::anyhow!(visible(&e)))?;
            for (n, line) in shown.lines {
                println!("{n:>5}  {}", hae_core::knowledge::show_line(&line));
            }
        }
        KnowledgeCommand::Find { text, all, json } => {
            let q = Query::Find {
                text: text.join(" "),
                kinds: Vec::new(),
                limit: None,
                scope: if all { Scope::All } else { Scope::Project },
            };
            if all {
                let own = Some((root.as_path(), &store as &dyn Store));
                let answer = registry::find_all(&data_dir, own, &q, &Seeds::default(), now)?;
                print_found(&answer, json)?;
            } else {
                print_answer(&store, &q, json)?;
            }
        }
        KnowledgeCommand::Me { .. } | KnowledgeCommand::Forget { .. } => {
            unreachable!("answered before the store opens")
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A read verb where this project has no store: said, and answered from what exists (`find
/// --all` reads the other projects' stores); nothing is made.
fn no_store(command: KnowledgeCommand, data_dir: &Path, root: &Path, now: u64) -> Result<ExitCode> {
    match command {
        KnowledgeCommand::Find {
            text,
            all: true,
            json,
        } => {
            let q = Query::Find {
                text: text.join(" "),
                kinds: Vec::new(),
                limit: None,
                scope: Scope::All,
            };
            let answer = registry::find_all(data_dir, None, &q, &Seeds::default(), now)?;
            print_found(&answer, json)?;
        }
        KnowledgeCommand::Status { json: true } => {
            println!("{}", serde_json::json!({"store": null, "stats": null}));
        }
        _ => {
            eprintln!(
                "hae: this project ({}) has no knowledge store yet; a session or \
                 `hae knowledge build` makes one",
                root.display()
            );
            if matches!(command, KnowledgeCommand::Status { .. }) {
                print_orphans(data_dir);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// `hae knowledge me`: the registry's view, and the team store's cards with a team.
fn me(loaded: &LoadedConfig, data_dir: &Path, json: bool, now: u64) -> Result<ExitCode> {
    let mut view = registry::me(data_dir);
    if let Some(team) = hae_core::team::RepoTeam::open(&loaded.config.team, data_dir, None) {
        use hae_core::team::TeamStore;
        if let Some(me) = team.me() {
            view.cards = hae_team::kanban::me_cards(
                &*team.store(),
                &me.account,
                loaded.config.team.stalled_days,
                now,
            )
            .unwrap_or_default();
        }
    }
    if json {
        println!("{}", serde_json::to_string(&view)?);
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "your projects: {} · repositories: {} · cards: {}",
        view.projects.len(),
        view.repositories.len(),
        view.cards.len()
    );
    for p in &view.projects {
        let gone = if p.missing {
            " · folder gone (store kept)"
        } else {
            ""
        };
        println!(
            "  {} ({} nodes{}){gone}",
            visible(&p.name),
            p.nodes,
            p.repository
                .as_deref()
                .map(|r| format!(", {}", visible(r)))
                .unwrap_or_default()
        );
    }
    for r in &view.repositories {
        println!(
            "  {}: {} project(s){}",
            visible(&r.label),
            r.projects.len(),
            if r.branches.is_empty() {
                String::new()
            } else {
                format!(
                    " (branches {})",
                    r.branches
                        .iter()
                        .map(|b| visible(b))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        );
    }
    for c in &view.cards {
        println!(
            "  card {} · {} · {} · {} session(s)",
            visible(&c.key),
            visible(&c.title),
            c.lane,
            c.sessions
        );
    }
    for l in &view.links {
        println!(
            "  {} ↔ {}: {} {} ({})",
            l.from,
            l.to,
            l.why,
            visible(&l.label),
            l.count
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// `hae knowledge forget <key>`: an orphan store deleted after the person says yes.
fn forget(data_dir: &Path, key: &str, yes: bool) -> Result<ExitCode> {
    let Some(orphan) = registry::orphans(data_dir)
        .into_iter()
        .find(|o| o.hash == key)
    else {
        // the refusal's words (a live project, no such store, not a key)
        match registry::forget(data_dir, key) {
            Err(e) => bail!("{e}"),
            Ok(_) => bail!("{key} was not listed as an orphan"),
        }
    };
    let what = orphan
        .root
        .clone()
        .or(orphan.repository.clone())
        .unwrap_or_else(|| "a project no longer registered".into());
    if !yes {
        use std::io::{BufRead, IsTerminal};
        if !std::io::stdin().is_terminal() {
            bail!("not a terminal: run `hae knowledge forget {key} --yes` to delete it");
        }
        eprint!(
            "delete the knowledge store {key} of {} ({} KiB)? It cannot be rebuilt once the \
             folder is gone. [y/N] ",
            visible(&what),
            orphan.bytes.div_ceil(1024)
        );
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        if !matches!(line.trim(), "y" | "Y" | "yes") {
            println!("kept {key}");
            return Ok(ExitCode::SUCCESS);
        }
    }
    let freed = registry::forget(data_dir, key).map_err(|e| anyhow::anyhow!(e))?;
    println!(
        "deleted the store {key} ({} KiB freed)",
        freed.div_ceil(1024)
    );
    Ok(ExitCode::SUCCESS)
}

/// `hae knowledge purge` (KRET, owner's decision 2026-12-19): every expired row deleted now
/// (the retention pass deletes them 90 days after they expired), after the person says yes.
fn purge(store: &SqliteStore, yes: bool) -> Result<ExitCode> {
    let n = store.expired_before(u64::MAX)?;
    if n == 0 {
        println!("no expired knowledge entries");
        return Ok(ExitCode::SUCCESS);
    }
    if !yes {
        use std::io::{BufRead, IsTerminal};
        if !std::io::stdin().is_terminal() {
            bail!("not a terminal: run `hae knowledge purge --yes` to delete them");
        }
        eprint!(
            "delete {n} expired knowledge entries now (otherwise each goes {EXPIRED_KEEP_DAYS} days after it expired)? [y/N] "
        );
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        if !matches!(line.trim(), "y" | "Y" | "yes") {
            println!("kept them");
            return Ok(ExitCode::SUCCESS);
        }
    }
    let deleted = store.purge_expired(u64::MAX, u64::MAX)?;
    println!(
        "deleted {deleted} expired knowledge {}",
        if deleted == 1 { "entry" } else { "entries" }
    );
    Ok(ExitCode::SUCCESS)
}

fn print_answer(store: &SqliteStore, q: &Query, json: bool) -> Result<()> {
    print_found(&store.answer(q, &Seeds::default())?, json)
}

fn print_found(answer: &Answer, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string(answer)?);
    } else {
        // `for_human` escapes every stored string; its newlines are the tree's.
        print!("{}", for_human(answer));
    }
    Ok(())
}

fn print_status(path: &Path, s: &Stats) {
    let last = s
        .last_build_at
        .map_or_else(|| "never".to_owned(), super::civil_date);
    println!("store       {}", visible(&path.display().to_string()));
    println!("files       {}", s.files);
    println!("nodes       {} ({} model-made)", s.nodes, s.model_nodes);
    println!("edges       {}", s.edges);
    println!("sessions    {}", s.sessions);
    println!("size        {} KiB", s.bytes_on_disk.div_ceil(1024));
    println!("last build  {last}");
}

/// The orphan stores (TK6): kept until `hae knowledge forget <key>`.
fn print_orphans(data_dir: &Path) {
    for o in registry::orphans(data_dir) {
        let what = o
            .root
            .as_deref()
            .or(o.repository.as_deref())
            .unwrap_or("a project no longer registered");
        println!(
            "orphan      {} ({}, {} KiB): `hae knowledge forget {}` deletes it",
            o.hash,
            visible(what),
            o.bytes.div_ceil(1024),
            o.hash
        );
    }
}
