//! Failure ledger: one JSON line of counts per finished turn, and the per-model report of
//! `hae learn` (docs/design/V0.1-EXTENSIONS.md §B6). Counts only: no prompt or answer text, no
//! arguments, paths or error text; `unknown_tools` holds model-written names, capped.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use hae_protocol::{AgentEvent, Evidence, Flag};
use serde::{Deserialize, Serialize};

/// The file is renamed to `ledger.1.jsonl` (replacing it) when it reaches this size.
const ROTATE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_UNKNOWN_TOOLS: usize = 10;
const MAX_UNKNOWN_NAME: usize = 64;
/// `v` of the lines written now; `v` 1 lines (no verdict fields) are still read.
pub const LEDGER_VERSION: u32 = 2;
/// The order of the evidence line of `hae learn`.
const EVIDENCE: [Evidence; 5] = [
    Evidence::Verified,
    Evidence::Checked,
    Evidence::Unchecked,
    Evidence::Failing,
    Evidence::NoChange,
];

/// Where the engine appends its turn records, and which front end it runs under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ledger {
    /// `<state_dir>/learn/ledger.jsonl`.
    pub path: PathBuf,
    /// `tui` or `run` (headless), so `hae learn` can tell the user's sessions from evals.
    pub mode: String,
}

/// One line of the ledger (`v: 2`; a `v: 1` line has no verdict fields and reads them as empty).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TurnRecord {
    pub v: u32,
    pub ts: u64,
    pub mode: String,
    pub session: String,
    /// Parent session of a subagent turn (`None` for a top-level turn).
    pub parent: Option<String>,
    pub model: String,
    pub agent: String,
    /// `TurnEnd` tag: `completed`, `failed`, `max_steps`, `interrupted`, `permission_rejected`.
    pub end: String,
    pub steps: u32,
    pub tool_calls: BTreeMap<String, u32>,
    /// Calls that returned an error or a non-zero exit (rejections and denies excluded).
    pub tool_errors: BTreeMap<String, u32>,
    pub reminders: BTreeMap<String, u32>,
    pub doom_asks: u32,
    pub unknown_tools: Vec<String>,
    pub rejections: u32,
    pub hook_blocks: u32,
    pub retries: u32,
    pub backoff_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// Wall time of the turn, the base of the report's backoff share.
    pub duration_ms: u64,
    /// The verdict's evidence class; `None` when the turn got no verdict.
    #[serde(default)]
    pub verdict: Option<Evidence>,
    #[serde(default)]
    pub verdict_flags: Vec<Flag>,
    /// The declared check's source (`hook:<id>`, `verify.command`).
    #[serde(default)]
    pub check: Option<String>,
    #[serde(default)]
    pub changed_files: u32,
    #[serde(default)]
    pub tool_timeout_ms: u64,
}

impl TurnRecord {
    /// Count what `event` tells about the turn; the engine passes every event it emits.
    pub(crate) fn record(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::StepStarted { step } => self.steps = self.steps.max(*step),
            AgentEvent::Reminder { kind } => {
                let kind = serde_json::to_value(kind).unwrap_or_default();
                *self
                    .reminders
                    .entry(kind.as_str().unwrap_or("unknown").to_owned())
                    .or_default() += 1;
            }
            AgentEvent::Retrying { delay_ms, .. } => {
                self.retries += 1;
                self.backoff_ms += delay_ms;
            }
            AgentEvent::TurnVerdict { verdict } => {
                self.verdict = Some(verdict.evidence);
                self.verdict_flags = verdict.flags.clone();
                self.check = verdict.check.as_ref().map(|c| c.source.clone());
                self.changed_files = verdict.changed_files;
                self.tool_timeout_ms = verdict.tool_timeout_ms;
            }
            AgentEvent::TurnFinished { reason } => {
                let end = serde_json::to_value(reason).unwrap_or_default();
                self.end = end["type"].as_str().unwrap_or("unknown").to_owned();
            }
            _ => {}
        }
    }

    /// One finished tool call: `known` is whether the registry had the name.
    pub(crate) fn tool(&mut self, name: &str, known: bool, failed: bool, rejected: bool) {
        if !known {
            if self.unknown_tools.len() < MAX_UNKNOWN_TOOLS {
                self.unknown_tools
                    .push(name.chars().take(MAX_UNKNOWN_NAME).collect());
            }
            return;
        }
        *self.tool_calls.entry(name.to_owned()).or_default() += 1;
        if failed {
            *self.tool_errors.entry(name.to_owned()).or_default() += 1;
        }
        self.rejections += u32::from(rejected);
    }
}

impl Ledger {
    /// Append `record` as one line, rotating first when the file is full.
    pub(crate) fn append(&self, record: &TurnRecord) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() >= ROTATE_BYTES) {
            std::fs::rename(&self.path, rotated(&self.path))?;
        }
        let mut line = serde_json::to_string(record).map_err(std::io::Error::other)?;
        line.push('\n');
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?
            .write_all(line.as_bytes())
    }
}

/// `ledger.jsonl` → `ledger.1.jsonl`.
pub fn rotated(path: &Path) -> PathBuf {
    path.with_extension("1.jsonl")
}

/// Totals for one model and mode.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ModelReport {
    pub model: String,
    pub mode: String,
    pub turns: u32,
    /// Turns per end reason.
    pub ends: BTreeMap<String, u32>,
    pub steps: u64,
    pub duration_ms: u64,
    pub backoff_ms: u64,
    pub reminders: BTreeMap<String, u32>,
    pub tool_calls: BTreeMap<String, u32>,
    pub tool_errors: BTreeMap<String, u32>,
    pub unknown_tools: BTreeMap<String, u32>,
    pub doom_asks: u32,
    pub hook_blocks: u32,
    pub rejections: u32,
    /// Turns per verdict class (turns without a verdict are not counted).
    pub evidence: BTreeMap<String, u32>,
    /// Turns per verdict flag.
    pub verdict_flags: BTreeMap<String, u32>,
}

/// What `hae learn` prints: one entry per model and mode, sorted.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    pub models: Vec<ModelReport>,
}

/// Sum the ledger `lines` written at or after `now - days` days, for `mode` (`None` = all).
/// Lines that do not parse are skipped.
pub fn summarize(lines: &str, days: u64, mode: Option<&str>, now: u64) -> Report {
    let since = now.saturating_sub(days * 86_400);
    let mut models: BTreeMap<(String, String), ModelReport> = BTreeMap::new();
    for record in lines
        .lines()
        .filter_map(|l| serde_json::from_str::<TurnRecord>(l).ok())
        .filter(|r| r.ts >= since && mode.is_none_or(|m| m == r.mode))
    {
        let m = models
            .entry((record.model.clone(), record.mode.clone()))
            .or_insert_with(|| ModelReport {
                model: record.model.clone(),
                mode: record.mode.clone(),
                ..ModelReport::default()
            });
        m.turns += 1;
        *m.ends.entry(record.end).or_default() += 1;
        m.steps += u64::from(record.steps);
        m.duration_ms += record.duration_ms;
        m.backoff_ms += record.backoff_ms;
        for (map, add) in [
            (&mut m.reminders, record.reminders),
            (&mut m.tool_calls, record.tool_calls),
            (&mut m.tool_errors, record.tool_errors),
        ] {
            for (k, n) in add {
                *map.entry(k).or_default() += n;
            }
        }
        for name in record.unknown_tools {
            *m.unknown_tools.entry(name).or_default() += 1;
        }
        m.doom_asks += record.doom_asks;
        m.hook_blocks += record.hook_blocks;
        m.rejections += record.rejections;
        if let Some(evidence) = record.verdict {
            *m.evidence
                .entry(crate::verdict::tag(&evidence))
                .or_default() += 1;
        }
        for flag in record.verdict_flags {
            *m.verdict_flags
                .entry(crate::verdict::tag(&flag))
                .or_default() += 1;
        }
    }
    Report {
        models: models.into_values().collect(),
    }
}

impl Report {
    /// The text form; numbers only, no recommendations.
    pub fn to_text(&self) -> String {
        if self.models.is_empty() {
            return "no turns recorded in this period\n".to_owned();
        }
        let mut out = String::new();
        for m in &self.models {
            let ends: Vec<String> = m.ends.iter().map(|(e, n)| format!("{n} {e}")).collect();
            out.push_str(&format!(
                "{}  {}  {} turns ({})\n",
                m.model,
                m.mode,
                thousands(u64::from(m.turns)),
                ends.join(", ")
            ));
            let turns = f64::from(m.turns);
            out.push_str(&format!(
                "  steps/turn {:.1} · rate-limit backoff {} % of turn time\n",
                m.steps as f64 / turns,
                percent(m.backoff_ms as f64, m.duration_ms as f64)
            ));
            let mut reminders: Vec<(&String, &u32)> = m.reminders.iter().collect();
            reminders.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            let reminders: Vec<String> = reminders
                .iter()
                .map(|(k, n)| format!("{k} {}", percent(f64::from(**n), turns)))
                .collect();
            out.push_str(&format!(
                "  reminders per 100 turns: {}\n",
                none_or(&reminders)
            ));
            let errors: Vec<String> = m
                .tool_errors
                .iter()
                .map(|(tool, n)| {
                    let calls = m.tool_calls.get(tool).copied().unwrap_or(0);
                    format!(
                        "{tool} {} % of {}",
                        percent(f64::from(*n), f64::from(calls)),
                        thousands(u64::from(calls))
                    )
                })
                .collect();
            out.push_str(&format!(
                "  tool errors: {} (non-zero exit counted)\n",
                none_or(&errors)
            ));
            let mut unknown: Vec<(&String, &u32)> = m.unknown_tools.iter().collect();
            unknown.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            let unknown: Vec<String> = unknown.iter().map(|(k, n)| format!("{k} ×{n}")).collect();
            out.push_str(&format!("  unknown tools: {}\n", none_or(&unknown)));
            out.push_str(&format!(
                "  doom-loop asks {}, hook blocks {}, permission rejections {}\n",
                m.doom_asks, m.hook_blocks, m.rejections
            ));
            // Only `v` 2 lines carry a verdict: a ledger of `v` 1 lines prints no evidence line.
            if !m.evidence.is_empty() {
                let classes: Vec<String> = EVIDENCE
                    .iter()
                    .map(|e| {
                        let tag = crate::verdict::tag(e);
                        format!("{tag} {}", m.evidence.get(&tag).copied().unwrap_or(0))
                    })
                    .collect();
                let flags: Vec<String> = m
                    .verdict_flags
                    .iter()
                    .map(|(f, n)| format!("{f} {n}"))
                    .collect();
                out.push_str(&format!(
                    "  evidence: {} · flags: {}\n",
                    classes.join(" · "),
                    none_or(&flags)
                ));
            }
        }
        out
    }
}

/// `part / whole` in percent: one decimal under 10, whole numbers above.
fn percent(part: f64, whole: f64) -> String {
    let p = if whole > 0.0 {
        part * 100.0 / whole
    } else {
        0.0
    };
    if p < 10.0 {
        format!("{p:.1}")
    } else {
        format!("{p:.0}")
    }
}

/// `2310` → `2 310`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn none_or(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hae_protocol::{ReminderKind, TurnEnd};

    #[test]
    fn ledger_record_from_events() {
        let mut r = TurnRecord::default();
        for event in [
            AgentEvent::TurnStarted,
            AgentEvent::StepStarted { step: 1 },
            AgentEvent::Retrying {
                attempt: 1,
                delay_ms: 2000,
                message: "429".into(),
            },
            AgentEvent::StepStarted { step: 2 },
            AgentEvent::Reminder {
                kind: ReminderKind::RepeatedError,
            },
            AgentEvent::Reminder {
                kind: ReminderKind::RepeatedError,
            },
            AgentEvent::TurnFinished {
                reason: TurnEnd::MaxSteps,
            },
        ] {
            r.record(&event);
        }
        r.tool("bash", true, true, false);
        r.tool("bash", true, false, false);
        r.tool("edit", true, false, true);
        r.tool(&"x".repeat(80), false, true, false);
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({
                "v": 0, "ts": 0, "mode": "", "session": "", "parent": null, "model": "", "agent": "",
                "end": "max_steps", "steps": 2,
                "tool_calls": {"bash": 2, "edit": 1}, "tool_errors": {"bash": 1},
                "reminders": {"repeated_error": 2}, "doom_asks": 0,
                "unknown_tools": ["x".repeat(64)], "rejections": 1, "hook_blocks": 0,
                "retries": 1, "backoff_ms": 2000, "prompt_tokens": 0, "completion_tokens": 0,
                "duration_ms": 0, "verdict": null, "verdict_flags": [], "check": null,
                "changed_files": 0, "tool_timeout_ms": 0
            })
        );
        for _ in 0..12 {
            r.tool("finish", false, true, false);
        }
        assert_eq!(r.unknown_tools.len(), MAX_UNKNOWN_TOOLS);
    }

    #[test]
    fn ledger_rotates_at_5_mib() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger {
            path: dir.path().join("learn/ledger.jsonl"),
            mode: "run".into(),
        };
        ledger.append(&TurnRecord::default()).unwrap();
        ledger.append(&TurnRecord::default()).unwrap();
        let text = std::fs::read_to_string(&ledger.path).unwrap();
        assert_eq!(text.lines().count(), 2);
        std::fs::write(&ledger.path, vec![b'x'; ROTATE_BYTES as usize]).unwrap();
        ledger.append(&TurnRecord::default()).unwrap();
        assert_eq!(
            std::fs::metadata(rotated(&ledger.path)).unwrap().len(),
            ROTATE_BYTES
        );
        let text = std::fs::read_to_string(&ledger.path).unwrap();
        assert_eq!(text.lines().count(), 1);
    }

    /// Two models, both modes, one old line and one broken line.
    fn fixture(now: u64) -> String {
        let line = |ts: u64, mode: &str, model: &str, extra: serde_json::Value| {
            let mut v = serde_json::json!({
                "v": 1, "ts": ts, "mode": mode, "session": "ses_x", "parent": null,
                "model": model, "agent": "build", "end": "completed", "steps": 10,
                "tool_calls": {}, "tool_errors": {}, "reminders": {}, "doom_asks": 0,
                "unknown_tools": [], "rejections": 0, "hook_blocks": 0, "retries": 0,
                "backoff_ms": 0, "prompt_tokens": 1000, "completion_tokens": 100,
                "duration_ms": 60000
            });
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            v.to_string()
        };
        let lightning = "nvidia/nemotron-3.5-lightning-30b-a3b";
        [
            line(
                now - 100,
                "run",
                lightning,
                serde_json::json!({"steps": 17, "tool_calls": {"bash": 1500, "edit": 800},
                    "tool_errors": {"bash": 330, "edit": 49}, "reminders": {"repeated_error": 2, "cut_off": 1},
                    "unknown_tools": ["finish", "submit", "finish"], "doom_asks": 3, "rejections": 1,
                    "retries": 4, "backoff_ms": 30000}),
            ),
            line(
                now - 200,
                "run",
                lightning,
                serde_json::json!({"end": "failed", "steps": 11, "tool_calls": {"bash": 810, "edit": 240},
                    "tool_errors": {"bash": 178, "edit": 15}, "reminders": {"empty_answer": 1},
                    "doom_asks": 1, "rejections": 1, "backoff_ms": 12000}),
            ),
            line(now - 300, "tui", lightning, serde_json::json!({})),
            line(
                now - 400,
                "run",
                "nvidia/nemotron-3-ultra-550b-a55b",
                serde_json::json!({"end": "max_steps"}),
            ),
            line(now - 40 * 86_400, "run", lightning, serde_json::json!({})),
            "not json".to_owned(),
        ]
        .join("\n")
    }

    #[test]
    fn ledger_summarize_golden() {
        let now = 1_763_650_000;
        let report = summarize(&fixture(now), 30, None, now);
        assert_eq!(
            report.to_text(),
            "\
nvidia/nemotron-3-ultra-550b-a55b  run  1 turns (1 max_steps)
  steps/turn 10.0 · rate-limit backoff 0.0 % of turn time
  reminders per 100 turns: none
  tool errors: none (non-zero exit counted)
  unknown tools: none
  doom-loop asks 0, hook blocks 0, permission rejections 0
nvidia/nemotron-3.5-lightning-30b-a3b  run  2 turns (1 completed, 1 failed)
  steps/turn 14.0 · rate-limit backoff 35 % of turn time
  reminders per 100 turns: repeated_error 100, cut_off 50, empty_answer 50
  tool errors: bash 22 % of 2 310, edit 6.2 % of 1 040 (non-zero exit counted)
  unknown tools: finish ×2, submit ×1
  doom-loop asks 4, hook blocks 0, permission rejections 2
nvidia/nemotron-3.5-lightning-30b-a3b  tui  1 turns (1 completed)
  steps/turn 10.0 · rate-limit backoff 0.0 % of turn time
  reminders per 100 turns: none
  tool errors: none (non-zero exit counted)
  unknown tools: none
  doom-loop asks 0, hook blocks 0, permission rejections 0
"
        );
        let tui = summarize(&fixture(now), 30, Some("tui"), now);
        assert_eq!(tui.models.len(), 1);
        assert_eq!(
            serde_json::to_value(&tui).unwrap(),
            serde_json::json!({"models": [{
                "model": "nvidia/nemotron-3.5-lightning-30b-a3b", "mode": "tui", "turns": 1,
                "ends": {"completed": 1}, "steps": 10, "duration_ms": 60000, "backoff_ms": 0,
                "reminders": {}, "tool_calls": {}, "tool_errors": {}, "unknown_tools": {},
                "doom_asks": 0, "hook_blocks": 0, "rejections": 0, "evidence": {},
                "verdict_flags": {}
            }]})
        );
        // The 40-day-old line counts only with a longer window.
        assert_eq!(
            summarize(&fixture(now), 60, Some("run"), now).models[1].turns,
            3
        );
        assert_eq!(
            summarize("", 30, None, now).to_text(),
            "no turns recorded in this period\n"
        );
    }
}
