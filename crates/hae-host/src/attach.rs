//! `attach/put`, `attach/drop` and `blob/get` (docs/design/ATTACH-STEER-IMAGES.md §12.3). AT1's
//! stubs: every call is refused, and `InitializeResult.attach` stays absent, so a page offers
//! nothing. AT5a writes them on `gate::attach_put`, `hae_core::attach` and `hae_core::blobs`.

use hae_protocol::wire::{RpcError, codes};
use serde_json::Value;

use crate::Slots;

fn not_yet() -> Result<Value, RpcError> {
    Err(RpcError {
        code: codes::OP_NOT_ALLOWED,
        message: "attachments are not available yet".into(),
        data: None,
    })
}

pub async fn put(_: &Slots, _: &str, _: Value) -> Result<Value, RpcError> {
    not_yet()
}

pub async fn drop(_: &Slots, _: &str, _: Value) -> Result<Value, RpcError> {
    not_yet()
}

pub async fn blob_get(_: &Slots, _: &str, _: Value) -> Result<Value, RpcError> {
    not_yet()
}
