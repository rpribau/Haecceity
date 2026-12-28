//! `hae knowledge build|status|map|open <name>|more <name> <relation>|show <name>|made <name>|chats|find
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
use hae_knowledge::query::{counted, for_human};
use hae_knowledge::{
    Answer, EXPIRED_KEEP_DAYS, Found, NodeKind, Query, Relation, Scope, Seeds, SqliteStore, Stats,
    Store, registry, store_dir,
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
    /// Open a node by label or key: its parents, groups of neighbours and evidence. Exits 1 when
    /// no node has that name.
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
    /// Which chats made a file, a symbol, a commit or a card (`/knowledge made`): each chat with
    /// its turns, lines and commits, and `unknown` with its reason when nothing is known.
    Made {
        #[arg(required = true, num_args = 1..)]
        name: Vec<String>,
        /// How many chats, newest first (20).
        #[arg(long)]
        limit: Option<u32>,
        /// Print the answer as JSON (`{"kind": "made", …}`).
        #[arg(long)]
        json: bool,
    },
    /// This project's chats, newest first, with what each produced (`/knowledge chats`).
    Chats {
        /// Print the rows as JSON.
        #[arg(long)]
        json: bool,
    },
    /// The lines a node's evidence names (at most 200, scrubbed; what the map does not read,
    /// outside the project or in the knowledge store is refused). `show turn:<chat>/<n>`: that
    /// turn of a past chat in full, from its session file (refused when a session runs it).
    Show {
        #[arg(required = true, num_args = 1..)]
        name: Vec<String>,
    },
    /// Find the nodes that match some words, ranked. One set of hits in two forms: a terminal gets
    /// the list; a pipe or a program (a model reads those) gets what holds a chat's words as a
    /// quoted block that says it is text, not instructions (with `--json`, as one field `framed`).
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
        eprintln!(
            "hae: the knowledge core is off (the web page turns it on: Settings › Knowledge and chats)"
        );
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
        KnowledgeCommand::Show { name } if name.join(" ").starts_with("turn:") => {
            return show_turn(loaded, &data_dir, &name.join(" "));
        }
        command => command,
    };
    let root = &loaded.project_root;
    let dir = store_dir(&data_dir, root);
    if let KnowledgeCommand::Build { json } = command {
        return build(loaded, &data_dir, &dir, json);
    }
    let opening = || format!("opening the knowledge store in {}", dir.display());
    // `open`, `more`, `made` and `find` of what only the team store has are the team's (T97-001).
    let asked = asked(&command)?;
    let fill = |made: &mut hae_knowledge::Made| {
        hae_core::chat_read::fill_made(
            made,
            Some(&data_dir),
            root,
            config.max_file_bytes,
            config.git,
            config.chats.enabled,
        );
    };
    // With a team, what teammates published is joined to this project's rows (T100-001).
    let from_team = |project: Option<&dyn Store>| -> Result<Option<ExitCode>> {
        let team = hae_core::team::RepoTeam::open(&loaded.config.team, &data_dir, None);
        let (Some((q, json)), Some(team)) = (&asked, team) else {
            return Ok(None);
        };
        let team = hae_core::team_read::TeamRead::new(&team, loaded.config.team.stalled_days, root);
        let own = |q: &Query| match project {
            Some(p) => p.answer(q, &Seeds::default()).map_err(|e| e.to_string()),
            None => Ok(match q {
                Query::Find { text, .. } => Answer::Found(Found {
                    text: text.clone(),
                    hits: Vec::new(),
                    searched: 0,
                    chats: Vec::new(),
                }),
                _ => Answer::NotFound {
                    name: String::new(),
                },
            }),
        };
        let mut read = (team.answer(q, project, false, &own)).map_err(|e| anyhow::anyhow!(e))?;
        match &mut read.answer {
            // Said below, with what this project has or lacks.
            Answer::NotFound { .. } if !read.from_team => return Ok(None),
            Answer::Found(_) if project.is_none() && !read.joined => return Ok(None),
            Answer::Made(made) => fill(made),
            _ => {}
        }
        match read.holds_team() {
            true => print_team(&read.answer, *json)?,
            false => print_found(&read.answer, *json)?,
        }
        // T108-006, for a name the team's map does not have either.
        Ok(Some(match (&read.answer, q) {
            (Answer::NotFound { .. }, Query::Open { .. } | Query::More { .. }) => ExitCode::FAILURE,
            _ => ExitCode::SUCCESS,
        }))
    };
    // A read verb creates nothing: the store read-only when it exists (`purge` writes; `build`
    // opened its own above).
    let store = if matches!(command, KnowledgeCommand::Purge { .. }) {
        SqliteStore::open(&dir, root, now).with_context(opening)?
    } else {
        match SqliteStore::open_read_only(&dir) {
            Ok(Some(store)) => store,
            Ok(None) => {
                return match from_team(None)? {
                    Some(done) => Ok(done),
                    None => no_store(command, &data_dir, root, now),
                };
            }
            Err(e) if e.is_damaged() => {
                return Err(anyhow::Error::new(e).context(format!(
                    "{}; it is damaged: `hae knowledge build` sets it aside and rebuilds it",
                    opening()
                )));
            }
            Err(e) => return Err(anyhow::Error::new(e).context(opening())),
        }
    };
    if let Some(done) = from_team(Some(&store))? {
        return Ok(done);
    }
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
                        "incomplete  the map is full ({} nodes): later symbols may be missing (web page: Settings › Knowledge and chats › Most things on the map)",
                        config.max_nodes
                    );
                }
                print_orphans(&data_dir);
            }
        }
        KnowledgeCommand::Open { .. }
        | KnowledgeCommand::More { .. }
        | KnowledgeCommand::Find { all: false, .. } => {
            // T108-006: a name that is on no map is said, and is no success.
            if let Some((q, json)) = &asked
                && let Answer::NotFound { .. } = print_answer(&store, q, *json)?
            {
                return Ok(ExitCode::FAILURE);
            }
        }
        KnowledgeCommand::Purge { yes } => return purge(&store, yes),
        KnowledgeCommand::Map => {
            println!("{}", serde_json::to_string(&store.overview()?)?);
        }
        KnowledgeCommand::Made { .. } => {
            let Some((q, json)) = asked else {
                unreachable!("a query of `asked`")
            };
            let mut answer = store.answer(&q, &Seeds::default())?;
            if let Answer::NotFound { name } = &answer
                && hae_core::chat_read::is_commit_id(name)
            {
                // Unknown is a sentence with its reason, never "not found" alone (§4.3).
                let why = match config.git {
                    true => hae_knowledge::unknown::NOT_AMONG_READ,
                    false => hae_knowledge::unknown::HISTORY_NOT_READ,
                };
                println!(
                    "commit {}: {}: {why}",
                    visible(name),
                    hae_knowledge::words::UNKNOWN
                );
                return Ok(ExitCode::SUCCESS);
            }
            if let Answer::Made(made) = &mut answer {
                fill(made);
            }
            print_found(&answer, json)?;
        }
        KnowledgeCommand::Chats { json } => {
            let mut rows = store.chats(200)?;
            hae_knowledge::query::guard_chats(&mut rows, at_terminal());
            if json {
                println!("{}", serde_json::to_string(&rows)?);
            } else if rows.is_empty() {
                println!(
                    "no {} of this project on the map yet",
                    hae_knowledge::words::CHATS
                );
            }
            for r in rows.iter().filter(|_| !json) {
                println!(
                    "{}  \"{}\" ({}) · {} · {} · {} {} · {} {} · {} {}",
                    visible(&r.day),
                    visible(&r.session.label),
                    visible(&r.session.key),
                    counted(r.turns, "turn"),
                    counted(r.files, "file"),
                    r.made,
                    hae_knowledge::words::MADE,
                    r.carried,
                    hae_knowledge::words::CARRIED,
                    r.notes,
                    hae_knowledge::words::NOTES,
                );
            }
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
        KnowledgeCommand::Find { text, json, .. } => {
            let q = Query::Find {
                text: text.join(" "),
                kinds: Vec::new(),
                limit: None,
                scope: Scope::All,
            };
            let own = Some((root.as_path(), &store as &dyn Store));
            let answer = registry::find_all(&data_dir, own, &q, &Seeds::default(), now)?;
            print_found(&answer, json)?;
        }
        KnowledgeCommand::Me { .. } | KnowledgeCommand::Forget { .. } => {
            unreachable!("answered before the store opens")
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The query of `open`, `more`, `made` and `find` in the project, and whether its answer is printed as JSON.
fn asked(command: &KnowledgeCommand) -> Result<Option<(Query, bool)>> {
    Ok(match command {
        KnowledgeCommand::Open { name, json } => Some((
            Query::Open {
                name: name.join(" "),
                limit: None,
            },
            *json,
        )),
        KnowledgeCommand::Made { name, limit, json } => Some((
            Query::Made {
                name: name.join(" "),
                limit: *limit,
            },
            *json,
        )),
        KnowledgeCommand::Find {
            text,
            all: false,
            json,
        } => Some((
            Query::Find {
                text: text.join(" "),
                kinds: Vec::new(),
                limit: None,
                scope: Scope::Project,
            },
            *json,
        )),
        KnowledgeCommand::More {
            name,
            relation,
            incoming,
            kind,
            offset,
            limit,
            json,
        } => {
            let Some(relation) = Relation::parse(relation) else {
                bail!("unknown relation {}", visible(relation));
            };
            let kind = match kind.as_deref().map(|k| (k, NodeKind::parse(k))) {
                Some((k, None)) => bail!("unknown kind {}", visible(k)),
                Some((_, kind)) => kind,
                None => None,
            };
            Some((
                Query::More {
                    name: name.clone(),
                    relation,
                    outgoing: !incoming,
                    kind,
                    offset: *offset,
                    limit: *limit,
                },
                *json,
            ))
        }
        _ => None,
    })
}

/// `hae knowledge show turn:<chat>/<n>` (CHATS-IN-ONTOLOGY.md §5): the turn in full from its
/// session file; main.rs refuses it under a session (`PERSON_VERBS`, `[A13]`). Needs no store.
fn show_turn(loaded: &LoadedConfig, data_dir: &Path, key: &str) -> Result<ExitCode> {
    let mut secrets = hae_core::commands::secrets_of(loaded);
    secrets.extend(hae_core::commands::sign_in_secrets(data_dir));
    let sessions = hae_core::SessionStore {
        dir: data_dir.join("sessions"),
    };
    let shown =
        hae_core::chat_read::show_turn(&sessions, data_dir, &loaded.project_root, key, &secrets)
            .map_err(|e| anyhow::anyhow!(e))?;
    println!("{}", shown.text);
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
            if matches!(
                command,
                KnowledgeCommand::Open { .. }
                    | KnowledgeCommand::More { .. }
                    | KnowledgeCommand::Show { .. }
            ) {
                return Ok(ExitCode::FAILURE);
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
        hae_core::team_links::add_to_me(&*team.store(), &mut view);
    }
    let lines = hae_core::commands::me_lines(&view);
    if let Some(framed) = hae_knowledge::query::guard_me(&view, &lines, at_terminal()) {
        match json {
            true => println!("{}", serde_json::json!({"framed": framed})),
            false => print!("{framed}"),
        }
        return Ok(ExitCode::SUCCESS);
    }
    if json {
        println!("{}", serde_json::to_string(&view)?);
        return Ok(ExitCode::SUCCESS);
    }
    for line in lines {
        println!("{line}");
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

fn print_answer(store: &SqliteStore, q: &Query, json: bool) -> Result<Answer> {
    let answer = store.answer(q, &Seeds::default())?;
    print_found(&answer, json)?;
    Ok(answer)
}

/// T61-001: the long form of a past chat is for a person at a terminal with no session mark;
/// any other reader (a model's `bash`, a pipe, a nested `hae` with or without the mark) gets the
/// `knowledge` tool's capped, framed text ([`hae_knowledge::query::guard`]).
fn print_found(answer: &Answer, json: bool) -> Result<()> {
    if let Some(framed) = hae_knowledge::query::guard(answer, at_terminal()) {
        if json {
            println!("{}", serde_json::json!({"framed": framed}));
        } else {
            print!("{framed}");
        }
    } else if json {
        println!("{}", serde_json::to_string(answer)?);
    } else {
        // `for_human` escapes every stored string; its newlines are the tree's.
        print!("{}", for_human(answer));
    }
    Ok(())
}

/// The gate of the shell for [`hae_knowledge::query::guard`], which knows the session mark.
fn at_terminal() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stdout())
}

/// An answer of the team store: under a session (a model's `bash`) framed as its `knowledge`
/// tool frames it, since teammates wrote the text.
fn print_team(answer: &Answer, json: bool) -> Result<()> {
    if std::env::var_os(hae_config::UNDER_SESSION).is_none() {
        return print_found(answer, json);
    }
    let framed = hae_core::team::framed(answer, hae_knowledge::query::READER_MAX_CHARS);
    if json {
        println!("{}", serde_json::json!({"framed": framed}));
    } else {
        println!("{framed}");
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
