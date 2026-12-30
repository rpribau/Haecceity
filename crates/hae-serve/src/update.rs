//! A newer version, on the wire (docs/design/UPDATE.md §5.4, §7.1, S3; UP2). What a person's page is
//! told at its `initialize`, and `update/start`, which only the desktop app's window has `[U21]`: a
//! pairing token is not a person, and that channel is no port.

use std::sync::Arc;

use hae_host::update::{Refused, Updates};
use hae_host::{Slots, gate};
use hae_protocol::wire::{
    RequestId, RpcError, Transport, UpdateEndedParams, UpdateInfo, UpdateRefusal,
    UpdateStartResult, codes,
};
use serde_json::{Value, json};

use crate::lock;
use crate::methods::{invalid, notification, send, to_json};
use crate::rpc::{Shared, error, response};

/// `None`: this program is no release, so it asks nothing and is never replaced. The setting is read
/// again: its row says "now".
fn updates(slots: &Slots) -> Option<Updates> {
    let host = slots.host();
    Updates::here(host.state_dir()?, host.current().config.update.check)
}

fn may_start(shared: &Shared) -> Result<(), UpdateRefusal> {
    let app = shared.transport == Transport::App;
    gate::update_start(&lock(&shared.person).info, app)
}

/// `InitializeResult.update`, for a page a person drives; behind it, the question of the day, whose
/// answer the next `initialize` tells (U2, U5).
pub(crate) fn offer(shared: &Shared) -> Option<UpdateInfo> {
    if !gate::config_write(&lock(&shared.person).info, false) {
        return None;
    }
    let updates = updates(shared.server.slots.as_ref()?)?;
    if updates.is_off() {
        return None;
    }
    let info = UpdateInfo {
        latest: updates.known(),
        install: may_start(shared).is_ok(),
        tell: updates.tell(),
    };
    tokio::spawn(async move { updates.check_daily().await });
    Some(info)
}

fn refused(reason: UpdateRefusal) -> RpcError {
    let why = match reason {
        UpdateRefusal::NotAPerson => "updates start only in the desktop app's window",
        UpdateRefusal::NotARelease => "this program was built from source",
        UpdateRefusal::Restart => "it was already updated: quit it and open it again",
        UpdateRefusal::UpToDate => "this is the newest version",
        UpdateRefusal::CouldNotCheck => "could not check for a new version",
        UpdateRefusal::Running => "another program checks or updates now",
    };
    RpcError {
        code: codes::OP_NOT_ALLOWED,
        message: why.to_owned(),
        data: Some(json!({ "reason": reason })),
    }
}

/// `update/start`: answers once the installer runs, then says how it ended. The engine decides the
/// version (U10). When the engine ends, the installer is stopped with it.
pub(crate) async fn start(shared: &Arc<Shared>, slots: &Slots, id: RequestId, params: Value) {
    let started = async {
        may_start(shared).map_err(refused)?;
        if !(params.is_null() || params.as_object().is_some_and(serde_json::Map::is_empty)) {
            return Err(invalid("params"));
        }
        let updates = updates(slots).ok_or_else(|| refused(UpdateRefusal::NotARelease))?;
        (updates.install().await).map_err(|why| {
            refused(match why {
                Refused::UpToDate => UpdateRefusal::UpToDate,
                Refused::Restart => UpdateRefusal::Restart,
                Refused::Running => UpdateRefusal::Running,
                Refused::CouldNotCheck(_) | Refused::NoInstaller(_) => UpdateRefusal::CouldNotCheck,
            })
        })
    }
    .await;
    let installing = match started {
        Ok(installing) => installing,
        Err(e) => return send(shared, error(Some(id), e.code, &e.message, e.data)).await,
    };
    let version = installing.version().to_owned();
    send(
        shared,
        response(id, to_json(&UpdateStartResult { version })),
    )
    .await;
    let ended = installing.finish(|_| {}).await;
    let ended = UpdateEndedParams {
        ok: ended.ok,
        version: ended.version,
        lines: ended.lines,
    };
    send(shared, notification("update/ended", to_json(&ended))).await;
}
