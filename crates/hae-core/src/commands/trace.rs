//! `/trace`: the last turn's verdict as the evidence panel (ctrl+g) shows it: the summary, the
//! last change and the run after it, the declared check, the changed-file count, flags and gaps.
//! Paths and programs were chosen by the model, so they are shown escaped.

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::{CallRef, ExitStatus};

use super::config::{scrub, secrets};
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "trace",
        summary: "show the last turn's verdict, its gaps and evidence",
        group: Group::Diagnostics,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    // The newest verdict of the trace file, and whether its turn left the chat.
    let newest = || {
        let data = ctx.store.as_ref()?.dir.parent()?;
        let file = data
            .join("traces")
            .join(format!("{}.jsonl", ctx.live.session_id));
        let records = crate::knowledge::read_trace(&file);
        let left = crate::trace::left(&records);
        (records.into_iter().zip(left))
            .rev()
            .find_map(|(r, left)| match r {
                crate::trace::TraceRecord::Verdict {
                    verdict,
                    child: None,
                    ..
                } => Some((verdict, left)),
                _ => None,
            })
    };
    let (earlier, left) = newest().unzip();
    // A resumed chat's last verdict is in its trace file (T99-005).
    let Some(v) = &ctx.live.verdict.clone().or(earlier) else {
        return Ok(Reply::plain(
            "no verdict yet: it comes when a turn completes (verify.report on)",
        ));
    };
    let mut lines = vec![v.summary.clone()];
    if left == Some(true) {
        lines.push("this turn left the chat: you went back".to_owned());
    }
    for (class, call) in [("change", &v.last_change), ("run", &v.last_run)] {
        if let Some(c) = call {
            lines.push(call_row(class, c));
        }
    }
    lines.push(match &v.check {
        Some(c) => format!(
            "check    {}  exit {}  {:.1} s",
            c.source,
            exit_word(c.exit),
            c.duration_ms as f64 / 1000.0
        ),
        None => "check    none".to_owned(),
    });
    lines.push(format!("changed  {} files", v.changed_files));
    if !v.flags.is_empty() {
        let mut text = format!("flags    {}", words(serde_json::to_value(&v.flags)));
        if !v.flagged_paths.is_empty() {
            text += &format!(": {}", v.flagged_paths.join(", "));
        }
        lines.push(text);
    }
    lines.push(if v.gaps.is_empty() {
        "gaps     none".to_owned()
    } else {
        format!("gaps     {}", words(serde_json::to_value(&v.gaps)))
    });
    let text = scrub(&lines.join("\n"), &secrets(ctx));
    Ok(Reply::plain(text).with_data(serde_json::to_value(v).unwrap_or_default()))
}

fn call_row(class: &str, c: &CallRef) -> String {
    let what = c.path.as_deref().or(c.program.as_deref()).unwrap_or("?");
    let exit = match c.exit {
        None | Some(ExitStatus::NotApplicable) => String::new(),
        Some(e) => format!("  exit {}", exit_word(e)),
    };
    format!("step {:<3} {class:<7} {what}{exit}", c.step)
}

fn exit_word(exit: ExitStatus) -> String {
    match exit {
        ExitStatus::Code(n) => n.to_string(),
        ExitStatus::Signal(n) => format!("signal {n}"),
        ExitStatus::Timeout => "timeout".to_owned(),
        ExitStatus::ToolError => "error".to_owned(),
        ExitStatus::Unknown => "unknown".to_owned(),
        ExitStatus::NotApplicable => "-".to_owned(),
    }
}

/// `["a_b","c"]` → `a_b, c`: the serde names of flags or gaps.
fn words(value: Result<serde_json::Value, serde_json::Error>) -> String {
    let value = value.unwrap_or_default();
    let names: Vec<&str> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use hae_protocol::{CheckRef, Evidence, Flag, Gap, Verdict};

    use super::super::test_support::{ctx, reply};
    use super::*;

    #[test]
    fn shows_the_panel_rows_and_escapes_paths() {
        let mut ctx = ctx();
        assert!(reply(&ctx, "/trace").0.starts_with("no verdict yet"));
        let call = |step, path: Option<&str>, program: Option<&str>, exit| CallRef {
            seq: step,
            step,
            path: path.map(str::to_owned),
            program: program.map(str::to_owned),
            exit,
        };
        ctx.live.verdict = Some(Verdict {
            evidence: Evidence::Failing,
            flags: vec![Flag::ProtectedWritten],
            gaps: vec![Gap::Truncated, Gap::ExitMasked],
            last_change: Some(call(2, Some("src/a\x1b.rs"), None, None)),
            last_run: Some(call(3, None, Some("cargo"), Some(ExitStatus::Code(101)))),
            check: Some(CheckRef {
                source: "verify.command".into(),
                exit: ExitStatus::Code(1),
                duration_ms: 1500,
            }),
            changed_files: 1,
            flagged_paths: vec!["tests/t.rs".into()],
            backoff_ms: 0,
            tool_timeout_ms: 0,
            wall_ms: 10,
            summary: "failing: cargo exit 101".into(),
            looked_at: vec![],
            outside_calls: vec![],
        });
        let (text, error) = reply(&ctx, "/trace");
        assert!(!error);
        assert_eq!(
            text,
            "failing: cargo exit 101\n\
             step 2   change  src/a\\u{1b}.rs\n\
             step 3   run     cargo  exit 101\n\
             check    verify.command  exit 1  1.5 s\n\
             changed  1 files\n\
             flags    protected_written: tests/t.rs\n\
             gaps     truncated, exit_masked"
        );
    }
}
