//! Several connections on one engine's socket pair (SIDEBAR.md §2.3), for an engine whose parent (the
//! window program, `hae serve`) carries the lines of several pages. Each line is `<n>\t<wire message>`,
//! both ways, `n` a number the parent chose for one connection of one page. The first line of a new
//! `n` opens a connection and `<n>\t` alone closes it; a number is never used again. The engine's own
//! words to its parent start with `!`: `!\tidle` and `!\tbusy`. It never ends itself (D7).
//!
//! Behind `hae serve` ([`Transport::Behind`]) the first line of a new `n` is the parent's own,
//! `<n>\t!{"pairing":"<id>"}`: whose page it is, after the parent checked its token. Such a line
//! at any other place is a page's text, and no JSON.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hae_protocol::wire::{RequestId, Transport, codes};
use serde_json::json;
use tokio::io::{AsyncBufRead, AsyncWrite, AsyncWriteExt, BufWriter};
use tokio::sync::mpsc;

use crate::rpc::{Connection, OUT_QUEUE, error};
use crate::stdio::{answer, next_line};
use crate::{MAX_CONNECTIONS, MAX_MESSAGE_BYTES, Server};

/// How the parent keeps this engine.
#[derive(Debug, Clone, Copy)]
pub struct Parent {
    /// `--sleeps`: it is told when nothing lives here, and when something does again.
    pub sleeps: bool,
}

/// How often the terminals are looked at while one lives: they say nothing when they end.
const LOOK: Duration = Duration::from_secs(1);

/// One line for the parent.
enum Out {
    Word(&'static str),
    /// Not written once the connection is closed.
    Line(u64, Arc<AtomicBool>, String),
}

struct Page {
    connection: Connection,
    open: Arc<AtomicBool>,
    /// Takes what the connection's methods and chats say to the one writer.
    carry: tokio::task::JoinHandle<()>,
}

impl Page {
    fn close(self) {
        self.open.store(false, Ordering::Release);
        self.connection.close();
        self.carry.abort();
    }
}

/// Serves every connection until the parent closes the channel, or dies.
///
/// The parent reads this channel in a task or thread of its own: a full one stops the reading here.
pub(crate) async fn serve<R, W>(
    server: Arc<Server>,
    transport: Transport,
    parent: Parent,
    mut reader: R,
    writer: W,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (lines, rx) = mpsc::channel::<Out>(OUT_QUEUE);
    let write = tokio::spawn(write(writer, rx));
    let words = (parent.sleeps).then(|| tokio::spawn(say_rest(server.clone(), lines.clone())));
    let mut pages: HashMap<u64, Page> = HashMap::new();
    let mut closed: HashSet<u64> = HashSet::new();
    let mut line = Vec::new();
    // A number has at most 20 digits.
    while let Ok(Some(whole)) = next_line(&mut reader, &mut line, MAX_MESSAGE_BYTES + 21).await {
        let Some((n, message)) = split(&line) else {
            tracing::warn!(target: "hae::serve", "a line of the channel has no number: dropped");
            continue;
        };
        if closed.contains(&n) {
            // It crossed with the end of its connection.
            continue;
        }
        if message.trim_ascii().is_empty() {
            if let Some(page) = pages.remove(&n) {
                page.close();
                closed.insert(n);
            }
            continue;
        }
        if !pages.contains_key(&n) {
            let pairing = pairing(message);
            if transport == Transport::Behind && pairing.is_none() {
                tracing::warn!(target: "hae::serve", "a connection with no pairing: dropped");
                closed.insert(n);
                continue;
            }
            if pages.len() >= MAX_CONNECTIONS {
                let reply = error(
                    request_id(message),
                    codes::TOO_MANY_REQUESTS,
                    "too many connections",
                    None,
                );
                let open = Arc::new(AtomicBool::new(true));
                let _ = lines.send(Out::Line(n, open, reply)).await;
                continue;
            }
            let page = open(&server, transport, n, &lines);
            let page = pages.entry(n).or_insert(page);
            if transport == Transport::Behind {
                page.connection.of_pairing(pairing.unwrap_or_default());
                continue;
            }
        }
        let page = &pages[&n];
        if let Some(reply) = answer(&page.connection, message, whole) {
            let _ = lines.send(Out::Line(n, page.open.clone(), reply)).await;
        }
    }
    // The parent is gone, or died: nobody is left to answer, and the chats are saved now.
    for (_, page) in pages {
        page.close();
    }
    if let Some(words) = words {
        words.abort();
    }
    write.abort();
    Ok(())
}

fn open(server: &Arc<Server>, transport: Transport, n: u64, lines: &mpsc::Sender<Out>) -> Page {
    let (connection, mut out) = Connection::new(server.clone(), transport);
    let open = Arc::new(AtomicBool::new(true));
    let (lines, is_open) = (lines.clone(), open.clone());
    let carry = tokio::spawn(async move {
        while let Some(line) = out.recv().await {
            if (lines.send(Out::Line(n, is_open.clone(), line)).await).is_err() {
                return;
            }
        }
    });
    Page {
        connection,
        open,
        carry,
    }
}

/// `<n>\t<message>`.
fn split(line: &[u8]) -> Option<(u64, &[u8])> {
    let tab = line.iter().take(21).position(|b| *b == b'\t')?;
    let digits = &line[..tab];
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n = std::str::from_utf8(digits).ok()?.parse().ok()?;
    Some((n, &line[tab + 1..]))
}

/// The parent's own first line of a connection.
pub(crate) fn pairing_line(pairing: usize) -> String {
    format!("!{}", json!({ "pairing": pairing.to_string() }))
}

fn pairing(message: &[u8]) -> Option<usize> {
    let word: serde_json::Value = serde_json::from_slice(message.strip_prefix(b"!")?).ok()?;
    word["pairing"].as_str()?.parse().ok()
}

fn request_id(message: &[u8]) -> Option<RequestId> {
    let message: serde_json::Value = serde_json::from_slice(message).ok()?;
    serde_json::from_value(message.get("id")?.clone()).ok()
}

async fn write<W: AsyncWrite + Unpin>(
    writer: W,
    mut rx: mpsc::Receiver<Out>,
) -> std::io::Result<()> {
    // One write for the lines that are there already, not two for each.
    let mut writer = BufWriter::new(writer);
    while let Some(out) = rx.recv().await {
        match out {
            Out::Word(word) => writer.write_all(word.as_bytes()).await?,
            Out::Line(n, open, line) if open.load(Ordering::Acquire) => {
                writer.write_all(format!("{n}\t").as_bytes()).await?;
                writer.write_all(line.as_bytes()).await?;
                writer.write_all(b"\n").await?;
            }
            Out::Line(..) => {}
        }
        if rx.is_empty() {
            writer.flush().await?;
        }
    }
    Ok(())
}

/// D7: says `idle` when no chat and no terminal lives and no request is being answered, and `busy`
/// when one does again; each once. The parent decides what follows.
async fn say_rest(server: Arc<Server>, lines: mpsc::Sender<Out>) {
    let Some(slots) = &server.slots else { return };
    let mut said = None;
    loop {
        let terminals = (server.terminals.as_ref()).is_some_and(|t| t.any_live());
        let rests = slots.at_rest() && !terminals;
        if said != Some(rests) {
            let word = if rests { "!\tidle\n" } else { "!\tbusy\n" };
            if lines.send(Out::Word(word)).await.is_err() {
                return;
            }
            said = Some(rests);
        }
        // A terminal opens in a request, which is told; its end is not.
        tokio::select! {
            () = slots.rest_changed() => {}
            () = tokio::time::sleep(LOOK), if terminals => {}
        }
    }
}
