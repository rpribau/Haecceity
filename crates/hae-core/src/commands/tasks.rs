//! `/tasks`, `/tasks stop <n>` (docs/design/V0.3.2-PART-B.md §3.5): what works for this chat now,
//! what `bash` left running for it, and what its subagents did.

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::text::{hide_credentials, visible};
use hae_tools::builtin::{BackgroundJob, background_jobs, stop_background_job};
use serde_json::json;
use std::time::Instant;

use super::usage::{Ran, commas, counted, ran};
use super::{Builtin, CommandCtx, NO_TURN_YET, Reply, saved_session};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "tasks",
        summary: "show the subagents and background commands of this chat",
        group: Group::Session,
        args: "[stop <n>]",
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const NOTHING: &str = "nothing is running for this chat, and no subagent has worked in it";

/// Finished subagents shown by name, and the characters of a command or a label.
const LAST: usize = 10;
const MAX_COMMAND: usize = 80;
const MAX_LABEL: usize = 60;

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    match args.split_whitespace().collect::<Vec<_>>()[..] {
        [] => list(ctx),
        ["stop", n] => stop(ctx, n),
        _ => Err("usage: /tasks, or /tasks stop <n>".to_owned()),
    }
}

/// The sessions of the subagents that run now: what they leave running is this chat's.
fn children(ctx: &CommandCtx) -> Vec<String> {
    (crate::run::lock(&ctx.permissions).iter())
        .filter_map(|m| m.child_session())
        .collect()
}

fn stop(ctx: &CommandCtx, n: &str) -> Result<Reply, String> {
    let stopped =
        (n.parse().ok()).and_then(|n| stop_background_job(&ctx.live.session_id, &children(ctx), n));
    let Some((job, left)) = stopped else {
        return Err(format!(
            "no background command {} runs for this chat; /tasks lists them",
            visible(n)
        ));
    };
    let command = command(&job);
    if !left.is_empty() {
        let pids: Vec<String> = left.iter().map(i32::to_string).collect();
        return Err(format!(
            "could not stop {command}: process {} may still run",
            pids.join(", ")
        ));
    }
    let text = format!("stopped: {command}");
    let data = json!({ "stopped": [{ "n": job.number, "text": text }] });
    Ok(Reply::plain(text).with_data(data))
}

fn list(ctx: &CommandCtx) -> Result<Reply, String> {
    let session = match saved_session(ctx) {
        Err(e) if e == NO_TURN_YET => Default::default(),
        other => other?,
    };
    let done = ran(&session.messages, LAST);
    let jobs = background_jobs(&ctx.live.session_id, &children(ctx));
    let running = &ctx.live.children;

    let mut text = Vec::new();
    if !running.is_empty() {
        text.push("running now:".to_owned());
        text.extend(running.iter().map(|c| {
            row(
                &named(&cut(&c.agent, MAX_LABEL), &cut(&c.label, MAX_LABEL)),
                &ago(c.started),
            )
        }));
    }
    if !jobs.is_empty() {
        text.push("background commands (left running by bash):".to_owned());
        text.extend(jobs.iter().map(|j| {
            let what = format!("{}  {}", j.number, command(j));
            row(&what, &ago(j.started))
        }));
    }
    if let Some(Ran { runs, tokens, last }) = &done {
        text.push(format!(
            "subagents of this chat ({}, {} tokens):",
            counted(*runs as u64, "run"),
            commas(*tokens)
        ));
        text.extend(last.iter().map(finished));
    }
    let how: Vec<&str> = [
        (!jobs.is_empty()).then_some("stop a background command with /tasks stop <n>"),
        (!running.is_empty()).then_some("Esc stops the running turn and its subagents"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !how.is_empty() {
        text.push(how.join("; "));
    }
    if text.is_empty() {
        text.push(NOTHING.to_owned());
    }

    let running: Vec<_> = (running.iter())
        .map(|c| {
            json!({
                "agent": cut(&c.agent, MAX_LABEL),
                "label": cut(&c.label, MAX_LABEL),
                "seconds": c.started.elapsed().as_secs(),
            })
        })
        .collect();
    let background: Vec<_> = (jobs.iter())
        .map(|j| {
            json!({
                "n": j.number,
                "command": command(j),
                "seconds": j.started.elapsed().as_secs(),
            })
        })
        .collect();
    let subagents = done.map(|d| json!({ "runs": d.runs, "tokens": d.tokens, "last": d.last }));
    Ok(Reply::plain(text.join("\n")).with_data(json!({
        "running": running,
        "background": background,
        "subagents": subagents,
    })))
}

/// The line of a finished subagent, from [`Ran::last`].
fn finished(c: &serde_json::Value) -> String {
    let text = |key: &str| c[key].as_str().unwrap_or_default();
    let number = |key: &str| c[key].as_u64().unwrap_or(0);
    let side = format!(
        "{} · {} · {} s · {} tokens",
        text("status").replace('_', " "),
        counted(number("steps"), "step"),
        commas(number("seconds")),
        commas(number("tokens")),
    );
    row(&named(text("agent"), text("label")), &side)
}

fn row(what: &str, side: &str) -> String {
    format!("  {what:<34}  {side}")
}

/// `explore "the label"`; a call may leave its only agent unnamed.
fn named(agent: &str, label: &str) -> String {
    format!("{agent} \"{label}\"").trim_start().to_owned()
}

/// The command of `job` as a person may see it: no secret, nothing hidden in it, cut.
fn command(job: &BackgroundJob) -> String {
    let hidden = hide_credentials(&job.command);
    cut(&crate::trace::redact_command(&hidden, &[]), MAX_COMMAND)
}

/// A model's text on one line, nothing hidden in it.
fn cut(text: &str, max: usize) -> String {
    let text = visible(text);
    if text.chars().count() <= max {
        return text;
    }
    text.chars().take(max - 1).chain(['…']).collect()
}

/// `started 0:41 ago`, `started 1:02:03 ago`.
fn ago(started: Instant) -> String {
    let seconds = started.elapsed().as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("started {minutes}:{seconds:02} ago"),
        _ => format!("started {hours}:{minutes:02}:{seconds:02} ago"),
    }
}
