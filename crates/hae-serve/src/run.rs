//! `hae serve` (UI.md §3.1): the slots on a host, then either the wire on stdin/stdout
//! (`--stdio`) or the web UI and the WebSocket on `127.0.0.1` with the pairing link printed once,
//! `p` + Enter for a new link (only when stdin is a terminal), `--open` to hand the link to the
//! default browser, and Ctrl+C to stop: every slot closes and its session is saved.

use std::io::IsTerminal;
use std::sync::Arc;
use std::time::Duration;

use hae_host::{Host, Slots, SlotsConfig};
use hae_protocol::wire::ProjectInfo;
use tokio::io::AsyncBufReadExt;

use crate::{Options, Server, bind, serve, stdio::serve_stdio};

/// What `hae serve` was given (the host is built by the binary).
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub port: u16,
    pub open: bool,
    pub stdio: bool,
    /// `--yolo` passed the binary's checks.
    pub yolo_allowed: bool,
    /// `--max-sessions`, 1-16.
    pub max_sessions: u32,
    pub version: String,
}

/// How often idle slots are looked for.
const IDLE_CHECK: Duration = Duration::from_secs(30);

/// Runs the server; the exit code (2: the port could not be bound).
pub async fn run(host: Host, opts: RunOptions) -> u8 {
    let root = host.project_root().to_path_buf();
    // ST3a (§6.5, Q6): a weakening since the last start, said once in the banner (web only: a
    // stdio client is a program, not the person).
    let weakenings = match host.state_dir() {
        Some(state) if !opts.stdio => {
            hae_host::start_notice::say_once(state, hae_config::settings_log::Viewer::Serve)
        }
        _ => Vec::new(),
    };
    let project = ProjectInfo {
        root: root.display().to_string(),
        name: root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
    };
    let slots = Slots::new(
        Arc::new(host),
        SlotsConfig {
            max_live: opts.max_sessions as usize,
            yolo_allowed: opts.yolo_allowed,
            ..SlotsConfig::default()
        },
    );
    let idle = slots.spawn_idle_closer(IDLE_CHECK);
    let notice: crate::Notice = Arc::new(|line| eprintln!("{line}"));
    let mut options = Options {
        port: 0,
        project: project.clone(),
        yolo_allowed: opts.yolo_allowed,
        max_sessions: opts.max_sessions,
        version: opts.version.clone(),
    };
    // SB0 (SANDBOX-CHILDREN.md §4.5): never silent; the isolation's line when it is not full.
    let isolation = hae_config::child::isolation().and_then(hae_config::child::Mode::start_line);
    if opts.stdio {
        if let Some(line) = &isolation {
            eprintln!("{line}");
        }
        let server = Server::with_slots(options, notice, slots.clone());
        let stdin = tokio::io::BufReader::new(tokio::io::stdin());
        let result = serve_stdio(server, stdin, tokio::io::stdout()).await;
        slots.shutdown().await;
        idle.abort();
        return u8::from(result.is_err());
    }
    let listener = match bind(opts.port).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("hae: cannot listen on 127.0.0.1:{}: {e}", opts.port);
            return 2;
        }
    };
    options.port = listener.local_addr().map_or(opts.port, |a| a.port());
    let server = Server::with_slots(options, notice, slots.clone());
    let yolo = if opts.yolo_allowed {
        " · YOLO allowed"
    } else {
        ""
    };
    eprintln!(
        "Haecceity {} · web UI (alpha) · project {}{yolo}",
        opts.version,
        hae_protocol::visible(&project.name)
    );
    eprintln!("Serving on {} (this machine only)", server.origin());
    if let Some(line) = hae_host::home_warning(&root) {
        eprintln!("{line}");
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
    for line in &weakenings {
        eprintln!("{line}");
    }
    if opts.open {
        open_browser(&link);
    }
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
    eprintln!("Stopping: closing every session…");
    slots.shutdown().await;
    idle.abort();
    code
}

/// Hands `link` to the default browser. The link is on that command line for an instant: the
/// trust design's limit 1 (UI.md §3.2).
/// SB0 (SANDBOX-CHILDREN.md §4.4): outside the isolation, the opener by its fixed path only.
fn open_browser(link: &str) {
    use hae_config::child::{Class, std_command_as};
    let mut command = if cfg!(target_os = "macos") {
        std_command_as("/usr/bin/open", Class::Outside)
    } else if cfg!(target_os = "windows") {
        let mut c = std_command_as("cmd", Class::Outside);
        c.args(["/c", "start", ""]);
        c
    } else if let Some(opener) = hae_config::child::system_xdg_open() {
        std_command_as(opener, Class::Outside)
    } else {
        eprintln!("hae: no xdg-open in /usr/bin or /bin; open the link above yourself");
        return;
    };
    command
        .arg(link)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Err(e) = command.spawn() {
        eprintln!("hae: could not open a browser ({e}); open the link above yourself");
    }
}
