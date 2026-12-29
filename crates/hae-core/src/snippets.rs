//! Prompt snippets (docs/design/ATTACH-STEER-IMAGES.md §8): what a snippet may be, the text a
//! `/<name>` sends, and the tool the agent proposes one with. The files are
//! [`hae_config::snippets`]'; `/snippet` is `commands/snippet.rs`.

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use hae_config::snippets::{self as store, MAX_DESCRIPTION, MAX_TEXT, Snippet, valid_name};
use hae_protocol::commands::{normalize, shadowed};
use hae_protocol::text::{SUSPICIOUS, default_ignorable, hide_credentials, hide_held};
use hae_protocol::{ToolDefinition, keys, visible};
use hae_tools::{PermissionAsk, Tool, ToolContext, ToolError, ToolOutput};
use serde_json::json;

use crate::commands::CommandCtx;

/// Why no snippet is saved unattended, in plan mode or by a subagent.
pub(crate) const PERSON_ONLY: &str = "A snippet is saved only with a person present.";

/// The command that wins over a snippet named `name`: a built-in, the person's or the project's.
pub(crate) fn hidden_by(ctx: &CommandCtx, name: &str) -> Option<String> {
    let command = || ctx.loaded.config.command.get(name).filter(|c| !c.snippet);
    (shadowed(&ctx.builtins, name).map(|d| d.name.to_owned()))
        .or_else(|| command().map(|_| name.to_owned()))
}

/// The message `/<name> <arguments>` sends when `name` is a snippet, read from its file now: one
/// saved, replaced or deleted in this chat counts at once.
pub(crate) fn message(ctx: &CommandCtx, name: &str, arguments: &str) -> Option<String> {
    let dir = ctx.loaded.user_dir.as_deref()?;
    if hidden_by(ctx, name).is_some() {
        return None;
    }
    let snippet = store::read(dir, name).ok().flatten()?;
    Some(crate::command::with_arguments(&snippet.text, arguments))
}

/// The snippet as it would be kept, or the sentence that says why it is not (§8.1, R7).
/// `description` empty: the text's first line.
pub(crate) fn checked(
    ctx: &CommandCtx,
    name: &str,
    description: &str,
    text: &str,
    by_model: bool,
) -> Result<Snippet, String> {
    if !valid_name(name) {
        return Err("Not saved: a snippet's name is small letters, digits and -, up to 32.".into());
    }
    let skill = |s: &hae_config::SkillInfo| s.user_invocable() && normalize(&s.name) == name;
    if hidden_by(ctx, name).is_some() || ctx.loaded.skills.iter().any(skill) {
        return Err(format!(
            "/{name} is already a command. Choose another name."
        ));
    }
    let text = store::tidy(text);
    if text.is_empty() {
        return Err("Write the prompt first.".into());
    }
    if text.len() > MAX_TEXT {
        return Err(format!(
            "Not saved: the text is {} bytes, and a snippet holds at most {MAX_TEXT}.",
            text.len()
        ));
    }
    // Before a line end in the description is folded away, as it was given.
    for (what, value) in [("text", text.as_str()), ("description", description)] {
        if let Some((c, near)) = unseen(value) {
            return Err(format!(
                "Not saved: the {what} holds an invisible character (U+{:04X}), here: {near}",
                c as u32
            ));
        }
    }
    let all = format!("{description}\n{text}");
    let lower = all.to_lowercase();
    if let Some(mark) = (SUSPICIOUS.iter()).find(|m| m.starts_with('<') && lower.contains(*m)) {
        return Err(format!(
            "Not saved: the text holds {mark}, a mark Haecceity itself puts in messages."
        ));
    }
    if let Some(key) = key_in(&all, &crate::commands::secrets_of(&ctx.loaded)) {
        return Err(format!(
            "Not saved: {key}, and a snippet's text goes to the model each time you use it."
        ));
    }
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.chars().count() > MAX_DESCRIPTION {
        return Err(format!(
            "Not saved: the description is over {MAX_DESCRIPTION} characters."
        ));
    }
    Ok(Snippet {
        name: name.to_owned(),
        description: match description.is_empty() {
            true => store::one_line(text.lines().next().unwrap_or_default()),
            false => description,
        },
        by_model,
        text,
    })
}

/// The first character of `text` nobody sees, and the text around it with it written out. The two
/// selectors an ordinary emoji ends with are let through.
fn unseen(text: &str) -> Option<(char, String)> {
    let hidden = |c: char| {
        default_ignorable(c) && !matches!(c, '\u{fe0e}' | '\u{fe0f}')
            || c.is_control() && !matches!(c, '\n' | '\t' | '\r')
    };
    let chars: Vec<char> = text.chars().collect();
    let at = chars.iter().position(|c| hidden(*c))?;
    let near: String = chars[at.saturating_sub(14)..(at + 12).min(chars.len())]
        .iter()
        .map(|c| if c.is_whitespace() { ' ' } else { *c })
        .collect();
    Some((chars[at], format!("…{}…", visible(&near))))
}

/// What in `text` is, or is shaped like, a key: `“nvapi-EXA…” looks like a key`.
// shortcut: word by word with `hide_credentials`' shapes, so `password: hunter2` passes, as
// "Key: what changed" must; upgrade if a real secret gets through.
fn key_in(text: &str, secrets: &[String]) -> Option<String> {
    if hide_held(text, secrets) != text {
        return Some("the text holds one of your keys".into());
    }
    let shaped = |w: &str| hide_credentials(w) != w;
    let separator = |c: char| c.is_whitespace() || "\"'`(),;<>[]{}|".contains(c);
    let found = if text.contains("PRIVATE KEY-----") {
        "-----BEGIN"
    } else {
        text.split(separator)
            .find(|word| match word.split_once('=') {
                _ if word.contains("://") => shaped(word),
                Some((_, value)) if value.len() >= 8 && !value.starts_with('$') && shaped(word) => {
                    true
                }
                _ => word.split([':', '=']).any(shaped),
            })?
    };
    let start: String = found.chars().take(9).collect();
    Some(format!("“{}…” looks like a key", visible(&start)))
}

/// The `snippet` tool of a chat. The engine asks for it only at the top level, outside plan mode,
/// where a person drives and the front end draws its ask whole (`[A8]`).
pub(crate) fn tool(commands: &Arc<Mutex<CommandCtx>>) -> Option<Arc<dyn Tool>> {
    crate::run::lock(commands).loaded.user_dir.as_ref()?;
    Some(Arc::new(SnippetTool(commands.clone())))
}

struct SnippetTool(Arc<Mutex<CommandCtx>>);

const DESCRIPTION: &str = "Propose a prompt snippet: a reusable prompt the person can send again as /<name>. The person sees the name, the description and the whole text and decides; nothing is saved without their yes. Use it when the person asks you to save a prompt, or once in a chat when they have sent nearly the same request several times. `text` is plain text; `$ARGUMENTS` stands for what they type after the name. A name that exists replaces that snippet: the person sees the old text and the new one.";

impl Tool for SnippetTool {
    fn name(&self) -> &str {
        keys::SNIPPET
    }

    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: keys::SNIPPET.to_owned(),
            description: DESCRIPTION.to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Small letters, digits and -, up to 32" },
                    "description": { "type": "string", "description": "What it does, in one line of at most 120 characters" },
                    "text": { "type": "string", "description": "The whole prompt, at most 8 KB" }
                },
                "required": ["name", "description", "text"]
            }),
        }
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let field = |k: &str| args[k].as_str().unwrap_or_default();
            let name = field("name").trim_start_matches('/');
            // Everything is refused here, before anybody is asked.
            let (dir, new, old) = {
                let c = crate::run::lock(&self.0);
                let dir = (c.loaded.user_dir.clone())
                    .ok_or_else(|| ToolError::Failed(PERSON_ONLY.into()))?;
                let new = checked(&c, name, field("description"), field("text"), true)
                    .map_err(ToolError::Failed)?;
                let old = store::read(&dir, name).map_err(|why| {
                    ToolError::Failed(format!(
                        "Not saved: snippets/{name}.md is there and is not a snippet ({why})."
                    ))
                })?;
                (dir, new, old)
            };
            let mut metadata = json!({
                "name": new.name,
                "description": new.description,
                "text": new.text,
                "because": format!(
                    "The agent wrote this. When you send it with /{name}, the agent follows it as \
                     if you had typed it."
                ),
            });
            if let Some(old) = &old {
                metadata["old_description"] = json!(old.description);
                metadata["old_text"] = json!(old.text);
            }
            let asked = ctx.permissions.ask(PermissionAsk {
                permission: keys::SNIPPET.into(),
                patterns: vec![new.name.clone()],
                always: Vec::new(),
                metadata,
            });
            let (saved, output) = match asked.await {
                Ok(()) => {
                    store::save(&dir, &new, old.as_ref())
                        .map_err(|why| ToolError::Failed(format!("Not saved: {why}.")))?;
                    (true, format!("Saved as /{name}."))
                }
                // A no to a snippet is an answer, not the end of the turn.
                Err(ToolError::Rejected { feedback }) => {
                    let said = feedback.map_or(String::new(), |f| format!(" They said: {f}"));
                    (false, format!("The person did not save it.{said}"))
                }
                Err(e) => return Err(e),
            };
            Ok(ToolOutput {
                title: format!("/{name}"),
                output,
                metadata: json!({ "snippet": name, "saved": saved, "replaced": saved && old.is_some() }),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_shapes_are_found_and_ordinary_prompts_pass() {
        for bad in [
            "call it with nvapi-EXAMPLE0not0a0key and say",
            "header Authorization:Bearer sk-EXAMPLE0not0a0key0",
            "PASSWORD=EXAMPLE-not-a-password",
            "see https://jane:EXAMPLE@host.test/x",
            "-----BEGIN PRIVATE KEY-----\nabc",
        ] {
            assert!(key_in(bad, &[]).is_some(), "{bad}");
        }
        for good in [
            "Key: what changed. Auth: check the login. Tokens: at most 500.",
            "Read @docs/design/notes/UID-W7.md and run cargo test --workspace",
            "Set API_KEY=$1 and session=new, then open https://host.test/a?b=c",
        ] {
            assert_eq!(key_in(good, &[]), None, "{good}");
        }
        let own = ["correct horse battery".to_owned()];
        assert!(key_in("it is correct horse battery", &own).is_some());
    }
}
