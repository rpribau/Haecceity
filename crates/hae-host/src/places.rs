//! `places/list`, `places/edit`, `session/move` and the settling of a found folder's chats
//! (SIDEBAR.md §4, §5): the home engine's methods, for a page a person drives (R12). What they
//! answer is of the list and of the top of each chat file (R27); nothing of it is logged.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use hae_config::places::{disk_path, machine, tilde};
use hae_config::projects::{self, Judge, Project, Refused};
use hae_core::{ChatHead, CoreError};
use hae_protocol::visible;
use hae_protocol::wire::{
    Empty, PlaceChat, PlaceEdit, PlaceFolder, PlaceProject, PlacesEditParams, PlacesListResult,
    PlacesRefusal, RpcError, SessionMoveParams, codes,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::slots::unknown_session;
use crate::{Control, Host, Slots, gate};

/// The refusal a page reads the reason of.
pub(crate) fn refused(why: PlacesRefusal) -> RpcError {
    let message = match why {
        PlacesRefusal::NotAPerson => "a person's act, from a paired page: not taken here",
        PlacesRefusal::Gone => "that folder is not there",
        PlacesRefusal::Running => "the chat works or waits: stop it first",
        PlacesRefusal::NotLoose => "only a chat with no folder moves, and once",
        _ => "that folder cannot be opened",
    };
    RpcError {
        code: codes::OP_NOT_ALLOWED,
        message: message.into(),
        data: Some(json!({ "reason": why })),
    }
}

/// R17: what an engine of a folder that is not there answers to a message.
pub(crate) fn gone() -> RpcError {
    refused(PlacesRefusal::Gone)
}

pub(crate) fn failed(message: String) -> RpcError {
    RpcError {
        code: codes::INTERNAL_ERROR,
        message,
        data: None,
    }
}

pub(crate) fn of_the_list(e: Refused) -> RpcError {
    match e {
        Refused::Why(why) => refused(why),
        e @ Refused::File { .. } => failed(e.to_string()),
    }
}

/// R12: only the home engine has these methods, and only for a page a person drives.
pub(crate) fn lobby(slots: &Slots, conn: &str) -> Result<PathBuf, RpcError> {
    let host = slots.host();
    if !host.is_home() {
        return Err(RpcError {
            code: codes::METHOD_NOT_FOUND,
            message: "unknown method".into(),
            data: None,
        });
    }
    if !gate::config_write(&slots.conn_info(conn)?, false)
        || std::env::var_os(hae_protocol::UNDER_SESSION).is_some()
    {
        return Err(refused(PlacesRefusal::NotAPerson));
    }
    (host.state_dir().map(Path::to_owned)).ok_or_else(|| failed("no state folder".into()))
}

pub(crate) fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|_| invalid("params"))
}

pub(crate) fn invalid(field: &str) -> RpcError {
    RpcError {
        code: codes::INVALID_PARAMS,
        message: format!("invalid params: {field}"),
        data: Some(json!({ "field": field })),
    }
}

/// An id a page named: its form first, so no folder stands where an id belongs.
pub(crate) fn id(id: &str, field: &str) -> Result<(), RpcError> {
    match projects::is_id(id) {
        true => Ok(()),
        false => Err(invalid(field)),
    }
}

/// `work` reads the disk: on a thread of its own.
pub(crate) async fn apart<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err(failed("the list was not read".into())))
}

pub(crate) fn answer(result: impl serde::Serialize) -> Result<Value, RpcError> {
    Ok(serde_json::to_value(result).unwrap_or_default())
}

/// `places/list`.
// shortcut: a project on a disk that does not answer holds the list until it does; look at each
// folder with a limit of time when that is met.
pub async fn list(slots: &Slots, conn: &str, _: Value) -> Result<Value, RpcError> {
    let state = lobby(slots, conn)?;
    let slots = slots.clone();
    let one_place = slots.config().one_place;
    let mut list = apart(move || read(slots.host(), &state)).await?;
    if one_place {
        // R27: the chats with no folder, and nothing of a project.
        list.chats.retain(|chat| chat.place.is_none());
        list.projects.clear();
        list.folders.clear();
    }
    answer(list)
}

/// R27: what names or changes another place, where this one is alone.
fn beside_others(slots: &Slots) -> Result<(), RpcError> {
    match slots.config().one_place {
        true => Err(refused(PlacesRefusal::Off)),
        false => Ok(()),
    }
}

pub(crate) fn read(host: &Host, state: &Path) -> Result<PlacesListResult, RpcError> {
    let mut projects = projects::list(state).map_err(of_the_list)?;
    let chats =
        || (host.chats.list(host.store())).map_err(|_| failed("the chats cannot be listed".into()));
    let mut heads = chats()?;
    if settle(host, state, &projects, &heads) {
        projects = projects::list(state).map_err(of_the_list)?;
        heads = chats()?;
    }
    let home = std::env::home_dir().unwrap_or_default();
    // What a project's folder is written with: the disk's own spelling.
    let home = home.canonicalize().unwrap_or(home);
    let mut places: HashMap<PathBuf, Place> = projects
        .iter()
        .map(|p| {
            (
                p.path.clone(),
                if p.off {
                    Place::Nowhere
                } else {
                    Place::Of(p.id.clone())
                },
            )
        })
        .collect();
    let judge = Judge::here();
    let mut chats = Vec::new();
    let mut folders: HashMap<PathBuf, u32> = HashMap::new();
    for ChatHead {
        id,
        title,
        created_at,
        updated_at,
        project,
    } in heads
    {
        let Some(project) = project else { continue };
        let place = places.entry(project).or_insert_with_key(|folder| {
            if loose(host, &home, folder) {
                return Place::Home;
            }
            // R27: named only when it could be opened.
            match judge.as_ref().map(|j| j.judge(folder)) {
                Some(Ok(real)) if real == *folder => Place::Folder(real),
                _ => Place::Nowhere,
            }
        });
        let place = match place {
            Place::Home => None,
            Place::Of(id) => Some(id.clone()),
            Place::Folder(folder) => {
                *folders.entry(folder.clone()).or_default() += 1;
                continue;
            }
            Place::Nowhere => continue,
        };
        chats.push(PlaceChat {
            id,
            title,
            updated_ms: updated_at.saturating_mul(1000),
            created_ms: created_at.saturating_mul(1000),
            place,
        });
    }
    let mut folders: Vec<PlaceFolder> = (folders.into_iter())
        .map(|(folder, chats)| PlaceFolder {
            name: name(&folder),
            path: tilde(&folder, &home),
            chats,
        })
        .collect();
    folders.sort_by(|a, b| b.chats.cmp(&a.chats).then(a.path.cmp(&b.path)));
    Ok(PlacesListResult {
        machine: machine(),
        home: "~".into(),
        projects: (projects.iter().filter(|p| !p.off))
            .map(|p| PlaceProject {
                id: p.id.clone(),
                name: p.name(),
                path: tilde(&p.path, &home),
                folded: p.folded,
                gone: p.gone(),
                // Only its own engine knows without opening its store.
                known: None,
            })
            .collect(),
        chats,
        folders,
    })
}

/// Where the chats of one folder stand.
enum Place {
    /// No folder.
    Home,
    /// A project of the list.
    Of(String),
    /// Offered in the chooser.
    Folder(PathBuf),
    Nowhere,
}

/// D11: a chat of `project` is one with no folder: of the empty folder, the home or above it.
fn loose(host: &Host, home: &Path, project: &Path) -> bool {
    let project = disk_path(project);
    project == disk_path(host.project_root())
        || disk_path(home).starts_with(&project)
        || std::env::home_dir().is_some_and(|h| disk_path(&h).starts_with(&project))
}

fn name(folder: &Path) -> String {
    (folder.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// §5.4: the chats of a folder that was found again get the new one. What fails stays for the next
/// list. `true`: something changed.
fn settle(host: &Host, state: &Path, projects: &[Project], heads: &[ChatHead]) -> bool {
    let mut changed = false;
    for project in projects.iter().filter(|p| !p.was.is_empty()) {
        let of_it = |h: &&ChatHead| h.project.as_ref().is_some_and(|p| project.was.contains(p));
        let whole = heads.iter().filter(of_it).all(|head| {
            let done = (host.store()).refile(&head.id, &project.was, &project.path, None);
            // Another list was first, or the chat was forgotten.
            matches!(done, Ok(()) | Err(CoreError::SessionNotFound(_)))
        });
        changed = true;
        if whole && let Err(e) = projects::settled(state, &project.id, &project.was) {
            tracing::warn!(error = %e, "a found folder is settled again at the next list");
        }
    }
    changed
}

/// `places/edit`: it names no folder (R11).
pub async fn edit(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let state = lobby(slots, conn)?;
    beside_others(slots)?;
    let p: PlacesEditParams = parse(params)?;
    id(&p.id, "id")?;
    apart(move || projects::edit(&state, &p.id, p.op).map_err(of_the_list)).await?;
    slots.broadcast(Control::SessionsChanged);
    answer(Empty {})
}

/// `session/move` (§4, R10): a chat with no folder goes to a project, once.
pub async fn move_chat(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let state = lobby(slots, conn)?;
    beside_others(slots)?;
    let p: SessionMoveParams = parse(params)?;
    id(&p.to, "to")?;
    let host = slots.host();
    let home = std::env::home_dir().unwrap_or_default();
    let home = home.canonicalize().unwrap_or(home);
    let chat = (host.store().load(&p.session)).map_err(|_| unknown_session(&p.session))?;
    let from = (chat.project).filter(|from| chat.moved.is_none() && loose(host, &home, from));
    let from = from.ok_or_else(|| refused(PlacesRefusal::NotLoose))?;
    let project = projects::find(&state, &p.to).map_err(of_the_list)?;
    let project = project.ok_or_else(gone)?;
    let folder = project.folder().map_err(refused)?;
    let act = || -> Result<(), RpcError> {
        // On the list first: a chat never stands in a project that is not shown.
        let shows = |op| projects::edit(&state, &p.to, op).map_err(of_the_list);
        if project.off {
            shows(PlaceEdit::Back)?;
        }
        let place = (project.name(), tilde(&folder, &home));
        let moved = Some((place.0.as_str(), place.1.as_str()));
        (host.store().refile(&p.session, &[from], &folder, moved)).map_err(|e| {
            if project.off {
                let _ = shows(PlaceEdit::Off);
            }
            match e {
                CoreError::SessionNotFound(_) => unknown_session(&p.session),
                CoreError::SessionBusy => refused(PlacesRefusal::Running),
                e => failed(format!(
                    "the chat was not moved: {}",
                    visible(&e.to_string())
                )),
            }
        })
    };
    match slots.with_closed(&p.session, act).await {
        None => return Err(refused(PlacesRefusal::Running)),
        Some(done) => done?,
    }
    slots.broadcast(Control::SessionsChanged);
    answer(Empty {})
}
