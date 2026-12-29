//! `attach/put`, `attach/drop` and `blob/get` (docs/design/ATTACH-STEER-IMAGES.md §12.3, §11).
//! An upload is a person's own bytes, from a paired page only (R4, `gate::attach_put`): the engine
//! judges it (`hae_core::attach::judge_upload`; there is no sniffer here) and it waits in this
//! process's memory until its message takes it (`[A3]`). No method takes a path (R15). A picture
//! is served by its hash, from the slot's own chat only (R9). Nothing here logs a name or content.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hae_core::attach::{MAX_ATTACHMENTS, MAX_UPLOAD_PICTURE, MAX_UPLOAD_TEXT, judge_upload};
use hae_core::blobs::Blobs;
use hae_protocol::Attached;
use hae_protocol::wire::{
    AttachDropParams, AttachLimits, AttachPutParams, AttachPutResult, BlobGetParams, BlobGetResult,
    Empty, RpcError, codes,
};
use serde_json::{Value, json};

use crate::settings::{parse, random_id, to_value};
use crate::slots::Subscribed;
use crate::{Slots, gate};

/// Bytes of uploads that may wait in one chat (R13).
pub const MAX_WAITING: usize = 30_000_000;
/// Uploads one connection may send in a minute (R13), then `TOO_MANY_REQUESTS`.
pub const UPLOADS_PER_MINUTE: usize = 20;
/// The long side the page scales a larger picture to (§4.1).
const PICTURE_SIDE: u32 = 2576;

/// What `initialize` tells a page it may attach.
pub fn limits() -> AttachLimits {
    AttachLimits {
        max_attachments: MAX_ATTACHMENTS as u32,
        max_upload_bytes: MAX_UPLOAD_PICTURE as u64,
        max_text_bytes: MAX_UPLOAD_TEXT as u64,
        picture_side: PICTURE_SIDE,
        media_types: ["image/png", "image/jpeg", "image/gif", "image/webp"]
            .map(str::to_owned)
            .to_vec(),
    }
}

/// `slot`, for a connection that may upload to it (R4).
fn uploader(slots: &Slots, conn: &str, slot: &str) -> Result<Subscribed, RpcError> {
    let chat = slots.subscribed(conn, slot)?;
    if gate::attach_put(&chat.conn, chat.auto) {
        return Ok(chat);
    }
    Err(RpcError {
        code: codes::OP_NOT_ALLOWED,
        message: "a file from a computer is taken only from a paired browser a person uses".into(),
        data: None,
    })
}

fn invalid(field: &str, message: &str) -> RpcError {
    RpcError {
        code: codes::INVALID_PARAMS,
        message: message.into(),
        data: Some(json!({ "field": field })),
    }
}

pub async fn put(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let p: AttachPutParams = parse(params)?;
    let chat = uploader(slots, conn, &p.slot)?;
    if !slots.count_upload(conn, UPLOADS_PER_MINUTE) {
        return Err(RpcError {
            code: codes::TOO_MANY_REQUESTS,
            message: "too many files in one minute; wait a moment and attach it again".into(),
            data: Some(json!({ "per_minute": UPLOADS_PER_MINUTE })),
        });
    }
    let bytes = (STANDARD.decode(&p.data)).map_err(|_| invalid("data", "data is not base64"))?;
    // The config as it is now: a key saved since the host started is hidden too.
    let host = slots.host();
    let mut secrets = hae_core::commands::secrets_of(&host.current());
    secrets.extend(hae_core::commands::sign_in_secrets(host.data_dir()));
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let (id, attached) = match judge_upload(&p.name, bytes, &secrets) {
        Err(refused) => (None, *refused),
        Ok(upload) => {
            let attached = upload.attached.clone();
            // Random: a page may still hold an id of a host that stopped, and it must name nothing.
            let id = random_id()?;
            if chat.uploads.put_within(id.clone(), upload, MAX_WAITING) {
                (Some(id), attached)
            } else {
                let why = "30 MB already wait in this message. Send it, or remove a picture.";
                (
                    None,
                    Attached {
                        refused: Some(why.into()),
                        ..attached
                    },
                )
            }
        }
    };
    to_value(AttachPutResult { id, attached })
}

/// One already sent or gone is no error: it waits no longer either way.
pub async fn drop(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let p: AttachDropParams = parse(params)?;
    uploader(slots, conn, &p.slot)?.uploads.take(&p.id);
    to_value(Empty {})
}

/// `[A5]`: the chat is the slot's own, never a parameter; the kind is what the bytes are now. One
/// answer for every hash that gives no picture, so it says nothing of the folder.
pub async fn blob_get(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let p: BlobGetParams = parse(params)?;
    let chat = slots.subscribed(conn, &p.slot)?;
    let (media_type, bytes) = Blobs::beside(slots.host().store())
        .open(&chat.session_id, &p.sha256)
        .map_err(|_| invalid("sha256", "no such picture in this chat"))?;
    to_value(BlobGetResult {
        media_type: media_type.into(),
        data: STANDARD.encode(bytes),
    })
}
