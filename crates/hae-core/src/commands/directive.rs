//! `/directive new <title> | <body>`: a lead's directive (docs/design/KNOWLEDGE-CORE-2.md §8.3
//! step 1, §10.1): applies to this project's repository (`--team`: the whole team), `--important`
//! first in the block; written, signed, committed and pushed through the team repository.

use hae_protocol::commands::{CommandDef, Group};
use hae_team::directive::{BODY_MAX, NewDirective, Priority, TITLE_MAX};
use hae_team::{Role, Verb};

use super::team::core;
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "directive",
        summary: "a lead's directive to the team's agents: title, then body",
        args: "new [--team] [--important] <title> | <body>",
        group: Group::Context,
        takes_args: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /directive new [--team] [--important] <title> | <body> (or the body on the lines after the title)";

/// `new [--team] [--important] <title>` then the body after the first newline (the web form),
/// or, with no newline, after the first ` | ` (typed on one line). Flags count only before the
/// title, so a title or body may hold `--team`, `--important` or (after a newline) `|`.
fn parse(args: &str) -> Option<(bool, bool, &str, &str)> {
    let mut rest = args.trim_start().strip_prefix("new")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let (mut whole, mut important) = (false, false);
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        if let Some(r) = rest
            .strip_prefix("--team")
            .filter(|r| r.starts_with(char::is_whitespace))
        {
            (whole, rest) = (true, r);
        } else if let Some(r) = rest
            .strip_prefix("--important")
            .filter(|r| r.starts_with(char::is_whitespace))
        {
            (important, rest) = (true, r);
        } else {
            break;
        }
    }
    let (title, body) = rest.split_once('\n').or_else(|| rest.split_once(" | "))?;
    let (title, body) = (title.trim(), body.trim());
    (!title.is_empty() && !body.is_empty()).then_some((whole, important, title, body))
}

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let team = core(ctx)?;
    let (whole, important, title, body) = parse(args).ok_or(USAGE)?;
    if title.is_empty() || body.is_empty() {
        return Err(USAGE.into());
    }
    if title.chars().count() > TITLE_MAX || body.chars().count() > BODY_MAX {
        return Err(format!(
            "a directive's title is at most {TITLE_MAX} characters and its body {BODY_MAX}"
        ));
    }
    if team.role() != Role::Lead {
        return Err("only a lead writes directives".into());
    }
    let applies_to = match team.repository().filter(|r| !r.starts_with("repo:local/")) {
        Some(repo) if !whole => vec![repo],
        _ => vec!["team".to_owned()],
    };
    let directive = NewDirective {
        title: title.to_owned(),
        body: body.to_owned(),
        applies_to: applies_to.clone(),
        priority: if important {
            Priority::Important
        } else {
            Priority::Normal
        },
        valid_from: None,
        valid_to: None,
        supersedes: None,
    };
    let done = team.run_verb(&Verb::Directive(directive))?;
    Ok(Reply::plain(format!(
        "directive for {}: {done}",
        applies_to.join(", ")
    )))
}
