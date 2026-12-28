//! What a person attaches to a message (docs/design/ATTACH-STEER-IMAGES.md §4, D1): one place
//! where every reference (an `@path` in the text, `/attach`, the page's + menu) becomes the text
//! the model gets and the [`Attached`] the chat shows, before the turn's first request.
//!
//! AT1 is the seam: `@path` as before 0.3.2 ([`person_read`], the `read` tool's own decision), and
//! every other reference refused in words. AT3a fills it (files, pictures, pages), AT3b the folder.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use hae_protocol::{AttachKind, AttachRef, Attached, visible};
use hae_tools::{ToolContext, ToolError};

use crate::blobs::Blobs;
use crate::command::{expand_user_input, file_refs};

/// Why a reference is refused until AT3a.
const NOT_YET: &str = "attachments are not taken yet";
/// The longest shown name (§4.3).
const MAX_NAME: usize = 120;

/// What resolving takes from the engine: the calling chat's own things, never a name a client sent.
pub struct Context<'a> {
    /// The door (R1): the project, the working folder, the turn's token and the gate that asks. Its
    /// `session_id` is the chat, its `permissions.reads_images()` the model's.
    pub tools: ToolContext,
    /// The values hidden in every attached text (`hide_held`).
    pub secrets: &'a [String],
    /// A person drives this engine (`EngineDeps::config_write`): only then are a page and an upload
    /// taken (`[A4]`).
    pub person: bool,
    pub uploads: &'a Uploads,
    pub blobs: Blobs,
    /// The page (§7) and the folder's card (§6); `None` when off.
    pub web: Option<&'a Arc<crate::web::WebStack>>,
    pub knowledge: Option<&'a Arc<crate::knowledge::KnowledgeCore>>,
}

/// What [`resolve`] made of a message's references.
#[derive(Debug, Default)]
pub struct Resolved {
    /// Appended to the message's text for the model; empty when nothing was attached. AT3a opens it
    /// with the head line of `[A2]`, where `raw_prompt` cuts.
    pub section: String,
    /// In order; stored on the message and sent as `AgentEvent::Attached`.
    pub attachments: Vec<Attached>,
    /// Lines the person is told, as `Error` events.
    pub said: Vec<String>,
    /// The trace's notes (§12.5): a kind, a size, an outcome; never content.
    pub notes: Vec<String>,
}

/// `typed` is the message as the person typed it, whose `@path` tokens count as references; `None`
/// for a command, whose template reads its own (`[A18]`).
pub async fn resolve(ctx: &Context<'_>, typed: Option<&str>, refs: &[AttachRef]) -> Resolved {
    let mut out = Resolved::default();
    // T90-001: each `@file` read through the `read` tool's decision; one refused is said.
    let mut files: Vec<(String, String)> = Vec::new();
    for (_, _, path) in file_refs(typed.unwrap_or_default()) {
        if files.iter().any(|(p, _)| *p == path) {
            continue;
        }
        match person_read(ctx, &path).await {
            Ok(Some(content)) => files.push((path, content)),
            Ok(None) => {}
            Err(e) => out
                .said
                .push(format!("@{} was not read: {e}", visible(&path))),
        }
    }
    out.section = expand_user_input("", &files);
    for r in refs {
        let (kind, name) = match r {
            AttachRef::Path { path } => (AttachKind::File, path),
            AttachRef::Url { url } => (AttachKind::Url, url),
            AttachRef::Upload { id } => (AttachKind::File, id),
        };
        let refused = refused(kind, name, NOT_YET);
        out.said
            .push(format!("{} was not attached: {NOT_YET}", refused.name));
        out.attachments.push(refused);
    }
    out
}

/// T90-001: a file the person's message or command names (`@path`, from the working folder), read
/// through the `read` tool's decision on the opened object; `None` when nothing is there.
pub async fn person_read(ctx: &Context<'_>, path: &str) -> Result<Option<String>, ToolError> {
    let full = ctx.tools.cwd.join(path);
    let read = hae_tools::builtin::read_judged(&ctx.tools, &full);
    let bytes = tokio::select! {
        r = read => r?,
        _ = ctx.tools.cancel.cancelled() => return Err(ToolError::Cancelled),
    };
    Ok(bytes.map(|b| crate::permission::hide_held(&String::from_utf8_lossy(&b), ctx.secrets)))
}

/// An attachment nothing of which reached the model; `name` is hostile text.
fn refused(kind: AttachKind, name: &str, why: &str) -> Attached {
    Attached {
        kind,
        name: visible(name).chars().take(MAX_NAME).collect(),
        path: None,
        url: None,
        bytes: 0,
        picture: None,
        refused: Some(why.to_owned()),
        note: None,
    }
}

/// A file or picture from the person's computer, judged and waiting for its message.
#[derive(Clone)]
pub struct Upload {
    pub attached: Attached,
    /// A text with the secrets hidden, or a picture.
    pub bytes: Vec<u8>,
}

/// The one judge of an upload (R3, `[A6]`): the host calls it and has no sniffer of its own.
/// `Err`: refused, with the reason. AT3a's; until then every upload is refused.
pub fn judge_upload(
    name: &str,
    _bytes: Vec<u8>,
    _secrets: &[String],
) -> Result<Upload, Box<Attached>> {
    Err(Box::new(refused(AttachKind::File, name, NOT_YET)))
}

/// The uploads of one chat not sent yet (`[A3]`): in the host's memory, shared with the chat's
/// engine, gone when the host stops. The host bounds them (R13).
#[derive(Clone, Default)]
pub struct Uploads(Arc<Mutex<BTreeMap<String, Upload>>>);

impl Uploads {
    pub fn put(&self, id: String, upload: Upload) {
        self.lock().insert(id, upload);
    }

    /// The upload `id`, which then waits no longer (sent, or dropped by the person).
    pub fn take(&self, id: &str) -> Option<Upload> {
        self.lock().remove(id)
    }

    /// The bytes waiting.
    pub fn waiting(&self) -> usize {
        self.lock().values().map(|u| u.bytes.len()).sum()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Upload>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// R11: a count, never the content.
impl std::fmt::Debug for Uploads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Uploads({})", self.lock().len())
    }
}
