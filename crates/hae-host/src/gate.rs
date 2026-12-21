//! The host's gates on `session/op` (WIRE-V1 §4.2; TRUST-WITHOUT-CODE §8 as UI-AUDIT A5 amended
//! it). Pure functions over what the host knows of the connection, the slot and the clock, so
//! every refusal has a test. The engine keeps its own checks (it recomputes the trust hash and
//! refuses `TrustDecide` without a trust screen); these come first and are never taken from a
//! page.

use std::collections::HashMap;
use std::time::Duration;

use hae_protocol::wire::{RpcError, TrustRefusal, codes};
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
    fn config_write_only_from_a_paired_person() {
        assert!(config_write(&browser(), false));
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
}
