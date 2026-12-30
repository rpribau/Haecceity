//! The host's gates on `session/op` (WIRE-V1 §4.2; TRUST-WITHOUT-CODE §8 as UI-AUDIT A5 amended
//! it). Pure functions over what the host knows of the connection, the slot and the clock, so
//! every refusal has a test. The engine keeps its own checks (it recomputes the trust hash and
//! refuses `TrustDecide` without a trust screen); these come first and are never taken from a
//! page.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use hae_protocol::wire::{
    CatalogRefusal, RpcError, TerminalRefusal, TrustRefusal, UpdateRefusal, codes,
};
use hae_protocol::{PermissionReply, TrustKind, keys};
use serde_json::json;
use tokio::time::Instant;

/// A trust decision is refused this soon after the `trust/list` it relies on (§8.3).
pub const TRUST_MIN_DELAY: Duration = Duration::from_millis(300);

/// What a connection declared and how it came in (WIRE §3, §8).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectionInfo {
    /// A WebSocket whose `initialize` carried the live pairing token. Never true on stdio.
    pub paired: bool,
    /// A person reads and answers asks on it.
    pub interactive: bool,
    /// It shows the Trust page; counted only on a paired connection.
    pub trust_screen: bool,
    /// The host answers its asks with the headless policy (stdio only, UI5).
    pub auto_respond: bool,
}

/// One `trust/list` the host served to a connection for a slot.
#[derive(Debug, Clone)]
pub struct Listing {
    pub at: Instant,
    /// The slot's trust version the list showed.
    pub version: u64,
    /// `(kind, id)` → the hash shown.
    pub hashes: HashMap<(TrustKind, String), String>,
}

/// §4.2 `TrustDecide`: paired, interactive with the trust screen, listed on this connection for
/// this slot, at least 300 ms ago, from the slot's current trust state, with the hash shown.
pub fn trust_decide(
    conn: &ConnectionInfo,
    listing: Option<&Listing>,
    current_version: u64,
    kind: TrustKind,
    id: &str,
    hash: &str,
    now: Instant,
) -> Result<(), TrustRefusal> {
    if !conn.paired {
        return Err(TrustRefusal::NotPaired);
    }
    if !conn.interactive || !conn.trust_screen || conn.auto_respond {
        return Err(TrustRefusal::NoTrustCapability);
    }
    let Some(listing) = listing else {
        return Err(TrustRefusal::TrustListRequired);
    };
    if now.saturating_duration_since(listing.at) < TRUST_MIN_DELAY {
        return Err(TrustRefusal::TooSoon);
    }
    if listing.version != current_version
        || listing
            .hashes
            .get(&(kind, id.to_owned()))
            .map(String::as_str)
            != Some(hash)
    {
        return Err(TrustRefusal::StaleHash);
    }
    Ok(())
}

/// The -32020 error of `reason`.
pub fn trust_error(reason: TrustRefusal) -> RpcError {
    let why = match reason {
        TrustRefusal::NotPaired => "trust decisions come only from a paired browser",
        TrustRefusal::NoTrustCapability => {
            "this connection did not declare an interactive trust screen"
        }
        TrustRefusal::TrustListRequired => "list the trust items of this slot first",
        TrustRefusal::TooSoon => "too soon after the trust list; look at the item first",
        TrustRefusal::StaleHash => "the trust item changed since it was listed; list again",
    };
    RpcError {
        code: codes::TRUST_DECISION_REFUSED,
        message: format!("trust decision refused: {why}"),
        data: Some(json!({ "reason": reason })),
    }
}

/// Who may answer the asks of a slot: a subscriber of it that a person reads (`interactive`),
/// or, in an `auto` slot, only the connection that opened it. An auto-responding connection
/// never answers a slot a person watches.
pub fn may_answer(conn: &ConnectionInfo, is_owner_of_auto_slot: bool, slot_auto: bool) -> bool {
    if slot_auto {
        is_owner_of_auto_slot
    } else {
        conn.interactive && !conn.auto_respond
    }
}

/// An allowing reply to an ask whose permission is project code (a trust kind) needs the trust
/// conditions a `TrustDecide` needs, short of the listing: no auto responder or unpaired
/// connection approves project code through a permission reply.
pub fn reply_allowed(
    conn: &ConnectionInfo,
    permission: &str,
    reply: &PermissionReply,
) -> Result<(), TrustRefusal> {
    let allows = matches!(reply, PermissionReply::Once | PermissionReply::Always);
    let project_code = permission == keys::PROJECT_CODE || permission == keys::MCP_PROJECT_SERVER;
    if !(allows && project_code) {
        return Ok(());
    }
    if !conn.paired {
        return Err(TrustRefusal::NotPaired);
    }
    if !conn.interactive || !conn.trust_screen || conn.auto_respond {
        return Err(TrustRefusal::NoTrustCapability);
    }
    Ok(())
}

/// S2: `/config set` writes your config file. Only a paired browser a person reads, with the
/// trust screen, not auto-responding, in a slot a person drives: never stdio (an editor's ACP
/// adapter or a script) and never an auto slot.
pub fn config_write(conn: &ConnectionInfo, slot_auto: bool) -> bool {
    conn.paired && conn.interactive && conn.trust_screen && !conn.auto_respond && !slot_auto
}

/// 0.3.2 R4 (ATTACH-STEER-IMAGES.md §11): `attach/put` and `attach/drop` take a person's own bytes,
/// so only from where the config is written.
pub fn attach_put(conn: &ConnectionInfo, slot_auto: bool) -> bool {
    config_write(conn, slot_auto)
}

/// 0.3.2 B0 (V0.3.2-PART-B.md §4.2), `session/rename`: a title is written in a chat's file. `slot_auto`:
/// the chat is live in an auto slot.
pub fn session_rename(conn: &ConnectionInfo, slot_auto: bool) -> bool {
    config_write(conn, slot_auto)
}

/// 0.3.2 B0 (§4.1), `session/queue_edit`: a waiting prompt is the person's words. The engine asks
/// again whether a person drives it.
pub fn queue_edit(conn: &ConnectionInfo, slot_auto: bool) -> bool {
    config_write(conn, slot_auto)
}

/// 0.3.2 B0 (§2.3), `team/export`: the board leaves as one file, for a page a person drives. It
/// belongs to no slot.
pub fn team_export(conn: &ConnectionInfo) -> bool {
    config_write(conn, false)
}

/// 0.3.2 R1 (TERMINAL-PANE.md §8.1): every `terminal/*` method is for a page a person drives: where
/// the config is written, and for no slot, since a terminal belongs to no chat.
pub fn terminal(conn: &ConnectionInfo) -> Result<(), TerminalRefusal> {
    if config_write(conn, false) {
        Ok(())
    } else {
        Err(TerminalRefusal::NotAPerson)
    }
}

/// 0.3.2 UP2 (UPDATE.md S3 `[U21]`): `update/start` runs a program as the person, so the pairing token of
/// [`config_write`] is not enough: `app`, the connection is the desktop app's own channel, a pipe of the
/// window that started this engine. Only `hae-serve` knows the transport.
pub fn update_start(conn: &ConnectionInfo, app: bool) -> Result<(), UpdateRefusal> {
    if app && config_write(conn, false) {
        Ok(())
    } else {
        Err(UpdateRefusal::NotAPerson)
    }
}

/// 0.3.2 R10 (§9.6): a steer is a person's act: a connection that could answer the chat's asks, in
/// a slot that is not auto. The engine asks again whether a person drives it.
pub fn may_steer(conn: &ConnectionInfo, slot_auto: bool) -> bool {
    !slot_auto && may_answer(conn, false, false)
}

/// 0.3.2 ST2: a `settings/confirm` is refused this soon after the confirmation was drawn (R3).
pub const SETTINGS_MIN_DELAY: Duration = Duration::from_millis(300);

/// A confirmation dies this long after it was drawn (R3).
pub const SETTINGS_TTL: Duration = Duration::from_secs(120);

/// Direct writes one connection may make in a minute (`[A8]` (c)), then `too_many`.
pub const SETTINGS_DIRECT_PER_MINUTE: usize = 30;

/// Confirmations one connection may be drawn in a minute (R3), then `too_many`.
pub const SETTINGS_CONFIRMS_PER_MINUTE: usize = 6;

/// Why a connection may not use a settings verb: stdio (never paired, so ACP, `--stdio` and a
/// script) answers `OP_NOT_ALLOWED`; a paired connection that is not a person's (no trust screen,
/// auto-responding) answers `not_paired`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsGate {
    Stdio,
    NotPerson,
}

/// R1, `settings/get`: a paired connection a person reads.
pub fn settings_read(conn: &ConnectionInfo) -> Result<(), SettingsGate> {
    if !conn.paired {
        return Err(SettingsGate::Stdio);
    }
    if !conn.interactive || conn.auto_respond {
        return Err(SettingsGate::NotPerson);
    }
    Ok(())
}

/// R1, every verb that writes (`set`, `confirm`, `undo`, `seen`, `file`): [`config_write`]
/// (`[A3]`: holding the pairing token is the bar; nothing else is asked of the connection).
pub fn settings_write(conn: &ConnectionInfo) -> Result<(), SettingsGate> {
    if !conn.paired {
        return Err(SettingsGate::Stdio);
    }
    if !config_write(conn, false) {
        return Err(SettingsGate::NotPerson);
    }
    Ok(())
}

/// What `settings/confirm` checks against the one confirmation pending on its connection (R3):
/// the id and the hash it carries, its age (300 ms to 120 s), and the file still at the revision
/// it was drawn from. The connection is the key the pending one is kept under, so another
/// connection never finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmCheck {
    Ok,
    /// Not drawn on this connection, already used, or another id.
    Unknown,
    /// Same id, another hash: the page shows another view than the host drew.
    OtherHash,
    TooSoon,
    Expired,
    /// The file changed since it was drawn.
    Changed,
}

/// [`ConfirmCheck`] of one confirm, in that order.
pub fn settings_confirm(
    pending: Option<(&str, &str, Instant, &str)>,
    id: &str,
    hash: &str,
    rev_now: &str,
    now: Instant,
) -> ConfirmCheck {
    let Some((p_id, p_hash, at, rev)) = pending else {
        return ConfirmCheck::Unknown;
    };
    if p_id != id {
        return ConfirmCheck::Unknown;
    }
    if p_hash != hash {
        return ConfirmCheck::OtherHash;
    }
    let age = now.saturating_duration_since(at);
    if age < SETTINGS_MIN_DELAY {
        return ConfirmCheck::TooSoon;
    }
    if age > SETTINGS_TTL {
        return ConfirmCheck::Expired;
    }
    if rev != rev_now {
        return ConfirmCheck::Changed;
    }
    ConfirmCheck::Ok
}

/// Keeps the times of the last minute and says whether one more fits under `max`.
pub fn settings_rate(
    times: &mut std::collections::VecDeque<Instant>,
    max: usize,
    now: Instant,
) -> bool {
    while times
        .front()
        .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(60))
    {
        times.pop_front();
    }
    times.len() < max
}

/// The error of a gate refusal: `OP_NOT_ALLOWED` on stdio (R1), else -32023 `not_paired`.
pub fn settings_error(gate: SettingsGate) -> RpcError {
    match gate {
        SettingsGate::Stdio => RpcError {
            code: codes::OP_NOT_ALLOWED,
            message: "settings are changed only from a paired browser window".into(),
            data: Some(json!({ "reason": "not_paired" })),
        },
        SettingsGate::NotPerson => crate::settings::refusal(
            hae_protocol::wire::SettingsRefusal::NotPaired,
            "this window cannot change settings: only a browser window you paired can",
            None,
        ),
    }
}

/// `catalog/add` is refused this soon after the `catalog/get` it relies on (0.3.1 §4.5).
pub const CATALOG_MIN_DELAY: Duration = Duration::from_millis(300);

/// At most this many variables in one `catalog/get` or `catalog/add`.
pub const CATALOG_MAX_VARS: usize = 16;

/// What one `catalog/get` served a connection for a name and version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub at: Instant,
    /// The record's hash the reply carried.
    pub hash: String,
    /// The remote and variables whose `entry` the reply showed; `None`: the recipe only.
    pub preview: Option<(u32, BTreeMap<String, String>)>,
}

/// `catalog/search` and `catalog/get`: the catalog is on, and a paired connection a person reads.
pub fn catalog_read(enabled: bool, conn: &ConnectionInfo) -> Result<(), CatalogRefusal> {
    if !enabled {
        return Err(CatalogRefusal::Disabled);
    }
    if !(conn.paired && conn.interactive && !conn.auto_respond) {
        return Err(CatalogRefusal::NotPaired);
    }
    Ok(())
}

/// `catalog/remove`: conditions 1 and 2 of the add gate (`[A20]`).
pub fn catalog_remove(enabled: bool, conn: &ConnectionInfo) -> Result<(), CatalogRefusal> {
    if !enabled {
        return Err(CatalogRefusal::Disabled);
    }
    if !config_write(conn, false) {
        return Err(CatalogRefusal::NotPaired);
    }
    Ok(())
}

/// Steps 1 to 3 of the `catalog/add` gate and the first half of step 4, in order: the catalog is on;
/// the conditions of [`config_write`]; this connection was shown, by `catalog/get`, the entry of
/// exactly this remote and these variables, at least 300 ms ago; the hash the page sends is the one
/// it was served. The host then fetches the record again and calls [`catalog_fresh`].
pub fn catalog_add(
    enabled: bool,
    conn: &ConnectionInfo,
    served: Option<&Served>,
    remote: u32,
    vars: &BTreeMap<String, String>,
    recipe_hash: &str,
    now: Instant,
) -> Result<(), CatalogRefusal> {
    catalog_remove(enabled, conn)?;
    let Some(served) = served else {
        return Err(CatalogRefusal::GetRequired);
    };
    if served
        .preview
        .as_ref()
        .is_none_or(|(r, v)| *r != remote || v != vars)
    {
        return Err(CatalogRefusal::GetRequired);
    }
    if now.saturating_duration_since(served.at) < CATALOG_MIN_DELAY {
        return Err(CatalogRefusal::TooSoon);
    }
    if served.hash != recipe_hash {
        return Err(CatalogRefusal::StaleRecipe);
    }
    Ok(())
}

/// Step 4, second half: the record fetched again (or from the cache) hashes as the one served.
pub fn catalog_fresh(served: &Served, current_hash: &str) -> Result<(), CatalogRefusal> {
    if served.hash == current_hash {
        Ok(())
    } else {
        Err(CatalogRefusal::StaleRecipe)
    }
}

/// Two local names clash when they read the same without ASCII case, or one is the other followed by
/// `_`: tool names (`<server>_<tool>`) and permission patterns join them with `_` (T54-008).
pub fn names_clash(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
    let after = |x: &str, y: &str| x.strip_prefix(y).is_some_and(|r| r.starts_with('_'));
    a == b || after(&a, &b) || after(&b, &a)
}

/// Step 6, the name: `[A-Za-z0-9_-]{1,32}`, and it clashes with no name `clashes` reports (the
/// layers' server names, see [`names_clash`]).
pub fn catalog_local_name(
    name: &str,
    clashes: impl Fn(&str) -> bool,
) -> Result<(), CatalogRefusal> {
    let ok = (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !ok {
        return Err(CatalogRefusal::BadName);
    }
    if clashes(name) {
        return Err(CatalogRefusal::NameTaken);
    }
    Ok(())
}

/// Whether the variable `name` may carry a value to a publisher's host (`[A17]`): never one of
/// `refused` (the credentials and settings the config knows of, compared without case), never `HAE_*`.
pub fn catalog_var_allowed(name: &str, refused: &BTreeSet<String>) -> bool {
    let upper = name.to_ascii_uppercase();
    !upper.starts_with("HAE_") && !refused.contains(&upper)
}

/// Step 6, the variables: at most 16, each a variable name (`valid`) that does not hold another
/// credential. The `Err` names the first variable refused (escaped).
pub fn catalog_vars(
    vars: &BTreeMap<String, String>,
    refused: &BTreeSet<String>,
    valid: impl Fn(&str) -> bool,
) -> Result<(), (CatalogRefusal, String)> {
    let bad = |why: String| Err((CatalogRefusal::BadVariable, why));
    if vars.len() > CATALOG_MAX_VARS {
        return bad(format!("at most {CATALOG_MAX_VARS} variables"));
    }
    for var in vars.values().filter(|v| !v.is_empty()) {
        let shown = hae_protocol::visible(&var.chars().take(64).collect::<String>());
        if !valid(var) {
            return bad(format!(
                "{shown} is not a variable name (A-Z, 0-9 and _, starting with MCP_)"
            ));
        }
        if !catalog_var_allowed(var, refused) {
            return bad(format!(
                "{shown} holds a credential or setting of something else; it is never sent to a \
                 server from the registry"
            ));
        }
    }
    Ok(())
}

/// The -32021 error of `reason`, with `message` (already escaped) or the reason's own words.
pub fn catalog_error(reason: CatalogRefusal, message: Option<String>) -> RpcError {
    let why = match reason {
        CatalogRefusal::Disabled => "the registry is off (Settings › Connections turns it on)",
        CatalogRefusal::NotPaired => {
            "servers are added from the catalog only from a paired browser a person reads"
        }
        CatalogRefusal::GetRequired => "show this server's entry first (catalog/get)",
        CatalogRefusal::TooSoon => "too soon after the recipe was shown; read it first",
        CatalogRefusal::StaleRecipe => {
            "the registry's record changed since it was shown; read it again"
        }
        CatalogRefusal::NotAddable => "this remote cannot be added",
        CatalogRefusal::BadName => "use 1 to 32 letters, digits, `_` and `-` for the name",
        CatalogRefusal::NameTaken => "a server of that name exists; choose another name",
        CatalogRefusal::BadVariable => "a variable name is refused",
        CatalogRefusal::FileRefused => "the file cannot be written",
        CatalogRefusal::Registry => "the registry did not answer",
    };
    RpcError {
        code: codes::CATALOG_REFUSED,
        message: format!("catalog: {}", message.unwrap_or_else(|| why.to_owned())),
        data: Some(json!({ "reason": reason })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser() -> ConnectionInfo {
        ConnectionInfo {
            paired: true,
            interactive: true,
            trust_screen: true,
            auto_respond: false,
        }
    }

    #[test]
    fn an_upload_and_a_steer_are_a_persons_acts() {
        for gate in [attach_put, may_steer] {
            assert!(gate(&browser(), false));
            assert!(!gate(&browser(), true), "an auto slot");
            assert!(!gate(&ConnectionInfo::default(), false));
            let auto = ConnectionInfo {
                auto_respond: true,
                ..browser()
            };
            assert!(!gate(&auto, false), "a connection that answers by itself");
        }
        let acp = ConnectionInfo {
            interactive: true,
            ..ConnectionInfo::default()
        };
        assert!(!attach_put(&acp, false), "not a paired page");
    }

    #[test]
    fn a_rename_a_changed_prompt_and_an_export_are_a_persons_acts() {
        let acp = ConnectionInfo {
            interactive: true,
            ..ConnectionInfo::default()
        };
        let auto = ConnectionInfo {
            auto_respond: true,
            ..browser()
        };
        for gate in [session_rename, queue_edit, |c: &ConnectionInfo, _| {
            team_export(c)
        }] {
            assert!(gate(&browser(), false));
            for conn in [&acp, &auto, &ConnectionInfo::default()] {
                assert!(!gate(conn, false), "{conn:?}");
            }
        }
        for gate in [session_rename, queue_edit] {
            assert!(!gate(&browser(), true), "an auto slot");
        }
    }

    #[test]
    fn config_write_only_from_a_paired_person() {
        assert!(config_write(&browser(), false));
        assert_eq!(terminal(&browser()), Ok(()));
        assert!(!config_write(&browser(), true), "an auto slot");
        let acp = ConnectionInfo {
            interactive: true,
            ..ConnectionInfo::default()
        };
        assert!(!config_write(&acp, false), "stdio: ACP or a script");
        for change in [
            |c: &mut ConnectionInfo| c.paired = false,
            |c: &mut ConnectionInfo| c.interactive = false,
            |c: &mut ConnectionInfo| c.trust_screen = false,
            |c: &mut ConnectionInfo| c.auto_respond = true,
        ] {
            let mut conn = browser();
            change(&mut conn);
            assert!(!config_write(&conn, false), "{conn:?}");
            assert_eq!(
                terminal(&conn),
                Err(TerminalRefusal::NotAPerson),
                "{conn:?}"
            );
        }
    }

    fn listing(at: Instant) -> Listing {
        Listing {
            at,
            version: 3,
            hashes: [((TrustKind::Mcp, "fx".to_owned()), "h1".to_owned())].into(),
        }
    }

    #[test]
    fn every_trust_refusal_and_the_pass() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_millis(300);
        let l = listing(t0);
        let decide =
            |conn: &ConnectionInfo, listing: Option<&Listing>, version, hash: &str, now| {
                trust_decide(conn, listing, version, TrustKind::Mcp, "fx", hash, now)
            };
        assert_eq!(decide(&browser(), Some(&l), 3, "h1", later), Ok(()));
        let unpaired = ConnectionInfo {
            paired: false,
            ..browser()
        };
        assert_eq!(
            decide(&unpaired, Some(&l), 3, "h1", later),
            Err(TrustRefusal::NotPaired)
        );
        for conn in [
            ConnectionInfo {
                interactive: false,
                ..browser()
            },
            ConnectionInfo {
                trust_screen: false,
                ..browser()
            },
            ConnectionInfo {
                auto_respond: true,
                ..browser()
            },
        ] {
            assert_eq!(
                decide(&conn, Some(&l), 3, "h1", later),
                Err(TrustRefusal::NoTrustCapability),
                "{conn:?}"
            );
        }
        assert_eq!(
            decide(&browser(), None, 3, "h1", later),
            Err(TrustRefusal::TrustListRequired)
        );
        assert_eq!(
            decide(
                &browser(),
                Some(&l),
                3,
                "h1",
                t0 + Duration::from_millis(299)
            ),
            Err(TrustRefusal::TooSoon)
        );
        assert_eq!(
            decide(&browser(), Some(&l), 4, "h1", later),
            Err(TrustRefusal::StaleHash),
            "newer TrustState"
        );
        assert_eq!(
            decide(&browser(), Some(&l), 3, "h2", later),
            Err(TrustRefusal::StaleHash),
            "other hash"
        );
        assert_eq!(
            trust_decide(&browser(), Some(&l), 3, TrustKind::Hook, "fx", "h1", later),
            Err(TrustRefusal::StaleHash),
            "an item the list did not show"
        );
        let e = trust_error(TrustRefusal::TooSoon);
        assert_eq!(e.code, -32020);
        assert_eq!(e.data, Some(json!({"reason": "too_soon"})));
    }

    #[test]
    fn answers_and_project_code_replies() {
        let auto = ConnectionInfo {
            auto_respond: true,
            ..ConnectionInfo::default()
        };
        assert!(may_answer(&browser(), false, false));
        assert!(
            !may_answer(&auto, false, false),
            "an auto responder never answers a person's slot"
        );
        assert!(
            !may_answer(&ConnectionInfo::default(), false, false),
            "not interactive"
        );
        assert!(may_answer(&auto, true, true));
        assert!(
            !may_answer(&browser(), false, true),
            "only the owner answers an auto slot"
        );
        assert_eq!(reply_allowed(&auto, "bash", &PermissionReply::Once), Ok(()));
        assert_eq!(
            reply_allowed(&auto, keys::PROJECT_CODE, &PermissionReply::Once),
            Err(TrustRefusal::NotPaired)
        );
        assert_eq!(
            reply_allowed(
                &auto,
                keys::MCP_PROJECT_SERVER,
                &PermissionReply::Reject { feedback: None }
            ),
            Ok(()),
            "a rejection is always allowed"
        );
        assert_eq!(
            reply_allowed(
                &ConnectionInfo {
                    trust_screen: false,
                    ..browser()
                },
                keys::PROJECT_CODE,
                &PermissionReply::Always
            ),
            Err(TrustRefusal::NoTrustCapability)
        );
        assert_eq!(
            reply_allowed(&browser(), keys::PROJECT_CODE, &PermissionReply::Once),
            Ok(())
        );
    }

    #[test]
    fn settings_gate_and_confirm() {
        assert_eq!(settings_write(&browser()), Ok(()));
        assert_eq!(
            settings_write(&ConnectionInfo::default()),
            Err(SettingsGate::Stdio)
        );
        let no_screen = ConnectionInfo {
            trust_screen: false,
            ..browser()
        };
        assert_eq!(settings_write(&no_screen), Err(SettingsGate::NotPerson));
        assert_eq!(
            settings_read(&no_screen),
            Ok(()),
            "reading needs no trust screen"
        );
        let auto = ConnectionInfo {
            auto_respond: true,
            ..browser()
        };
        assert_eq!(settings_read(&auto), Err(SettingsGate::NotPerson));
        assert_eq!(
            settings_error(SettingsGate::Stdio).code,
            codes::OP_NOT_ALLOWED
        );
        assert_eq!(
            settings_error(SettingsGate::NotPerson).code,
            codes::SETTINGS_REFUSED
        );

        let t0 = Instant::now();
        let p = Some(("id1", "h1", t0, "r1"));
        let at = |ms| t0 + Duration::from_millis(ms);
        assert_eq!(
            settings_confirm(p, "id1", "h1", "r1", at(300)),
            ConfirmCheck::Ok
        );
        assert_eq!(
            settings_confirm(p, "id1", "h1", "r1", at(299)),
            ConfirmCheck::TooSoon
        );
        assert_eq!(
            settings_confirm(p, "id1", "h1", "r1", at(120_001)),
            ConfirmCheck::Expired
        );
        assert_eq!(
            settings_confirm(p, "id1", "h1", "r2", at(400)),
            ConfirmCheck::Changed
        );
        assert_eq!(
            settings_confirm(p, "id1", "h2", "r1", at(400)),
            ConfirmCheck::OtherHash
        );
        assert_eq!(
            settings_confirm(p, "id2", "h1", "r1", at(400)),
            ConfirmCheck::Unknown
        );
        assert_eq!(
            settings_confirm(None, "id1", "h1", "r1", at(400)),
            ConfirmCheck::Unknown
        );

        let mut times = std::collections::VecDeque::new();
        for i in 0..3 {
            assert!(settings_rate(&mut times, 3, at(i)));
            times.push_back(at(i));
        }
        assert!(!settings_rate(&mut times, 3, at(10)));
        assert!(settings_rate(&mut times, 3, at(60_001)), "a minute later");
    }
}
