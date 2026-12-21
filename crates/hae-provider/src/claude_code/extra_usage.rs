//! Extra-usage policy (port of `extra_usage.py`, #43): what a turn does once the Claude account
//! has passed its plan limits and draws paid extra usage. State lives in memory per process,
//! keyed by the login a child signs in with; nothing is written to disk.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::setup::{Env, Settings, config_dir};

const RECHECK_SECS: f64 = 15.0 * 60.0;
const PROVIDER: &str = "claude-subscription";

#[derive(Debug, Clone)]
struct Known {
    using_overage: bool,
    resets_at: Option<f64>,
    until: f64,
}

static STATE: Mutex<Option<HashMap<String, Known>>> = Mutex::new(None);
static NOTIFIED: Mutex<Option<HashSet<(String, u64)>>> = Mutex::new(None);

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The login a child env signs in with: its config dir, and a digest of the token that
/// overrides it (the token itself is never kept).
pub fn account_key(env: &Env) -> String {
    let digest = env
        .get(super::setup::OAUTH_TOKEN_ENV)
        .filter(|t| !t.is_empty())
        .map(|t| {
            Sha256::digest(t.as_bytes())
                .iter()
                .take(8)
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        })
        .unwrap_or_default();
    format!("{}|{digest}", config_dir(env).display())
}

/// The setting's mode; an unknown value is `stop` (a typo must not spend money).
pub fn mode(settings: &Settings) -> &'static str {
    let raw = settings.get("extra_usage");
    let word = match raw {
        None => return "notify",
        Some(Value::String(s)) => s.trim().to_lowercase(),
        Some(_) => String::new(),
    };
    match word.as_str() {
        "allow" => "allow",
        "notify" => "notify",
        "ask" => "ask",
        "stop" => "stop",
        _ => {
            tracing::warn!(
                "claude-subscription: unknown extra_usage setting {}, treating it as 'stop'",
                raw.map(|v| v.to_string()).unwrap_or_default()
            );
            "stop"
        }
    }
}

fn epoch(value: Option<&Value>) -> Option<f64> {
    let v = value?.as_f64().filter(|v| *v > 0.0)?;
    Some(if v > 1e11 { v / 1000.0 } else { v })
}

fn iso(epoch: f64) -> String {
    chrono::DateTime::from_timestamp(epoch as i64, 0).map_or(String::new(), |t| {
        t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    })
}

fn parse_iso(value: &str) -> Option<f64> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(&v.replace(' ', "T"))
        .map(|t| t.timestamp() as f64)
        .ok()
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(v, "%Y-%m-%dT%H:%M:%S")
                .ok()
                .map(|t| t.and_utc().timestamp() as f64)
        })
}

fn record(key: &str, using: bool, resets_at: Option<f64>) {
    let t = now();
    let until = match resets_at {
        Some(r) if using && r > t => r,
        _ => t + RECHECK_SECS,
    };
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(
            key.to_owned(),
            Known {
                using_overage: using,
                resets_at,
                until,
            },
        );
}

/// The early-stop threshold as a percent in (0, 100]; unset or invalid means 100 (#398).
pub fn reserve_percent(settings: &Settings) -> f64 {
    let percent = match settings.get("extra_usage_reserve_percent") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    percent
        .filter(|p: &f64| p.is_finite() && *p > 0.0 && *p <= 100.0)
        .unwrap_or(100.0)
}

/// A finite number as a 0-100 percent (`fraction`: the legacy windows send 0..1).
fn usage_percent(value: Option<&Value>, fraction: bool) -> Option<f64> {
    let n = value?.as_f64().filter(|n| n.is_finite())?;
    Some(if fraction && n <= 1.0 { n * 100.0 } else { n })
}

/// Feed one native `rate_limit_event`; warns once per window under `notify`.
pub fn observe(key: &str, event: &Value, settings: &Settings) {
    let Some(info) = event.get("rate_limit_info").filter(|i| i.is_object()) else {
        return;
    };
    let window = info
        .get("rateLimitType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut using = info.get("isUsingOverage") == Some(&Value::Bool(true)) || window == "overage";
    let resets_at = epoch(info.get("resetsAt"));
    let current = mode(settings);
    if !using
        && info.get("overageStatus").and_then(Value::as_str) == Some("allowed")
        && matches!(current, "ask" | "stop")
    {
        let reserve = reserve_percent(settings);
        let used = ["five_hour", "seven_day"]
            .iter()
            .filter_map(|w| {
                usage_percent(
                    info.pointer(&format!("/unifiedWindows/{w}/utilization")),
                    true,
                )
            })
            .reduce(f64::max);
        using = reserve < 100.0 && used.is_some_and(|u| u >= reserve);
    }
    record(key, using, resets_at);
    if !using || current != "notify" {
        return;
    }
    let first = NOTIFIED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert((key.to_owned(), resets_at.map_or(0, |r| r as u64)));
    if first {
        let until = resets_at.map_or(String::new(), |r| {
            format!(" until the plan limit resets at {}", iso(r))
        });
        tracing::warn!(
            "Claude subscription is drawing paid extra usage{until}. Set providers.{PROVIDER}.settings.extra_usage \
             to 'ask' or 'stop' to refuse it."
        );
    }
}

/// Feed a `get_usage` `rate_limits` body: spilling means extra usage is on and an account-wide
/// window is at `threshold`.
pub fn observe_usage(key: &str, limits: &Value, threshold: f64) -> (bool, Option<f64>) {
    let mut full: Vec<Option<f64>> = Vec::new();
    let entries = limits.get("limits").and_then(Value::as_array);
    for entry in entries.into_iter().flatten() {
        if matches!(
            entry.get("kind").and_then(Value::as_str),
            Some("session" | "weekly_all")
        ) && usage_percent(entry.get("percent"), false).unwrap_or(0.0) >= threshold
        {
            full.push(
                entry
                    .get("resets_at")
                    .and_then(Value::as_str)
                    .and_then(parse_iso),
            );
        }
    }
    if entries.is_none_or(Vec::is_empty) {
        for name in ["five_hour", "seven_day"] {
            let window = limits.get(name);
            if usage_percent(window.and_then(|w| w.get("utilization")), true).unwrap_or(0.0)
                >= threshold
            {
                full.push(
                    window
                        .and_then(|w| w.get("resets_at"))
                        .and_then(Value::as_str)
                        .and_then(parse_iso),
                );
            }
        }
    }
    let resets_at = full.iter().copied().max_by(|a, b| {
        a.unwrap_or(0.0)
            .partial_cmp(&b.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let resets_at = resets_at.flatten();
    let using =
        limits.pointer("/extra_usage/is_enabled") == Some(&Value::Bool(true)) && !full.is_empty();
    record(key, using, resets_at);
    (using, resets_at)
}

/// `Err(message)` when the setting refuses extra usage the account is drawing. `probe` runs
/// Claude Code's zero-inference `get_usage`, only under `ask`/`stop` without a current answer; a
/// probe that cannot tell refuses too (these modes exist to prevent unapproved spend).
pub async fn admit<F, Fut>(key: &str, settings: &Settings, probe: F) -> Result<(), Blocked>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Value, String>>,
{
    let current = mode(settings);
    if matches!(current, "allow" | "notify") {
        return Ok(());
    }
    let t = now();
    let allowed = parse_iso(&settings.text("extra_usage_allowed_until"));
    if current == "ask" && allowed.is_some_and(|a| a > t) {
        return Ok(());
    }
    let known = STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .get(key)
        .cloned()
        .filter(|k| t < k.until);
    let known = match known {
        Some(k) => k,
        None => {
            if let Some(map) = STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                map.remove(key); // a stale answer must not outlive a probe that could not tell
            }
            let limits = probe().await.map_err(|reason| Blocked {
                message: format!(
                    "Could not check whether this Claude account is drawing paid extra usage ({reason}), and \
                     the extra_usage setting is '{current}', so the request was not sent. Fix the cause and \
                     send the message again, or set providers.{PROVIDER}.settings.extra_usage to \"notify\" \
                     to send without this check."
                ),
                resets_at: None,
            })?;
            let (using, resets_at) = observe_usage(key, &limits, reserve_percent(settings));
            Known {
                using_overage: using,
                resets_at,
                until: t,
            }
        }
    };
    if !known.using_overage {
        return Ok(());
    }
    let when = known
        .resets_at
        .map_or(String::new(), |r| format!(" (resets at {})", iso(r)));
    let how = if current == "ask" {
        let until = iso(known.resets_at.unwrap_or(t + 3600.0));
        format!(
            " To allow extra usage until then, set providers.{PROVIDER}.settings.extra_usage_allowed_until \
             to \"{until}\" and send the message again."
        )
    } else {
        format!(
            " To continue on extra usage, set providers.{PROVIDER}.settings.extra_usage to \"ask\" (asks once \
             per limit window) or \"allow\"."
        )
    };
    let reserve = reserve_percent(settings);
    let what = if reserve < 100.0 {
        format!(
            "a plan window has reached the {reserve}% extra_usage_reserve_percent, so the next request may \
             be billed as extra usage"
        )
    } else {
        "this account is now drawing paid extra usage".to_owned()
    };
    Err(Blocked {
        message: format!(
            "Claude plan limit reached{when}: {what}, and the extra_usage setting is '{current}', so the \
             request was not sent.{how}"
        ),
        resets_at: known.resets_at,
    })
}

/// A refusal by the `extra_usage` setting.
#[derive(Debug)]
pub struct Blocked {
    pub message: String,
    pub resets_at: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(v: Value) -> Settings {
        Settings(serde_json::from_value(v).unwrap())
    }

    #[tokio::test]
    async fn stop_refuses_while_spilling_and_unknown_refuses_too() {
        let s = settings(json!({"extra_usage": "stop"}));
        let key = "test-stop|";
        let spilling = json!({"extra_usage": {"is_enabled": true},
                              "limits": [{"kind": "session", "percent": 100, "resets_at": "2099-01-01T00:00:00Z"}]});
        let err = admit(key, &s, || async { Ok(spilling.clone()) })
            .await
            .unwrap_err();
        assert!(
            err.message
                .starts_with("Claude plan limit reached (resets at 2099-01-01T00:00:00Z)"),
            "{}",
            err.message
        );
        // Remembered until the reset: no second probe.
        let err = admit(key, &s, || async { panic!("probed again") })
            .await
            .unwrap_err();
        assert!(err.message.contains("'stop'"));
        let err = admit("test-unknown|", &s, || async { Err("no answer".into()) })
            .await
            .unwrap_err();
        assert!(err.message.starts_with("Could not check"));
        assert!(
            admit("x|", &settings(json!({})), || async { panic!() })
                .await
                .is_ok(),
            "notify never probes"
        );
    }

    #[tokio::test]
    async fn ask_window_and_reserve() {
        let s = settings(
            json!({"extra_usage": "ask", "extra_usage_allowed_until": "2999-01-01T00:00:00Z"}),
        );
        assert!(admit("test-ask|", &s, || async { panic!() }).await.is_ok());
        let s = settings(json!({"extra_usage": "stop", "extra_usage_reserve_percent": "97"}));
        assert_eq!(reserve_percent(&s), 97.0);
        let near = json!({"extra_usage": {"is_enabled": true}, "limits": [{"kind": "weekly_all", "percent": 98}]});
        assert!(
            admit("test-reserve|", &s, || async { Ok(near.clone()) })
                .await
                .is_err()
        );
        assert_eq!(mode(&settings(json!({"extra_usage": "typo"}))), "stop");
    }
}

/// The plan-window headers (`anthropic-ratelimit-unified-*`) of the last answer Anthropic gave a
/// turn in this process, per login, with the time they were seen (CS2). Not secrets: statuses,
/// fractions, epoch resets. `/usage` shows them next to Claude Code's own usage check.
type Headers = Vec<(String, String)>;
static PLAN: Mutex<Option<HashMap<String, (f64, Headers)>>> = Mutex::new(None);

pub fn observe_plan(key: &str, headers: Vec<(String, String)>) {
    if headers.is_empty() {
        return;
    }
    PLAN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key.to_owned(), (now(), headers));
}

/// `/usage` lines from the last answer's plan-window headers, empty when none was seen.
pub fn plan_lines(key: &str) -> Vec<String> {
    let Some((seen, headers)) = PLAN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(key).cloned())
    else {
        return Vec::new();
    };
    plan_lines_from(seen, &headers)
}

fn time(epoch: f64) -> String {
    chrono::DateTime::from_timestamp(epoch as i64, 0).map_or(String::new(), |t| {
        t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    })
}

fn plan_lines_from(seen: f64, headers: &[(String, String)]) -> Vec<String> {
    let get = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k == &format!("anthropic-ratelimit-unified-{name}"))
            .map(|(_, v)| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let mut lines = Vec::new();
    for (prefix, label) in [
        ("5h", "5-hour window"),
        ("7d", "7-day window"),
        ("overage", "Extra usage"),
    ] {
        let mut parts = Vec::new();
        if let Some(status) = get(&format!("{prefix}-status")) {
            parts.push(status);
        }
        if let Some(u) = get(&format!("{prefix}-utilization")).and_then(|u| u.parse::<f64>().ok()) {
            // A fraction (0.12) or, defensively, a percent (12).
            let percent = if u <= 1.0 { u * 100.0 } else { u };
            parts.push(format!("{}% used", percent.round()));
        }
        if let Some(r) = get(&format!("{prefix}-reset")).and_then(|r| r.parse::<f64>().ok()) {
            parts.push(format!("resets {}", time(r)));
        }
        if let Some(reason) = get(&format!("{prefix}-disabled-reason")) {
            parts.push(format!("({reason})"));
        }
        if !parts.is_empty() {
            lines.push(format!("{label}: {}", parts.join(", ")));
        }
    }
    if lines.is_empty() {
        return lines;
    }
    let mut out = vec![format!("Last Claude answer ({}):", time(seen))];
    out.extend(lines.into_iter().map(|l| format!("  {l}")));
    out
}

#[cfg(test)]
mod plan_tests {
    use super::plan_lines_from;

    #[test]
    fn plan_headers_become_usage_lines() {
        let h = |k: &str, v: &str| (format!("anthropic-ratelimit-unified-{k}"), v.to_owned());
        let lines = plan_lines_from(
            1_797_494_400.0,
            &[
                h("5h-status", "allowed"),
                h("5h-utilization", "0.12"),
                h("5h-reset", "1797508800"),
                h("7d-status", "allowed"),
                h("7d-utilization", "0.4"),
                h("overage-status", "rejected"),
                h("overage-disabled-reason", "out_of_credits"),
                h("representative-claim", "five_hour"),
            ],
        );
        assert_eq!(
            lines,
            [
                "Last Claude answer (2026-12-17T08:00:00Z):",
                "  5-hour window: allowed, 12% used, resets 2026-12-17T12:00:00Z",
                "  7-day window: allowed, 40% used",
                "  Extra usage: rejected, (out_of_credits)",
            ]
        );
        assert!(plan_lines_from(0.0, &[]).is_empty());
    }
}
