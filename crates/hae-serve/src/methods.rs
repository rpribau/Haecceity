//! The WIRE §4 methods on the host's slots (UI4b). Every string a client sends that names
//! something (a slot, a session) is checked here before the host sees it; every gate (who may
//! answer an ask, who may decide trust, yolo) is the host's (`hae_host::gate`,
//! `Slots::op`), never the page's. Answers go to the connection's outgoing queue; a method that
//! subscribes (`open`, `attach`) queues its answer before the first notice it forwards (WIRE
//! §4.3).

use std::sync::Arc;

use hae_host::folders::Offer;
use hae_host::{Control, Notice, Slots};
use hae_protocol::catalog::{AgentInfo, CommandInfo};
use hae_protocol::wire::{
    AgentsListResult, CommandsListResult, Empty, FoldersInfo, ModelsListResult, Notification,
    RequestId, RpcError, SessionAttachParams, SessionListParams, SessionOpParams,
    SessionOpenParams, SessionQueueEditParams, SessionRenameParams, SlotParams, TeamExportParams,
    Transport, codes,
};
use hae_protocol::{Op, visible};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::lock;
use crate::rpc::{Shared, error, response};

/// The methods after `initialize`.
const METHODS: &[&str] = &[
    "session/list",
    "session/open",
    "session/attach",
    "session/detach",
    "session/close",
    "session/op",
    "session/queue_edit",
    "session/rename",
    "team/export",
    "commands/list",
    "models/list",
    "agents/list",
    "trust/list",
    "catalog/search",
    "catalog/get",
    "catalog/add",
    "catalog/remove",
    "setup/status",
    "setup/local",
    "setup/models",
    "setup/key_set",
    "setup/key_remove",
    "settings/get",
    "settings/set",
    "settings/confirm",
    "settings/undo",
    "settings/seen",
    "settings/file",
    "secrets/set",
    "secrets/remove",
    "signin/start",
    "signin/status",
    "signin/cancel",
    "signin/out",
    "skills/install",
    "attach/put",
    "attach/drop",
    "blob/get",
    "terminal/list",
    "terminal/open",
    "terminal/attach",
    "terminal/write",
    "terminal/resize",
    "terminal/ack",
    "terminal/rename",
    "terminal/close",
    "update/start",
    "places/list",
    "places/edit",
    "places/open",
    "places/found",
    "folders/list",
    "session/move",
];

/// Longest `session/list` query.
const MAX_QUERY: usize = 200;

pub(crate) fn known(method: &str) -> bool {
    METHODS.contains(&method)
}

/// Runs `method` and queues its answer.
pub(crate) async fn call(
    shared: &Arc<Shared>,
    slots: &Slots,
    id: RequestId,
    method: &str,
    params: Value,
) {
    // 0.3.2 TM2: a terminal belongs to no chat; `term/` gates, runs and answers its own methods.
    if method.starts_with("terminal/") {
        return crate::term::call(shared, slots, id, method, params).await;
    }
    // 0.3.2 UP2: it says more after its answer.
    if method == "update/start" {
        return crate::update::start(shared, slots, id, params).await;
    }
    let conn = shared.connection_id();
    let answer: Result<Value, RpcError> = match method {
        "session/list" => (|| {
            let p: SessionListParams = parse_or_default(params)?;
            if p.query.as_deref().is_some_and(|q| q.len() > MAX_QUERY) {
                return Err(invalid("query"));
            }
            if let Some(cursor) = &p.cursor
                && cursor.parse::<usize>().is_err()
            {
                return Err(invalid("cursor"));
            }
            to_value(slots.list(&p)?)
        })(),
        "session/open" => {
            let opened = async {
                let p: SessionOpenParams = parse_or_default(params)?;
                if let Some(id) = &p.resume {
                    session_id(id)?;
                }
                slots.open(&conn, p).await
            }
            .await;
            match opened {
                Ok((result, rx)) => {
                    let slot = result.slot.clone();
                    send(shared, response(id, to_json(&result))).await;
                    forward(shared, slot, rx);
                    return;
                }
                Err(e) => Err(e),
            }
        }
        "session/attach" => {
            let attached = (|| {
                let p: SessionAttachParams = parse(params)?;
                slot_id(&p.slot)?;
                let (answer, rx) = slots.attach(&conn, &p.slot, p.after_seq)?;
                Ok((p.slot, answer, rx))
            })();
            match attached {
                Ok((slot, answer, rx)) => {
                    send(shared, response(id, to_json(&answer))).await;
                    forward(shared, slot, rx);
                    return;
                }
                Err(e) => Err(e),
            }
        }
        "session/detach" => (|| {
            let p: SlotParams = parse(params)?;
            slot_id(&p.slot)?;
            slots.detach(&conn, &p.slot)?;
            stop_forwarding(shared, &p.slot);
            to_value(Empty {})
        })(),
        "session/close" => {
            async {
                let p: SlotParams = parse(params)?;
                slot_id(&p.slot)?;
                slots.close(&conn, &p.slot).await?;
                to_value(Empty {})
            }
            .await
        }
        "session/op" => {
            async {
                let (slot, op) = op_params(params)?;
                slots.op(&conn, &slot, op).await?;
                Ok(json!({ "accepted": true }))
            }
            .await
        }
        "session/queue_edit" => {
            async {
                let p: SessionQueueEditParams = parse(params)?;
                slot_id(&p.slot)?;
                slots.queue_edit(&conn, p).await?;
                to_value(Empty {})
            }
            .await
        }
        "session/rename" => {
            async {
                let p: SessionRenameParams = parse(params)?;
                session_id(&p.id)?;
                slots.rename(&conn, p).await?;
                to_value(Empty {})
            }
            .await
        }
        "team/export" => {
            async {
                let p: TeamExportParams = parse_or_default(params)?;
                if p.repository.as_deref().is_some_and(|r| r.len() > MAX_QUERY) {
                    return Err(invalid("repository"));
                }
                to_value(slots.team_export(&conn, p).await?)
            }
            .await
        }
        "commands/list" => {
            let host = slots.host();
            let catalogs = host.catalogs_now().1;
            let mut commands: Vec<CommandInfo> = (catalogs.core_builtins.iter())
                .chain(host.front_end())
                .map(CommandInfo::builtin)
                .collect();
            commands.extend(catalogs.commands);
            to_value(CommandsListResult { commands })
        }
        "models/list" => {
            let host = slots.host();
            // Read again: a star saved by `/config set` shows on the next open (UIB1).
            let favorites = host.current().config.ui.favorite_models;
            to_value(ModelsListResult {
                models: host.models(),
                favorites,
            })
        }
        "agents/list" => {
            let host = slots.host();
            let (loaded, catalogs) = host.catalogs_now();
            let config = &loaded.config;
            let agents = (catalogs.agents.iter())
                .map(|name| AgentInfo {
                    name: name.clone(),
                    model: catalogs.pinned.get(name).cloned(),
                    description: config.agent.get(name).and_then(|a| a.description.clone()),
                })
                .collect();
            // The engine's own rule for a typed `@name` (`Engine::user_input`): a path of that name wins.
            let mut subagents = catalogs.subagents;
            for a in &mut subagents {
                a.file = host.cwd().join(&a.name).exists();
            }
            to_value(AgentsListResult { agents, subagents })
        }
        "trust/list" => (|| {
            let p: SlotParams = parse(params)?;
            slot_id(&p.slot)?;
            to_value(slots.trust_list(&conn, &p.slot)?)
        })(),
        // 0.3.1 (B0): the host owns these verbs and their gates (MC3, FR2).
        "catalog/search" => hae_host::catalog::search(slots, &conn, params).await,
        "catalog/get" => hae_host::catalog::get(slots, &conn, params).await,
        "catalog/add" => hae_host::catalog::add(slots, &conn, params).await,
        "catalog/remove" => hae_host::catalog::remove(slots, &conn, params).await,
        "setup/status" => hae_host::setup::status(slots, &conn, params).await,
        "setup/local" => hae_host::setup::local(slots, &conn, params).await,
        "setup/models" => hae_host::setup::models(slots, &conn, params).await,
        "setup/key_set" => hae_host::setup::key_set(slots, &conn, params).await,
        "setup/key_remove" => hae_host::setup::key_remove(slots, &conn, params).await,
        // 0.3.2 ST2: the settings verbs, ST7a's secrets, ST7b's sign-ins and ST7d's skill install.
        "settings/get" => hae_host::settings::get(slots, &conn, params).await,
        "settings/set" => hae_host::settings::set(slots, &conn, params).await,
        "settings/confirm" => hae_host::settings::confirm(slots, &conn, params).await,
        "settings/undo" => hae_host::settings::undo(slots, &conn, params).await,
        "settings/seen" => hae_host::settings::seen(slots, &conn, params).await,
        "settings/file" => hae_host::settings::file(slots, &conn, params).await,
        "secrets/set" => hae_host::settings::secret_set(slots, &conn, params).await,
        "secrets/remove" => hae_host::settings::secret_remove(slots, &conn, params).await,
        "signin/start" => hae_host::settings::signin_start(slots, &conn, params).await,
        "signin/status" => hae_host::settings::signin_status(slots, &conn, params).await,
        "signin/cancel" => hae_host::settings::signin_cancel(slots, &conn, params).await,
        "signin/out" => hae_host::settings::signin_out(slots, &conn, params).await,
        "skills/install" => hae_host::settings::skill_install(slots, &conn, params).await,
        // 0.3.2 AT5a: uploads and pictures, with their gates.
        "attach/put" => hae_host::attach::put(slots, &conn, params).await,
        "attach/drop" => hae_host::attach::drop(slots, &conn, params).await,
        "blob/get" => hae_host::attach::blob_get(slots, &conn, params).await,
        // 0.3.2 SB3: the home engine's alone; any other answers "unknown method" (R12).
        "places/list" => hae_host::places::list(slots, &conn, params).await,
        "places/edit" => hae_host::places::edit(slots, &conn, params).await,
        "session/move" => hae_host::places::move_chat(slots, &conn, params).await,
        // 0.3.2 SB6: the folder chooser of a page in a browser.
        "places/open" => {
            hae_host::folders::open(slots, &conn, chooser(shared, slots), params).await
        }
        "places/found" => {
            hae_host::folders::found(slots, &conn, chooser(shared, slots), params).await
        }
        "folders/list" => {
            hae_host::folders::list(slots, &conn, chooser(shared, slots), params).await
        }
        _ => Err(RpcError {
            code: codes::METHOD_NOT_FOUND,
            message: "unknown method".into(),
            data: None,
        }),
    };
    let line = match answer {
        Ok(result) => response(id, result),
        Err(e) => error(Some(id), e.code, &e.message, e.data),
    };
    send(shared, line).await;
}

/// SIDEBAR.md R13: a page in a browser alone, and exactly where this server has terminals. The desktop
/// app has the system's own chooser.
pub(crate) fn chooser(shared: &Shared, slots: &Slots) -> Offer {
    let browser = matches!(shared.transport, Transport::Websocket | Transport::Behind);
    Offer::of(slots.host(), browser && shared.server.terminals.is_some())
}

/// `InitializeResult.folders`: the home engine's word to a page in a browser.
pub(crate) fn folders(shared: &Shared, person: bool) -> Option<FoldersInfo> {
    let slots = shared
        .server
        .slots
        .as_ref()
        .filter(|s| s.host().is_home())?;
    let browser = person && shared.transport != Transport::App;
    browser.then(|| chooser(shared, slots).info())
}

/// The host's per-connection messages, as notifications.
pub(crate) async fn control(shared: &Arc<Shared>, control: Control) {
    let (method, params) = match control {
        Control::Resync(params) => {
            // What is still queued for the dropped subscription would arrive after the client
            // re-attached: drop it; the replay from the client's last `seq` covers it.
            stop_forwarding(shared, &params.slot);
            ("session/resync", to_json(&params))
        }
        Control::Closed(params) => {
            stop_forwarding(shared, &params.slot);
            ("session/closed", to_json(&params))
        }
        Control::SessionsChanged => ("host/sessions_changed", json!({})),
        Control::SettingsChanged(params) => ("settings/changed", to_json(&params)),
    };
    send(shared, notification(method, params)).await;
}

/// Forwards a subscription's notices to the outgoing queue, replacing the slot's earlier one.
fn forward(shared: &Arc<Shared>, slot: String, mut rx: tokio::sync::mpsc::Receiver<Notice>) {
    let out = shared.out.clone();
    let name = slot.clone();
    let task = tokio::spawn(async move {
        while let Some(notice) = rx.recv().await {
            let n = notice.notification(&name);
            if out
                .send(serde_json::to_string(&n).unwrap_or_default())
                .await
                .is_err()
            {
                return;
            }
        }
    });
    if let Some(old) = lock(&shared.forwarders).insert(slot, task) {
        old.abort();
    }
}

fn stop_forwarding(shared: &Shared, slot: &str) {
    if let Some(task) = lock(&shared.forwarders).remove(slot) {
        task.abort();
    }
}

pub(crate) async fn send(shared: &Shared, line: String) {
    let _ = shared.out.send(line).await;
}

pub(crate) fn notification(method: &str, params: Value) -> String {
    serde_json::to_string(&Notification {
        jsonrpc: hae_protocol::wire::JsonRpc::V2,
        method: method.to_owned(),
        params,
    })
    .unwrap_or_default()
}

pub(crate) fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

pub(crate) fn to_value<T: serde::Serialize>(value: T) -> Result<Value, RpcError> {
    Ok(to_json(&value))
}

pub(crate) fn invalid(field: &str) -> RpcError {
    RpcError {
        code: codes::INVALID_PARAMS,
        message: format!("invalid params: {field}"),
        data: Some(json!({ "field": field })),
    }
}

pub(crate) fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|_| invalid("params"))
}

/// Absent params are `{}` for the methods whose params are all optional.
fn parse_or_default<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    parse(if params.is_null() { json!({}) } else { params })
}

/// A slot id as the host makes them (`s<n>`): anything else names no slot.
pub(crate) fn slot_id(slot: &str) -> Result<(), RpcError> {
    let ok = slot.len() <= 24
        && slot.len() > 1
        && slot.starts_with('s')
        && slot[1..].bytes().all(|b| b.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(RpcError {
            code: codes::UNKNOWN_SLOT_OR_SESSION,
            message: "unknown slot".into(),
            data: Some(json!({ "slot": visible(&slot.chars().take(40).collect::<String>()) })),
        })
    }
}

/// A session id as the store names files: letters, digits, `_` and `-`, at most 128; anything
/// else (a path, a dot file) names no session.
pub(crate) fn session_id(id: &str) -> Result<(), RpcError> {
    let ok = !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(RpcError {
            code: codes::UNKNOWN_SLOT_OR_SESSION,
            message: "unknown session".into(),
            data: Some(json!({ "session": visible(&id.chars().take(40).collect::<String>()) })),
        })
    }
}

/// `{slot, op}`: an op the protocol does not know is -32602 `{field: "op"}`.
fn op_params(params: Value) -> Result<(String, Op), RpcError> {
    let slot = params
        .get("slot")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("slot"))?
        .to_owned();
    slot_id(&slot)?;
    let p: SessionOpParams = serde_json::from_value(params).map_err(|_| invalid("op"))?;
    if let Op::LoadSession { id } = &p.op {
        session_id(id)?;
    }
    Ok((slot, p.op))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_client_are_checked() {
        for ok in ["s1", "s42"] {
            assert!(slot_id(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "s",
            "x1",
            "s1/..",
            "s1 ",
            "s١",
            &format!("s{}", "9".repeat(30)),
        ] {
            assert_eq!(
                slot_id(bad).unwrap_err().code,
                codes::UNKNOWN_SLOT_OR_SESSION,
                "{bad}"
            );
        }
        assert!(session_id("ses_00006b1e2bafdb1603d8").is_ok());
        for bad in [
            "",
            "../etc/passwd",
            ".hidden",
            "a/b",
            "a\\b",
            "ses 1",
            &"a".repeat(129),
        ] {
            assert!(session_id(bad).is_err(), "{bad}");
        }
        assert_eq!(
            op_params(json!({"slot": "s1", "op": {"type": "no_such_op"}}))
                .unwrap_err()
                .data,
            Some(json!({"field": "op"}))
        );
        assert!(
            op_params(json!({"slot": "s1", "op": {"type": "load_session", "id": "../x"}})).is_err()
        );
    }
}
