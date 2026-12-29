//! A server's resources (docs/design/V0.3.2-PART-B.md §5.3): listed after it connects and at each
//! `resources/list_changed`, read when a person attaches one or the agent's tool asks. A resource's
//! address is an opaque name handed back to the server that gave it, whatever its scheme: nothing
//! here opens or fetches it. Names, addresses and contents are the server's, so hostile: escaped and
//! cut, and its own keys hidden, before any of it leaves this file.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use hae_protocol::text::for_model;
use hae_protocol::{McpStatus, Picture, visible};
use hae_tools::builtin::sniff_image;
use rmcp::RoleClient;
use rmcp::model::{
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ResourceContents,
};
use rmcp::service::Peer;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

use crate::{Inner, McpManager, checked_picture, clean, hide, picture_line};

/// Resources in one answer; characters of a shown address, of a shown name.
pub const MAX_RESOURCES: usize = 200;
pub const MAX_URI: usize = 512;
pub const MAX_NAME: usize = 100;
/// Resources kept of one server: what a typed name is looked for in.
const MAX_KEPT: usize = 5_000;
/// The longest address handed to a server.
const MAX_ASKED_URI: usize = 2_048;
/// A list, and what a person attaches, are given up after this.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// A list older than this is asked for again when someone looks at it: not every server says when
/// its list changed.
const STALE: Duration = Duration::from_secs(30);

/// The agent's two tools, as a server's own tools are named.
pub(crate) const LIST: &str = "resources_list";
pub(crate) const READ: &str = "resources_read";

/// Why a resource is not taken.
pub const ONLY: &str = "only text and pictures are read from a server";

/// One resource, safe to show.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Resource {
    /// Its address; it also names the resource to [`Server::read`].
    pub uri: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// What the server says it is, a hint only: `text`, `image` or `other` (nothing that is read).
    pub kind: &'static str,
}

struct Entry {
    shown: Resource,
    /// The address as the server wrote it.
    uri: String,
}

/// How far the list is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Loading,
    Ready,
    /// The server did not give its list.
    Failed,
}

#[derive(Default)]
struct Held {
    state: State,
    at: Option<Instant>,
    entries: Vec<Entry>,
}

/// What a look at a server's resources finds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Found {
    pub state: State,
    /// How many the server has, and how many of them match.
    pub total: usize,
    pub matches: usize,
    /// The first [`MAX_RESOURCES`] that match.
    pub resources: Vec<Resource>,
}

/// What a resource holds: every text of it, and its first picture.
#[derive(Debug, Default)]
pub struct Read {
    /// As the server wrote it but for its keys: the caller escapes and cuts it.
    pub text: Option<String>,
    pub picture: Option<(Picture, Vec<u8>)>,
    /// Why a picture was not taken, as [`hae_tools::builtin::NotRead`] says it.
    pub refused: Option<String>,
    /// Parts that are neither, or a picture after the first.
    pub others: usize,
}

/// The resources of one connected server.
pub struct Server {
    peer: Peer<RoleClient>,
    /// The keys written in the server's own definition.
    secrets: Vec<String>,
    held: Mutex<Held>,
    /// Asks [`follow`] for a new list.
    look_again: Notify,
}

fn kind_of(mime: Option<&str>) -> &'static str {
    let mime = mime.unwrap_or_default().to_ascii_lowercase();
    let is = |kinds: &[&str]| kinds.iter().any(|k| mime.starts_with(k));
    if is(&["image/png", "image/jpeg", "image/gif", "image/webp"]) {
        "image"
    } else if is(&[
        "audio/",
        "video/",
        "font/",
        "application/pdf",
        "application/zip",
        "application/octet-stream",
    ]) {
        "other"
    } else {
        "text"
    }
}

/// A server's words on one line, cut to `max` characters.
pub(crate) fn one_line(text: &str, secrets: &[String], max: usize) -> String {
    visible(&for_model(&hide(text, secrets), max))
}

impl Server {
    /// `peer`'s resources, when it says it has any.
    pub(crate) fn of(peer: &Peer<RoleClient>, secrets: Vec<String>) -> Option<Arc<Self>> {
        let declared = (peer.peer_info()).is_some_and(|i| i.capabilities.resources.is_some());
        declared.then(|| {
            Arc::new(Self {
                peer: peer.clone(),
                secrets,
                held: Mutex::default(),
                look_again: Notify::new(),
            })
        })
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn count(&self) -> usize {
        self.held().entries.len()
    }

    /// Asks the server for its list. A list it gave before stays when it now fails. `Err`: a sentence
    /// safe to show.
    pub(crate) async fn list(&self) -> Result<(), String> {
        let listed = match tokio::time::timeout(TIMEOUT, self.pages()).await {
            Ok(listed) => listed,
            Err(_) => Err(format!("no answer within {} s", TIMEOUT.as_secs())),
        };
        let mut held = self.held();
        held.at = Some(Instant::now());
        match listed {
            Ok(entries) => {
                (held.entries, held.state) = (entries, State::Ready);
                Ok(())
            }
            Err(why) => {
                if held.entries.is_empty() {
                    held.state = State::Failed;
                }
                Err(why)
            }
        }
    }

    async fn pages(&self) -> Result<Vec<Entry>, String> {
        let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
        let mut cursor = None;
        loop {
            let params = PaginatedRequestParams::default().with_cursor(cursor);
            let page = (self.peer.list_resources(Some(params)).await)
                .map_err(|e| clean(&hide(&e.to_string(), &self.secrets)))?;
            for r in page.resources {
                if out.len() == MAX_KEPT {
                    return Ok(out);
                }
                let uri = one_line(&r.uri, &self.secrets, MAX_URI);
                // Two that read the same could not be told apart when one is chosen.
                if r.uri.chars().count() > MAX_ASKED_URI || !seen.insert(uri.clone()) {
                    tracing::warn!(%uri, "MCP resource left out");
                    continue;
                }
                let name = r.title.filter(|t| !t.trim().is_empty()).unwrap_or(r.name);
                let name = match name.trim() {
                    "" => r.uri.as_str(),
                    name => name,
                };
                out.push(Entry {
                    shown: Resource {
                        name: one_line(name, &self.secrets, MAX_NAME),
                        uri,
                        bytes: r.size,
                        kind: kind_of(r.mime_type.as_deref()),
                    },
                    uri: r.uri,
                });
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(out);
            }
        }
    }

    /// Those whose name or address holds `filter`, in any case, from the last list.
    pub fn find(&self, filter: &str) -> Found {
        let filter = filter.trim().to_lowercase();
        let held = self.held();
        let mut found = Found {
            state: held.state,
            total: held.entries.len(),
            matches: 0,
            resources: Vec::new(),
        };
        for Entry { shown: r, .. } in &held.entries {
            if r.name.to_lowercase().contains(&filter) || r.uri.to_lowercase().contains(&filter) {
                found.matches += 1;
                if found.resources.len() < MAX_RESOURCES {
                    found.resources.push(r.clone());
                }
            }
        }
        found
    }

    /// [`Server::find`] for a person who types: a list that failed or is old is asked for again, for
    /// their next look.
    pub fn look(&self, filter: &str) -> Found {
        let found = self.find(filter);
        let mut held = self.held();
        let old = held.at.is_some_and(|at| at.elapsed() >= STALE);
        if held.state == State::Failed || old {
            if held.state == State::Failed {
                held.state = State::Loading;
            }
            held.at = None;
            self.look_again.notify_one();
        }
        found
    }

    /// The name the server gave `uri`, as [`Resource::uri`] shows it.
    pub fn name_of(&self, uri: &str) -> Option<String> {
        let held = self.held();
        let entry = held.entries.iter().find(|e| e.shown.uri == uri)?;
        Some(entry.shown.name.clone())
    }

    /// What `uri` holds: an address of the list as it is shown, or any other, which goes to the
    /// server as it is. `Err`: a sentence safe to show.
    pub async fn read(&self, uri: &str, timeout: Duration) -> Result<Read, String> {
        let uri: String = {
            let held = self.held();
            let entry = held.entries.iter().find(|e| e.shown.uri == uri);
            let uri = entry.map_or(uri, |e| e.uri.as_str());
            uri.chars().take(MAX_ASKED_URI).collect()
        };
        let params = ReadResourceRequestParams::new(uri);
        let contents =
            match tokio::time::timeout(timeout, self.peer.read_resource_once(params)).await {
                Err(_) => return Err(format!("no answer within {} s", timeout.as_secs_f64())),
                Ok(Err(e)) => return Err(clean(&hide(&e.to_string(), &self.secrets))),
                Ok(Ok(ReadResourceResponse::Complete(result))) => result.contents,
                Ok(Ok(_)) => return Err("it asked for more input, which is not supported".into()),
            };
        let mut read = Read::default();
        for part in contents {
            match part {
                ResourceContents::TextResourceContents { text, .. } => {
                    let text = hide(&text, &self.secrets).replace("\r\n", "\n");
                    match &mut read.text {
                        Some(all) => {
                            all.push_str("\n\n");
                            all.push_str(&text);
                        }
                        None => read.text = Some(text),
                    }
                }
                ResourceContents::BlobResourceContents { blob, .. }
                    if read.picture.is_none() && read.refused.is_none() && looks_drawn(&blob) =>
                {
                    match checked_picture(&blob) {
                        Ok(picture) => read.picture = Some(picture),
                        Err(why) => read.refused = Some(why),
                    }
                }
                _ => read.others += 1,
            }
        }
        Ok(read)
    }

    /// The agent's `resources_list`.
    pub(crate) async fn told(&self, filter: &str) -> Result<String, String> {
        self.list().await?;
        let found = self.find(filter);
        if found.matches == 0 {
            return Ok(match found.total {
                0 => "The server lists no resources.".into(),
                n => format!("None of the server's {n} resources matches the filter."),
            });
        }
        let mut lines: Vec<String> = (found.resources.iter())
            .map(|r| {
                let size = r.bytes.map_or_else(String::new, |n| format!(", {n} bytes"));
                format!("{}  {} ({}{size})", r.uri, r.name, r.kind)
            })
            .collect();
        if found.matches > lines.len() {
            lines.push(format!(
                "(the first {} of {}: use `filter` to find the rest)",
                lines.len(),
                found.matches
            ));
        }
        Ok(lines.join("\n"))
    }
}

/// The first bytes of `data` are those of a picture that is read; the declared type is not asked.
fn looks_drawn(data: &str) -> bool {
    // 64 characters are 48 bytes, more than any of the four kinds needs.
    let head = data.get(..64.min(data.len() / 4 * 4)).unwrap_or_default();
    (base64::engine::general_purpose::STANDARD.decode(head))
        .is_ok_and(|bytes| sniff_image(&bytes).is_some())
}

impl Read {
    /// For the agent: what is said first, so that no cut drops it, and the text, escaped.
    pub(crate) fn told(&self) -> (String, String) {
        let mut said = Vec::new();
        if let Some((picture, _)) = &self.picture {
            said.push(picture_line(picture));
        }
        if let Some(why) = &self.refused {
            said.push(format!("[a picture was not kept{why}]"));
        }
        if self.others > 0 {
            said.push(format!("[{} not kept: {ONLY}]", self.others));
        }
        let text = self.text.as_deref().unwrap_or_default();
        if text.is_empty() && said.is_empty() {
            said.push("[the resource is empty]".into());
        }
        (said.join("\n"), for_model(text, usize::MAX))
    }
}

/// Keeps the list of `server` until its connection ends (`changed` closes) or `cancel`. When its
/// length changes the server's status is said again, so whoever follows the statuses looks at what it
/// offers.
pub(crate) async fn follow(
    inner: Arc<Inner>,
    name: String,
    generation: u64,
    server: Arc<Server>,
    mut changed: mpsc::UnboundedReceiver<()>,
    cancel: CancellationToken,
) {
    let mut said = 0;
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return,
            listed = server.list() => if let Err(error) = listed {
                tracing::warn!(server = %name, %error, "resources/list failed");
            },
        }
        let count = server.count();
        if count != said {
            said = count;
            inner.say_again(&name, generation);
        }
        tokio::select! {
            _ = cancel.cancelled() => return,
            more = changed.recv() => if more.is_none() { return },
            () = server.look_again.notified() => {}
        }
        // One list answers every change said before it.
        while changed.try_recv().is_ok() {}
    }
}

impl Inner {
    fn say_again(&self, name: &str, generation: u64) {
        let servers = self.servers.lock().unwrap();
        if let Some(state) = servers.get(name)
            && state.generation == generation
            && !state.cancel.is_cancelled()
            && matches!(state.status, McpStatus::Connected { .. })
        {
            let _ = (self.status_tx).send((name.to_owned(), state.status.clone()));
        }
    }
}

impl McpManager {
    /// The resources of `server` while it is connected; `None` when it has none to give, or
    /// `mcp.<name>.resources` is off.
    pub fn resources(&self, server: &str) -> Option<Arc<Server>> {
        let servers = self.inner.servers.lock().unwrap();
        (servers.get(server))
            .filter(|s| matches!(s.status, McpStatus::Connected { .. }))
            .and_then(|s| s.resources.clone())
    }

    /// How many resources `server` lists, for `McpOffers`.
    pub fn resource_count(&self, server: &str) -> u32 {
        (self.resources(server)).map_or(0, |s| u32::try_from(s.count()).unwrap_or(u32::MAX))
    }

    /// Haecceity's resource tools that `server` has a tool of its own for (`[B20]`).
    pub fn own_resource_tools(&self, server: &str) -> Vec<&'static str> {
        let servers = self.inner.servers.lock().unwrap();
        (servers.get(server)).map_or_else(Vec::new, |s| s.own_resource_tools.clone())
    }
}
