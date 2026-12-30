//! `hae serve` (UI.md §3.1): the slots on a host, then either the wire on stdin/stdout
//! (`--stdio`; `--app`, the desktop app's own channel) or the web UI and the WebSocket on `127.0.0.1` with the pairing link printed once,
//! `p` + Enter for a new link (only when stdin is a terminal), `--open` to open the link in the
//! default browser, and Ctrl+C to stop: every slot closes and its session is saved. The web UI's chats
//! run in one engine a place, which this process starts (`hub.rs`), or in this process where a
//! command of the agent can reach the port.

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hae_config::child::{Mode, SERVE_PORTS};
use hae_config::places::HOME;
use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::ProjectInfo;
use tokio::io::AsyncBufReadExt;

use crate::app::Channel;
use crate::hub::{self, Hub};
pub use crate::mux::Parent;
use crate::term::{self, Terminals};
use crate::{Options, Server, bind, bind_first, serve, stdio::serve_stdio};

/// What `hae serve` was given (the host is built by the binary).
pub struct RunOptions {
    /// `--port` (0: any free one); `None`: the first free of `SERVE_PORTS`.
    pub port: Option<u16>,
    pub open: bool,
    pub stdio: bool,
    /// `--app`: the desktop app's engine, on this channel.
    pub app: Option<Channel>,
    /// `--parent`: that channel carries several pages (SIDEBAR.md §2.3).
    pub parent: Option<Parent>,
    /// `--behind`: that parent is a `hae serve` whose pages come in at this port (SIDEBAR.md [S113]).
    pub behind: Option<u16>,
    /// `--model` and `--agent` as they were given, for the engine of the folder this was started in.
    pub first_args: Vec<OsString>,
    /// `--yolo` passed the binary's checks.
    pub yolo_allowed: bool,
    /// `--permission-mode`.
    pub start_mode: Option<hae_protocol::PermissionMode>,
    /// `--max-sessions`, 1-16.
    pub max_sessions: u32,
    pub version: String,
}

/// How often idle slots are looked for.
const IDLE_CHECK: Duration = Duration::from_secs(30);

/// How long the page `--open` hands to the browser is there (T113-002).
const FORWARD_FOR: Duration = Duration::from_secs(10);

/// Runs the server; the exit code (2: the port could not be bound).
pub async fn run(host: Host, opts: RunOptions) -> u8 {
    let root = host.project_root().to_path_buf();
    let data = host.data_dir().to_path_buf();
    // ST3a (§6.5, Q6): a weakening since the last start, said once in the banner (web only: a
    // stdio client is a program, not the person, and the app's page says it itself).
    // UPDATE.md §8: then a newer version that is known, on the same surface; nothing is asked for it.
    let notices = match host.state_dir() {
        Some(state) if !opts.stdio && opts.app.is_none() => {
            let viewer = hae_config::settings_log::Viewer::Serve;
            let mut lines = hae_host::start_notice::say_once(state, viewer);
            let check = host.loaded().config.update.check;
            if let Some(updates) = hae_host::update::Updates::here(state, check) {
                lines.extend(updates.start_lines());
            }
            lines
        }
        _ => Vec::new(),
    };
    let project = ProjectInfo {
        root: root.display().to_string(),
        name: match root.file_name() {
            // SIDEBAR.md §3: its folder is Haecceity's own and is not shown.
            _ if host.is_home() => "~".to_owned(),
            Some(name) => name.to_string_lossy().into_owned(),
            None => root.display().to_string(),
        },
    };
    let gone = host.is_gone();
    let no_folder = host.is_home();
    // SIDEBAR.md R7: never in a chat with no folder.
    let yolo_here = opts.yolo_allowed && !no_folder;
    let web = !opts.stdio && opts.app.is_none();
    let slots = |host: Host| {
        let slots = Slots::new(
            Arc::new(host),
            SlotsConfig {
                max_live: opts.max_sessions as usize,
                yolo_allowed: yolo_here,
                start_mode: opts.start_mode,
                under_parent: opts.parent.is_some() || (web && no_folder),
                one_place: web && no_folder,
                ..SlotsConfig::default()
            },
        );
        let idle = slots.spawn_idle_closer(IDLE_CHECK);
        (slots, idle)
    };
    let notice: crate::Notice = Arc::new(|line| eprintln!("{line}"));
    let mut options = Options {
        port: opts.behind.unwrap_or(0),
        project: project.clone(),
        yolo_allowed: yolo_here,
        max_sessions: opts.max_sessions,
        version: opts.version.clone(),
    };
    let mode = hae_config::child::isolation();
    // SB0 (SANDBOX-CHILDREN.md §4.5): never silent; the isolation's line when it is not full.
    let isolation = mode.and_then(Mode::start_line);
    if opts.stdio {
        if let Some(line) = &isolation {
            eprintln!("{line}");
        }
        let (slots, idle) = slots(host);
        let server = Server::with_slots(options, notice, slots.clone());
        let stdin = tokio::io::BufReader::new(tokio::io::stdin());
        let result = serve_stdio(server, stdin, tokio::io::stdout()).await;
        slots.shutdown().await;
        idle.abort();
        return u8::from(result.is_err());
    }
    if let Some(channel) = opts.app {
        // `hae serve` said it in this terminal already.
        if let Some(line) = &isolation
            && opts.behind.is_none()
        {
            eprintln!("{line}");
        }
        // SIDEBAR.md R17: no terminal where the project's folder is not there.
        let terminals = terminals_for(&host, opts.behind).filter(|_| !gone);
        let (slots, idle) = slots(host);
        let server = Server::with_terminals(options, notice, slots.clone(), terminals.clone());
        // The window closed or died, or Ctrl+C: the same end, every chat saved.
        let result = tokio::select! {
            served = channel.serve(server, opts.parent, opts.behind.is_some()) => served,
            _ = tokio::signal::ctrl_c() => Ok(()),
        };
        stop(&slots, terminals.as_deref()).await;
        idle.abort();
        return u8::from(result.is_err());
    }
    let (bound, wanted) = match opts.port {
        Some(port) => (bind(port).await, port.to_string()),
        None => {
            let (first, last) = (SERVE_PORTS.start(), SERVE_PORTS.end());
            (bind_first(SERVE_PORTS).await, format!("{first} to {last}"))
        }
    };
    let bound = bound.and_then(|l| Ok((l.local_addr()?.port(), l)));
    let (port, listener) = match bound {
        Ok(bound) => bound,
        Err(e) => {
            eprintln!("hae: cannot listen on 127.0.0.1:{wanted}: {e}");
            return 2;
        }
    };
    options.port = port;
    // SIDEBAR.md §2.2, R27: a parent of one engine a place where no command of the agent reaches the
    // port; else this process serves one place, as it did.
    let kept = term::kept_from_the_agent(mode, Some(port));
    let hub = kept.then(|| parent(&host, &opts, port, notice.clone()));
    let (hub, said) = hub.flatten().unzip();
    let (server, ends) = match hub {
        Some(hub) => {
            let watch = tokio::spawn(hub.clone().watch());
            let server = Server::with_hub(options, notice, hub.clone());
            (server, Ends::Engines(hub, watch))
        }
        None => {
            let terminals = terminals_for(&host, Some(port));
            let (slots, idle) = slots(host);
            let server = Server::with_terminals(options, notice, slots.clone(), terminals.clone());
            (server, Ends::Here(slots, terminals, idle))
        }
    };
    let allowed = match &ends {
        Ends::Engines(..) => opts.yolo_allowed,
        Ends::Here(..) => yolo_here,
    };
    let yolo = if allowed { " · YOLO allowed" } else { "" };
    let said = said.flatten();
    // T146-006: a folder that was refused is not the page's project.
    let what = match no_folder || said.is_some() {
        true => "chats with no folder".to_owned(),
        false => format!("project {}", hae_protocol::visible(&project.name)),
    };
    eprintln!("Haecceity {} · web UI (alpha) · {what}{yolo}", opts.version);
    eprintln!("Serving on {} (this machine only)", server.origin());
    if mode == Some(&Mode::Full) && !SERVE_PORTS.contains(&port) {
        eprintln!(
            "port {port} is not one the agent's commands are kept from: terminals are off, and a \
             command that reads your browser's files can act as the page. The page shows this \
             place alone."
        );
    }
    if let Some(line) = hae_host::home_warning(&root) {
        eprintln!("{line}");
    }
    if let Some(line) = said {
        eprintln!("{line} The page opens a chat with no folder.");
    }
    let link = server.new_link();
    eprintln!("Open this link once to pair your browser (valid 5 minutes):");
    eprintln!("  {link}");
    eprintln!(
        "Press p then Enter for a new link. Ctrl+C stops the server and saves every session."
    );
    if let Some(line) = &isolation {
        eprintln!("{line}");
    }
    for line in &notices {
        eprintln!("{line}");
    }
    let forward = (opts.open.then(|| open_browser(&data, &link)).flatten()).map(|forward| {
        tokio::spawn(async move {
            tokio::time::sleep(FORWARD_FOR).await;
            drop(forward);
        })
    });
    if std::io::stdin().is_terminal() {
        let server = server.clone();
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.trim().eq_ignore_ascii_case("p") {
                    eprintln!("New pairing link (the old one no longer works):");
                    eprintln!("  {}", server.new_link());
                }
            }
        });
    }
    let code = tokio::select! {
        served = serve(listener, server) => {
            if let Err(e) = served {
                eprintln!("hae: the server stopped: {e}");
            }
            1
        }
        _ = tokio::signal::ctrl_c() => 0,
    };
    if let Some(forward) = forward {
        // Its file goes with it.
        forward.abort();
        let _ = forward.await;
    }
    eprintln!("Stopping: closing every session…");
    match ends {
        Ends::Engines(hub, watch) => {
            hub.stop().await;
            watch.abort();
        }
        Ends::Here(slots, terminals, idle) => {
            stop(&slots, terminals.as_deref()).await;
            idle.abort();
        }
    }
    code
}

/// Where the chats of the web UI's server run, and so what ends with it.
enum Ends {
    /// In an engine a place.
    Engines(Arc<Hub>, tokio::task::JoinHandle<()>),
    /// In this process.
    Here(Slots, Option<Arc<Terminals>>, tokio::task::JoinHandle<()>),
}

/// This process as the parent of its engines (SIDEBAR.md §2.2), the folder it was started in on the list
/// (D10), and what to say of that folder; `None`, which was said: the list cannot be used.
fn parent(
    host: &Host,
    opts: &RunOptions,
    port: u16,
    notice: crate::Notice,
) -> Option<(Arc<Hub>, Option<&'static str>)> {
    let state = host.state_dir()?.to_path_buf();
    let program = hae_config::child::launcher()?.to_path_buf();
    let (first, said) = match host.is_home() {
        true => (HOME.to_owned(), None),
        false => match hub::started_in(&state, host.project_root()) {
            Ok(started) => started,
            Err(e) => {
                eprintln!("hae: {e}. The page shows this project alone.");
                return None;
            }
        },
    };
    let mut args = vec![
        "--max-sessions".into(),
        opts.max_sessions.to_string().into(),
    ];
    if let Some(mode) = opts.start_mode {
        args.extend(["--permission-mode".into(), mode.as_str().into()]);
    }
    let start = hub::Start {
        program,
        state,
        version: opts.version.clone(),
        port,
        args,
        yolo: opts.yolo_allowed,
        first,
        first_args: opts.first_args.clone(),
    };
    Some((Hub::new(start, notice), said))
}

/// The terminals of a person's page on this server, `port` being where it, or its parent, listens (`None`: the desktop
/// app's private channel); `None` where the agent's commands are not kept from them
/// (TERMINAL-PANE.md D2).
fn terminals_for(host: &Host, port: Option<u16>) -> Option<Arc<Terminals>> {
    let kept = term::kept_from_the_agent(hae_config::child::isolation(), port);
    kept.then(|| Terminals::new(term::Settings::new(host, std::env::vars_os())))
}

/// Every chat is saved while the page's shells end.
async fn stop(slots: &Slots, terminals: Option<&Terminals>) {
    tokio::join!(slots.shutdown(), async {
        if let Some(terminals) = terminals {
            terminals.shutdown().await;
        }
    });
}

/// T113-002: a page that only takes the browser on to the pairing link, in a file for this account
/// alone and in a folder no command of the agent reads (`hae_config::PAIRING_DIR`). The opener's
/// arguments, which every user of the machine can list, hold this file's path and not the link.
/// Removed when dropped.
struct Forward(PathBuf);

impl Forward {
    fn write(data: &Path, link: &str) -> std::io::Result<Self> {
        let folder = data.join(hae_config::PAIRING_DIR);
        let mut make = std::fs::DirBuilder::new();
        make.recursive(true);
        let mut new = std::fs::OpenOptions::new();
        new.write(true).create_new(true);
        #[cfg(unix)]
        {
            std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
            std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        }
        make.create(&folder)?;
        let path = folder.join(format!("{}.html", crate::pair::random_token()));
        let mut file = new.open(&path)?;
        let page = Self(path);
        // The link is an address of ours and base64url: nothing in it needs escaping.
        write!(
            file,
            "<!doctype html><meta charset=\"utf-8\"><title>Haecceity</title>\
             <meta http-equiv=\"refresh\" content=\"0;url={link}\">"
        )?;
        Ok(page)
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Opens `link` in the default browser by way of a [`Forward`], which must live until the browser
/// has read it; `None`: nothing was opened, which was said.
fn open_browser(data: &Path, link: &str) -> Option<Forward> {
    let Some(mut opener) = opener() else {
        eprintln!("hae: no xdg-open in /usr/bin or /bin; open the link above yourself");
        return None;
    };
    let opened = Forward::write(data, link).and_then(|forward| {
        opener
            .arg(&forward.0)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(forward)
    });
    opened
        .inspect_err(|e| {
            eprintln!("hae: could not open a browser ({e}); open the link above yourself");
        })
        .ok()
}

/// SB0 (SANDBOX-CHILDREN.md §4.4): outside the isolation, the opener by its fixed path only.
fn opener() -> Option<std::process::Command> {
    use hae_config::child::{Class, std_command_as};
    // Debug builds only: no test opens the person's browser.
    #[cfg(debug_assertions)]
    if let Some(test) = std::env::var_os("HAE_TEST_OPENER") {
        return Some(std_command_as(test, Class::Outside));
    }
    if cfg!(target_os = "macos") {
        Some(std_command_as("/usr/bin/open", Class::Outside))
    } else if cfg!(target_os = "windows") {
        let mut c = std_command_as("cmd", Class::Outside);
        c.args(["/c", "start", ""]);
        Some(c)
    } else {
        hae_config::child::system_xdg_open().map(|opener| std_command_as(opener, Class::Outside))
    }
}
