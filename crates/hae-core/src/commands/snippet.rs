//! `/snippet`: the person's prompt snippets (docs/design/ATTACH-STEER-IMAGES.md §8.2). Its writing
//! forms (`save`, `delete`) are a person's acts. The options of `save` stand before the text, which
//! is everything after them; `--` ends them.

use std::path::Path;

use hae_config::snippets::{self as store, Snippet};
use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::text::visible_lines;
use hae_protocol::{Message, visible};
use serde_json::json;

use super::{Builtin, CommandCtx, Reply};
use crate::snippets::{checked, hidden_by};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "snippet",
        summary: "list, show, save or delete your prompt snippets",
        args: "[show <name> | save <name> [--replace] [--description <line>|\"<text>\"] [--] <text> | delete <name>] [--json]",
        takes_args: true,
        group: Group::Extensions,
        // The person's own files: nothing of a running turn reads them.
        busy: Busy::Now,
        hidden: true,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const USAGE: &str = "usage: /snippet [show <name> | save <name> [--replace] [--description <line>] <text> | delete <name>]";

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let dir = (ctx.loaded.user_dir.as_deref()).ok_or("no config folder to keep snippets in")?;
    let (verb, rest) = word(args);
    let named = || word(rest).0.trim_start_matches('/');
    match verb {
        "" | "--json" => Ok(list(ctx, dir)),
        "show" if !named().is_empty() => show(dir, named()),
        "save" if !named().is_empty() => save(ctx, dir, rest),
        "delete" if !named().is_empty() => match store::delete(dir, named())? {
            true => Ok(Reply::plain(format!("Deleted /{}.", named()))
                .with_data(json!({ "deleted": named() }))),
            false => Err(none(named())),
        },
        _ => Err(USAGE.into()),
    }
}

/// The first word of `text` and what follows it.
fn word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (word, rest.trim_start())
}

fn none(name: &str) -> String {
    format!("there is no snippet /{}", visible(name))
}

fn by(snippet: &Snippet) -> &'static str {
    if snippet.by_model { "model" } else { "person" }
}

fn list(ctx: &CommandCtx, dir: &Path) -> Reply {
    let mut warnings = Vec::new();
    let found = store::list(dir, &mut warnings);
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for s in &found {
        let hidden = hidden_by(ctx, &s.name);
        let mut row = json!({
            "name": s.name, "description": s.description, "made_by": by(s), "bytes": s.text.len(),
        });
        let who = if s.by_model { "by the agent" } else { "by you" };
        let mut line = format!("/{} · {} · {who}", s.name, visible(&s.description));
        if let Some(command) = hidden {
            line.push_str(&format!(
                " · hidden: /{command} is also a command, and the command wins"
            ));
            row["hidden_by"] = json!(command);
        }
        lines.push(line);
        rows.push(row);
    }
    if lines.is_empty() {
        lines.push(
            "No snippets yet. Save a prompt you send often and it is one word away: /its-name."
                .into(),
        );
    }
    lines.extend(warnings);
    lines.push(String::new());
    lines.push("/snippet show <name> · save <name> <text> · delete <name>".into());
    Reply::plain(lines.join("\n")).with_data(json!({ "snippets": rows }))
}

fn show(dir: &Path, name: &str) -> Result<Reply, String> {
    let s = store::read(dir, name)?.ok_or_else(|| none(name))?;
    let who = if s.by_model { "the agent" } else { "you" };
    Ok(Reply::plain(format!(
        "/{name} · {} · made by {who}\n\n{}",
        visible(&s.description),
        visible_lines(&s.text)
    ))
    .with_data(json!({
        "name": s.name, "description": s.description, "made_by": by(&s), "text": s.text,
    })))
}

/// `<name>` and the options in front of the text.
#[derive(Debug, Default, PartialEq)]
struct Save<'a> {
    name: &'a str,
    replace: bool,
    description: Option<String>,
    text: &'a str,
}

fn parse(args: &str) -> Result<Save<'_>, String> {
    let (name, mut rest) = word(args);
    let mut out = Save {
        name: name.trim_start_matches('/'),
        ..Save::default()
    };
    loop {
        let (option, after) = word(rest);
        match option {
            "--" => {
                out.text = after;
                return Ok(out);
            }
            "--json" => rest = after,
            "--replace" => (out.replace, rest) = (true, after),
            // A JSON string, or the rest of the line.
            "--description" if after.starts_with('"') => {
                let mut value = serde_json::Deserializer::from_str(after).into_iter::<String>();
                let text = value.next().and_then(Result::ok).ok_or(USAGE)?;
                (out.description, rest) = (Some(text), &after[value.byte_offset()..]);
            }
            "--description" => {
                let (line, below) = after.split_once('\n').unwrap_or((after, ""));
                (out.description, rest) = (Some(line.to_owned()), below);
            }
            _ => {
                out.text = rest;
                return Ok(out);
            }
        }
    }
}

fn save(ctx: &CommandCtx, dir: &Path, args: &str) -> Result<Reply, String> {
    let asked = parse(args)?;
    let name = asked.name;
    let refused = |why: String| Reply::plain(&why).with_data(json!({ "refused": why }));
    let old = match store::read(dir, name) {
        Ok(old) => old,
        Err(why) if store::valid_name(name) => {
            return Ok(refused(format!(
                "Not saved: snippets/{name}.md is there and is not a snippet ({why})."
            )));
        }
        // Said better below.
        Err(_) => None,
    };
    let last = asked.text.trim().is_empty();
    let text = match last {
        true => last_message(ctx)?,
        false => asked.text.to_owned(),
    };
    let description = (asked.description.as_deref())
        .or(old.as_ref().map(|o| o.description.as_str()))
        .unwrap_or_default();
    let new = match checked(ctx, name, description, &text, false) {
        Ok(new) => new,
        Err(why) => return Ok(refused(why)),
    };
    if old.is_some() && !asked.replace {
        let mut reply = refused(format!(
            "You already have /{name}. /snippet save {name} --replace <text> replaces it."
        ));
        reply.data["exists"] = json!(true);
        return Ok(reply);
    }
    if let Err(why) = store::save(dir, &new, old.as_ref()) {
        return Ok(refused(format!("Not saved: {why}.")));
    }
    let what = if last {
        "Saved your last message"
    } else {
        "Saved"
    };
    Ok(Reply::plain(format!("{what} as /{name}.")).with_data(json!({ "saved": name })))
}

/// The last message the person sent in this chat, as they typed it.
fn last_message(ctx: &CommandCtx) -> Result<String, String> {
    let session = super::saved_session(ctx)?;
    let last = crate::knowledge::turn_starts(&session).pop();
    match last.map(|i| &session.messages[i]) {
        Some(Message::User { content, .. }) => Ok(crate::knowledge::raw_prompt(content).to_owned()),
        _ => Err(super::NO_TURN_YET.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_stand_before_the_text_and_the_text_is_kept_whole() {
        let text = |args| parse(args).unwrap().text.to_owned();
        assert_eq!(text("a b --json\n  c"), "b --json\n  c");
        assert_eq!(text("a --json --replace b"), "b");
        assert_eq!(text("a -- --replace b"), "--replace b");
        let of = |args| {
            let s = parse(args).unwrap();
            (
                s.name.to_owned(),
                s.replace,
                s.description,
                s.text.to_owned(),
            )
        };
        let said = |d: &str| Some(d.to_owned());
        assert_eq!(
            of(r#"/a --description "x \"y\"" --replace go"#),
            ("a".into(), true, said("x \"y\""), "go".into())
        );
        assert_eq!(
            of("a --description Review it\ngo\nnow"),
            ("a".into(), false, said("Review it"), "go\nnow".into())
        );
        assert!(parse("a --description \"open").is_err());
    }
}
