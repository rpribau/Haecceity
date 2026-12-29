//! A server's prompt as `/server:prompt` (docs/design/V0.3.2-PART-B.md §5.2): the server's text is
//! shown to the person each time and sent as their message only when they press Send. The stored
//! message is the typed line and, under it, the text in blocks that name the server, so it needs the
//! server for nothing afterwards ([`hae_protocol::text::server_prompt`]). It grants nothing.

use std::sync::{Arc, Mutex};

use hae_mcp::McpManager;
use hae_mcp::prompts::PromptPart;
use hae_protocol::commands::normalize;
use hae_protocol::text::{SERVER_PROMPT, for_model, inside_block};
use hae_protocol::{AgentEvent, McpPrompt, McpPromptArg, TurnEnd, keys, visible};
use hae_tools::{PermissionAsk, PermissionGate, ToolError};
use tokio_util::sync::CancellationToken;

use crate::commands::CommandCtx;
use crate::run::lock;

/// The most of a prompt's text that is sent, its blocks included.
const MAX_BYTES: usize = 50 * 1024;

/// What running one may use of the chat.
pub(crate) struct Chat<'a> {
    pub(crate) mcp: &'a Mutex<Vec<McpManager>>,
    /// `config_write` says whether a person drives the engine; `None` in a subagent.
    pub(crate) commands: Option<&'a Arc<Mutex<CommandCtx>>>,
    /// The ask that shows the text before it is sent.
    pub(crate) gate: Arc<dyn PermissionGate>,
    /// Cut by Esc and by a steer.
    pub(crate) cancel: &'a CancellationToken,
}

/// What became of a `/server:prompt`.
pub(crate) enum Outcome {
    /// The person pressed Send: the message, in its blocks.
    Send(String),
    /// Said as a turn that did not start.
    Refused(String, TurnEnd),
    /// Cancelled at the ask: nothing is sent and no turn starts.
    Cancelled,
}

/// `/<name> <arguments>` when a connected server offers it. Asked last, after the built-ins, the
/// command files and the skills (`[B3]`). `None`: no server's prompt has that name.
pub(crate) async fn resolve(chat: Chat<'_>, name: &str, arguments: &str) -> Option<Outcome> {
    let (server, prompt) = name.split_once(':')?;
    let prompt = (lock(chat.mcp).iter()).find_map(|m| m.prompt(server, prompt))?;
    let failed = |message: String| {
        let end = TurnEnd::Failed {
            message: message.clone(),
        };
        Some(Outcome::Refused(message, end))
    };
    let person = std::env::var_os(hae_protocol::UNDER_SESSION).is_none()
        && (chat.commands).is_some_and(|c| lock(c).config_write);
    if !person {
        return failed(format!(
            "/{name} sends a server's text as your message, so only you can run it"
        ));
    }
    if chat.commands.is_some_and(|c| taken(&lock(c), name)) {
        return None;
    }
    let values = match fill(&prompt.offer.args, arguments) {
        Ok(values) => values,
        Err(missing) => return failed(format!("/{name} needs: {}", missing.join(", "))),
    };
    let parts = tokio::select! {
        _ = chat.cancel.cancelled() => return Some(Outcome::Cancelled),
        parts = prompt.get(&values) => parts,
    };
    let text = match parts {
        Ok(parts) => blocks(server, &prompt.offer.name, &parts),
        Err(why) => {
            return failed(format!(
                "the server \"{server}\" did not give the text of /{name}: {why}. Nothing was sent"
            ));
        }
    };
    let Some(text) = text else {
        return failed(format!(
            "the server \"{server}\" gave no text for /{name}. Nothing was sent"
        ));
    };
    let typed = format!("/{name} {arguments}").trim_end().to_owned();
    let asked = chat.gate.ask(PermissionAsk {
        permission: keys::SERVER_PROMPT.into(),
        patterns: vec![name.to_owned()],
        always: Vec::new(),
        metadata: serde_json::json!({
            "server": server, "prompt": prompt.offer.name, "typed": typed, "text": text,
        }),
    });
    let asked = tokio::select! {
        _ = chat.cancel.cancelled() => return Some(Outcome::Cancelled),
        asked = asked => asked,
    };
    Some(match asked {
        Ok(()) => Outcome::Send(format!("{typed}\n\n{text}")),
        Err(ToolError::Rejected { .. } | ToolError::Cancelled) => Outcome::Cancelled,
        Err(e) => Outcome::Refused(format!("/{name}: {e}"), TurnEnd::PermissionRejected),
    })
}

/// A command of the person or the project, a built-in or a skill has the name, or one that reads
/// like it (another case, `_` for `-`): a server's prompt never stands beside it.
fn taken(ctx: &CommandCtx, name: &str) -> bool {
    let name = normalize(name);
    let loaded = &ctx.loaded;
    (ctx.builtins.iter().map(|d| d.name))
        .chain(loaded.config.command.keys().map(String::as_str))
        .chain(loaded.skills.iter().map(|s| s.name.as_str()))
        .chain((loaded.installed_skills.iter()).map(|i| i.skill.name.as_str()))
        .any(|n| normalize(n) == name)
}

/// The prompts of `server` a person can run now, and `(name, why)` of those left out.
pub(crate) fn offered(
    ctx: &CommandCtx,
    manager: &McpManager,
    server: &str,
) -> (Vec<McpPrompt>, Vec<(String, &'static str)>) {
    let mut left_out = manager.prompts_left_out(server);
    let mut prompts = manager.prompts(server);
    prompts.retain(|p| {
        let name = format!("{server}:{}", p.name);
        let taken = taken(ctx, &name);
        if taken {
            left_out.push((
                format!("/{name}"),
                "a command or a skill of yours has this name",
            ));
        }
        !taken
    });
    (prompts, left_out)
}

/// The `McpOffers` to send after a status of `server`: a new list, or an empty one for a server that
/// no longer runs. A server whose list changed says its status again.
pub(crate) fn offers(
    mcp: &Mutex<Vec<McpManager>>,
    commands: Option<&Arc<Mutex<CommandCtx>>>,
    server: &str,
) -> Option<AgentEvent> {
    // The context first: `/mcp` holds it while it looks at the managers.
    let ctx = lock(commands?);
    let managers = lock(mcp);
    let manager = managers.iter().find(|m| m.has(server))?;
    let (prompts, _) = offered(&ctx, manager, server);
    let resources = manager.resource_count(server);
    let something = !prompts.is_empty() || resources > 0;
    (manager.announce(server, something)).then(|| AgentEvent::McpOffers {
        server: server.to_owned(),
        prompts,
        resources,
    })
}

/// One value per argument of `args` from the typed `line`: a word `name=value` of a declared argument
/// sets it, the rest fills the others in order, the last one with what is left of the line. `Err`: the
/// required ones that have none.
fn fill(args: &[McpPromptArg], line: &str) -> Result<Vec<Option<String>>, Vec<String>> {
    let mut values: Vec<Option<String>> = vec![None; args.len()];
    let mut rest = String::new();
    for piece in line.split_inclusive(char::is_whitespace) {
        let named = (piece.trim_end().split_once('='))
            .and_then(|(name, value)| Some((args.iter().position(|a| a.name == name)?, value)))
            .filter(|(i, _)| values[*i].is_none());
        match named {
            Some((i, value)) => values[i] = Some(value.to_owned()),
            None => rest.push_str(piece),
        }
    }
    let mut rest = rest.trim();
    let free: Vec<usize> = (0..args.len()).filter(|i| values[*i].is_none()).collect();
    for (n, i) in free.iter().enumerate() {
        let (value, more) = match rest.split_once(char::is_whitespace) {
            Some((value, more)) if n + 1 < free.len() => (value, more.trim_start()),
            _ => (rest, ""),
        };
        values[*i] = Some(value.to_owned());
        rest = more;
    }
    let values: Vec<Option<String>> = (values.into_iter())
        .map(|v| v.filter(|v| !v.is_empty()))
        .collect();
    let missing: Vec<String> = (args.iter().zip(&values))
        .filter(|(a, v)| a.required && v.is_none())
        .map(|(a, _)| visible(&a.name))
        .collect();
    if missing.is_empty() {
        Ok(values)
    } else {
        Err(missing)
    }
}

/// The server's messages as the model gets them and the person sees them: each in a block that names
/// the server and the role, escaped so that no text ends its block, at most [`MAX_BYTES`] together and
/// the cut said. `None` when there is nothing in them.
fn blocks(server: &str, prompt: &str, parts: &[PromptPart]) -> Option<String> {
    const CUT: &str = "\n[cut by hae: the server's text is over 50 KB]";
    const END: &str = "\n</mcp_prompt>";
    if parts.iter().all(|p| p.text.trim().is_empty()) {
        return None;
    }
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        let role = if part.assistant { "assistant" } else { "user" };
        let sep = if out.is_empty() { "" } else { "\n" };
        let open = format!("{sep}{SERVER_PROMPT}{server}\" name=\"{prompt}\" role=\"{role}\">\n");
        // Every block leaves room for the word that something was cut.
        let room = MAX_BYTES.saturating_sub(out.len() + open.len() + CUT.len() + END.len());
        if room == 0 {
            break;
        }
        // Only what can be sent is escaped, so a huge text costs no more than a long one.
        let head: String = part.text.chars().take(MAX_BYTES).collect();
        let mut text = inside_block(&for_model(&head, MAX_BYTES));
        let cut = text.len() > room || head.len() < part.text.len();
        if text.len() > room {
            let end = (0..=room).rev().find(|i| text.is_char_boundary(*i));
            text.truncate(end.unwrap_or(0));
        }
        out.push_str(&open);
        out.push_str(&text);
        // The next block may not fit at all: this one then says it.
        let last = i + 1 == parts.len();
        // (16: a longer role and the line between two blocks)
        let next = out.len() + END.len() + open.len() + 16 + CUT.len() + END.len();
        let full = !last && next >= MAX_BYTES;
        if cut || full {
            out.push_str(CUT);
        }
        out.push_str(END);
        if cut || full {
            break;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(names: &[(&str, bool)]) -> Vec<McpPromptArg> {
        (names.iter())
            .map(|(name, required)| McpPromptArg {
                name: (*name).into(),
                required: *required,
            })
            .collect()
    }

    #[test]
    fn a_line_fills_the_arguments() {
        let two = args(&[("issue", true), ("note", false)]);
        let filled = |line: &str| {
            fill(&two, line).map(|v| {
                v.into_iter()
                    .map(Option::unwrap_or_default)
                    .collect::<Vec<_>>()
                    .join("|")
            })
        };
        assert_eq!(filled("ABC-12").unwrap(), "ABC-12|");
        assert_eq!(
            filled("ABC-12 look  at\nthis").unwrap(),
            "ABC-12|look  at\nthis"
        );
        assert_eq!(filled("note=short ABC-12 now").unwrap(), "ABC-12 now|short");
        assert_eq!(
            filled("ABC-12 a=b").unwrap(),
            "ABC-12|a=b",
            "no such argument"
        );
        assert_eq!(filled("").unwrap_err(), ["issue"]);
        assert_eq!(filled("issue= note=x").unwrap_err(), ["issue"]);
        assert_eq!(fill(&[], "anything").unwrap(), []);
    }

    #[test]
    fn a_long_text_is_cut_and_says_so() {
        let part = |text: &str| PromptPart {
            assistant: false,
            text: text.into(),
        };
        for parts in [
            vec![part(&"é".repeat(MAX_BYTES * 2))],
            vec![part(&"<file ".repeat(MAX_BYTES / 6)), part("more")],
            vec![part("x"); 5_000],
        ] {
            let text = blocks("fx", "large", &parts).unwrap();
            assert!(text.len() <= MAX_BYTES, "{}", text.len());
            assert!(
                text.contains("[cut by hae:"),
                "{}",
                &text[text.len() - 200..]
            );
            assert!(text.ends_with("\n</mcp_prompt>"));
        }
        assert!(blocks("fx", "none", &[part(" \n")]).is_none());
    }
}
