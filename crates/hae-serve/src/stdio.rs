//! The stdio transport (WIRE §2, `hae serve --stdio`): one JSON object per line in, one per
//! line out. No pairing and never a trust decision: `initialize` reports `paired: false` and drops
//! `trust_screen`. A line over the size limit is answered -32600 and skipped. One writer task
//! writes the inline answers and the outgoing queue (method answers, notifications) in order. The
//! desktop app's channel ([`crate::app`]) has the same lines.

use std::sync::Arc;

use hae_protocol::wire::{Transport, codes};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufWriter,
};
use tokio::sync::mpsc;

use crate::rpc::{Connection, Outcome, error};
use crate::{MAX_MESSAGE_BYTES, Server};

/// Serves one connection until `reader` ends; then its subscriptions end and what is queued is
/// written.
pub async fn serve_stdio<R, W>(server: Arc<Server>, reader: R, writer: W) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    serve_lines(server, Transport::Stdio, reader, writer).await
}

pub(crate) async fn serve_lines<R, W>(
    server: Arc<Server>,
    transport: Transport,
    mut reader: R,
    writer: W,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (connection, mut out) = Connection::new(server, transport);
    let (inline, mut inline_rx) = mpsc::unbounded_channel::<String>();
    let write = tokio::spawn(async move {
        // One write for the lines that are there already, not two for each.
        let mut writer = BufWriter::new(writer);
        loop {
            let line = tokio::select! {
                biased;
                line = inline_rx.recv() => match line {
                    Some(line) => line,
                    None => break,
                },
                Some(line) = out.recv() => line,
            };
            writer.write_all(line.as_bytes()).await?;
            writer.write_all(b"\n").await?;
            if inline_rx.is_empty() && out.is_empty() {
                writer.flush().await?;
            }
        }
        // The reader ended: write what the methods already queued.
        while let Ok(line) = out.try_recv() {
            writer.write_all(line.as_bytes()).await?;
            writer.write_all(b"\n").await?;
        }
        writer.flush().await?;
        Ok::<_, std::io::Error>(())
    });
    let mut line = Vec::new();
    let result = loop {
        line.clear();
        let limit = MAX_MESSAGE_BYTES as u64 + 1;
        let n = match (&mut reader).take(limit).read_until(b'\n', &mut line).await {
            Ok(n) => n,
            Err(e) => break Err(e),
        };
        if n == 0 {
            break Ok(());
        }
        let reply = if line.len() > MAX_MESSAGE_BYTES && line.last() != Some(&b'\n') {
            if let Err(e) = skip_line(&mut reader).await {
                break Err(e);
            }
            Some(error(
                None,
                codes::INVALID_REQUEST,
                "message too large",
                None,
            ))
        } else {
            match std::str::from_utf8(&line) {
                Err(_) => Some(error(None, codes::PARSE_ERROR, "not UTF-8", None)),
                Ok(text) => {
                    let text = text.trim_end_matches(['\n', '\r']);
                    if text.trim().is_empty() {
                        continue;
                    }
                    match connection.handle(text) {
                        None => None,
                        Some(Outcome::Reply(reply) | Outcome::ReplyAndClose(reply, _)) => {
                            Some(reply)
                        }
                    }
                }
            }
        };
        if let Some(reply) = reply {
            let _ = inline.send(reply);
        }
    };
    if transport == Transport::App {
        // The window is gone, or died (then the read may fail): nobody is left to answer, and the
        // chats are saved now.
        connection.close();
        write.abort();
        return Ok(());
    }
    // Every request gets a response (WIRE): wait for the running methods, with a deadline.
    connection.drain(std::time::Duration::from_secs(30)).await;
    connection.close();
    drop(inline);
    let written = write.await.unwrap_or(Ok(()));
    result.and(written)
}

/// Reads and drops the rest of an oversized line.
async fn skip_line<R: AsyncBufRead + Unpin>(reader: &mut R) -> std::io::Result<()> {
    loop {
        let buf = reader.fill_buf().await?;
        if buf.is_empty() {
            return Ok(());
        }
        if let Some(i) = buf.iter().position(|b| *b == b'\n') {
            reader.consume(i + 1);
            return Ok(());
        }
        let n = buf.len();
        reader.consume(n);
    }
}
