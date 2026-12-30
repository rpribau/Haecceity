//! `skills/install` (ST7d): `hae skills install`, from a person's page. It is the same parse,
//! fetch, scan and store as the terminal (`hae-skills`), with the same limits and refusals, and
//! nothing else: without a `hash` it answers the plan, with the plan's `hash` it installs exactly
//! the bytes the plan showed (no second fetch). A dangerous finding refuses the install (the
//! terminal's `--allow-dangerous` is not offered here). The skill waits in Review: installing
//! approves nothing (docs/EXTENSIONS.md, "Installed skills").

use hae_config::settings_log::url_shown;
use hae_protocol::visible;
use hae_protocol::wire::{
    RpcError, SettingsRefusal, SkillInstallParams, SkillInstallPlan, SkillInstallResult,
};
use hae_skills::fetch::{Fetched, Fetcher};
use hae_skills::source::{self, Parsed, Source};
use hae_skills::{Store, scan_files, store};
use serde_json::Value;
use sha2::Digest;
use tokio::time::Instant;

use super::{refuse, to_value};
use crate::Slots;
use crate::gate::{self, ConfirmCheck};

/// A plan shown to one connection: what a `skills/install` with its hash installs.
pub(super) struct Planned {
    at: Instant,
    hash: String,
    parsed: Parsed,
    fetched: Fetched,
    verdict: &'static str,
    refused: bool,
}

impl std::fmt::Debug for Planned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Planned").finish_non_exhaustive()
    }
}

const DANGEROUS: &str =
    "The check found something dangerous in this skill, so it is not installed.";
const CHANGED: &str = "This is not the skill you were shown. Look at it again.";

pub async fn skill_install(slots: &Slots, conn: &str, params: Value) -> Result<Value, RpcError> {
    let info = slots.conn_info(conn)?;
    gate::settings_write(&info).map_err(gate::settings_error)?;
    let p: SkillInstallParams = super::parse(params)?;
    let source = p.source.trim();
    // The source as sent: `trim` would take a `\r` off and hand the rest on.
    if source.is_empty() || source.len() > 2048 || p.source.chars().any(char::is_control) {
        return Err(super::bad_value(
            &["source".to_owned()],
            "a name or an address of one line",
        ));
    }
    to_value(match &p.hash {
        None => plan(slots, conn, source).await?,
        Some(hash) => install(slots, conn, source, hash)?,
    })
}

/// A refusal of the fetch or the store, in its own words: shown as text, cut, and without a
/// query or a credential an address carried.
fn failed(e: &anyhow::Error, parsed: Option<&Parsed>) -> RpcError {
    let mut text = format!("{e:#}");
    if let Some(Parsed {
        source: Source::Url(url),
        ..
    }) = parsed
    {
        text = text.replace(url.as_str(), &url_shown(url.as_str()));
    }
    let cut: String = visible(&text).chars().take(300).collect();
    refuse(SettingsRefusal::BadValue, &cut)
}

/// Where it comes from, as shown: the address without its query, else what was resolved.
fn from(parsed: &Parsed, fetched: &Fetched) -> String {
    match &parsed.source {
        Source::Url(url) => url_shown(url.as_str()),
        _ => visible(&fetched.resolved),
    }
}

/// A name the store already holds (the store refuses it again at the install).
fn taken(store: &Store, name: &str) -> Result<(), RpcError> {
    let lock = store.lock().map_err(|e| failed(&e, None))?;
    if lock.installed.contains_key(name) || std::fs::symlink_metadata(store.root.join(name)).is_ok()
    {
        return Err(refuse(
            SettingsRefusal::BadValue,
            &format!("A skill named {} is already installed.", visible(name)),
        ));
    }
    Ok(())
}

async fn plan(slots: &Slots, conn: &str, source: &str) -> Result<SkillInstallResult, RpcError> {
    let host = slots.host();
    let memory = host.settings();
    let now = Instant::now();
    // A plan reaches the network: it shares the confirmations a minute.
    let ok = memory.with(conn, |s| {
        let ok = gate::settings_rate(&mut s.confirms, gate::SETTINGS_CONFIRMS_PER_MINUTE, now);
        if ok {
            s.confirms.push_back(now);
        }
        s.skill = None;
        ok
    });
    if !ok {
        return Err(refuse(
            SettingsRefusal::TooMany,
            "too many changes at once; wait a moment",
        ));
    }
    // A parse error repeats what it was given: an address is shown as its origin.
    // T143-006: replaced before the cut, or a long address is no longer found and its start,
    // a login included, is said back.
    let parsed = source::parse(source).map_err(|e| {
        let mut text = format!("{e:#}");
        if source.contains("://") {
            for given in [source, source.trim(), &visible(source)] {
                text = text.replace(given, &url_shown(source));
            }
        }
        failed(&anyhow::anyhow!(text), None)
    })?;
    // A page has no folder it stands in: `./x` would be read from wherever Haecceity started.
    if matches!(&parsed.source, Source::Local(path) if path.is_relative()) {
        return Err(refuse(
            SettingsRefusal::BadValue,
            "Give the folder's whole path, from / or from ~/.",
        ));
    }
    // Every host is said before its first request, where `hae serve` runs (the terminal's rule).
    let terminal = memory
        .terminal
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let fetcher = Fetcher::new(Box::new(move |line| {
        if let Some(say) = &terminal {
            say(format!("skills: {}", visible(line)));
        }
    }));
    let fetched = fetcher
        .fetch(&parsed.source)
        .await
        .map_err(|e| failed(&e, Some(&parsed)))?;
    let scan = scan_files(&fetched.bundle.files);
    let store = Store::new(host.data_dir());
    let name = store
        .name_of(&parsed, &fetched)
        .map_err(|e| failed(&e, Some(&parsed)))?;
    taken(&store, &name)?;
    let files = store::records(&fetched.bundle)
        .iter()
        .map(|f| {
            let runs = match (&f.language, f.executable) {
                (Some(language), _) => format!(", a program ({language})"),
                (None, true) => ", a program".to_owned(),
                (None, false) => String::new(),
            };
            format!("{} ({} bytes{runs})", visible(&f.path), f.size)
        })
        .chain((fetched.bundle.skipped.iter()).map(|s| format!("Not kept: {}", visible(s))))
        .collect();
    let mut shown = SkillInstallPlan {
        hash: String::new(),
        name,
        from: format!("{} ({})", from(&parsed, &fetched), parsed.trust_level()),
        files,
        findings: scan.lines(),
        refused: scan.dangerous(),
    };
    let bound = serde_json::json!([
        &shown.name,
        &shown.from,
        fetched.bundle.content_hash(),
        &shown.findings
    ]);
    shown.hash = sha2::Sha256::digest(bound.to_string().as_bytes())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    let planned = Planned {
        at: Instant::now(),
        hash: shown.hash.clone(),
        verdict: scan.verdict(),
        refused: shown.refused,
        parsed,
        fetched,
    };
    memory.with(conn, |s| s.skill = Some(planned));
    Ok(SkillInstallResult {
        plan: Some(shown),
        installed: None,
    })
}

fn install(
    slots: &Slots,
    conn: &str,
    source: &str,
    hash: &str,
) -> Result<SkillInstallResult, RpcError> {
    let host = slots.host();
    let memory = host.settings();
    let now = Instant::now();
    // Single use, and the same gate as a confirmation: 300 ms to 120 s after it was shown.
    let planned = memory.with(conn, |s| s.skill.take());
    let Some(planned) = planned else {
        return Err(refuse(
            SettingsRefusal::Expired,
            "Look at the skill again before you install it.",
        ));
    };
    let held = (planned.hash.as_str(), planned.hash.as_str(), planned.at, "");
    match gate::settings_confirm(Some(held), hash, hash, "", now) {
        ConfirmCheck::Ok if planned.parsed.identifier == source => {}
        ConfirmCheck::TooSoon => {
            memory.with(conn, |s| {
                s.skill.get_or_insert(planned);
            });
            return Err(refuse(
                SettingsRefusal::TooSoon,
                "read it first: available in a moment",
            ));
        }
        ConfirmCheck::Expired => {
            return Err(refuse(
                SettingsRefusal::Expired,
                "Look at the skill again before you install it.",
            ));
        }
        _ => return Err(refuse(SettingsRefusal::Changed, CHANGED)),
    }
    if planned.refused {
        return Err(refuse(SettingsRefusal::Never, DANGEROUS));
    }
    let store = Store::new(host.data_dir());
    let entry = {
        let _one = memory.installing.lock().unwrap_or_else(|e| e.into_inner());
        store
            .install(&planned.parsed, &planned.fetched, planned.verdict)
            .map_err(|e| failed(&e, Some(&planned.parsed)))?
    };
    memory.say(format!(
        "skills: installed {} from {}, on the web page, {}; it waits for your approval",
        visible(&entry.name),
        from(&planned.parsed, &planned.fetched),
        chrono::Local::now().format("%H:%M"),
    ));
    Ok(SkillInstallResult {
        plan: None,
        installed: Some(entry.name),
    })
}
