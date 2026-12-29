//! `/context`: how full the model's context window is, as the status line counts it, and an
//! estimate of what fills it, part by part.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::text::{hide_credentials, without_knowledge};
use hae_protocol::{Message, ToolDefinition, Usage, visible};
use hae_provider::ChatRequest;
use serde::Serialize;

use super::usage::commas;
use super::{Builtin, CommandCtx, Reply};
use crate::compaction::{IMAGE_TOKENS, estimate_tokens};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "context",
        summary: "show how full the context window is",
        group: Group::Context,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// Where the window of the last request went (docs/design/V0.3.2-PART-B.md §3.1): estimates, for
/// `/context` and its `data`. Never the content of anything.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(crate) struct Parts {
    /// Those with something in them, in the order of [`LABELS`].
    parts: Vec<Part>,
    /// The largest tool results, the largest first.
    largest: Vec<Large>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Part {
    id: &'static str,
    tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
}

/// A tool result: the tool, and the first line of the call's main argument.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Large {
    tool: String,
    arg: String,
    tokens: u64,
}

/// Every part's id and name; `memory`, `map` and `mcp_tools` are inside the part before them.
const LABELS: &[(&str, &str)] = &[
    ("system", "system prompt"),
    ("memory", "  of it: memory"),
    ("map", "  of it: knowledge map"),
    ("tools", "tools"),
    ("mcp_tools", "  of it: MCP"),
    ("user", "your messages"),
    ("attached", "attached"),
    ("assistant", "answers and thinking"),
    ("tool_results", "tool results"),
    ("pictures", "pictures"),
];

/// How many of the largest tool results are named, and the characters of an argument shown.
const LARGEST: usize = 3;
const MAX_ARG: usize = 60;

/// The request the engine just built, and the parts of its system prompt it holds apart.
pub(crate) struct Built<'a> {
    pub(crate) request: &'a ChatRequest,
    /// The names of its tools that are an MCP server's.
    pub(crate) mcp_tools: &'a HashSet<String>,
    /// Both are inside the system message.
    pub(crate) memory: &'a str,
    pub(crate) map: &'a str,
    /// The model reads images, so the pictures are sent.
    pub(crate) images: bool,
}

/// Called at the end of every `build_request` of the chat (never a subagent's): stores in
/// `Live.parts` where the window goes.
pub(crate) fn parts(ctx: &Mutex<CommandCtx>, built: &Built<'_>) {
    let parts = count(built);
    crate::run::lock(ctx).live.parts = Some(parts);
}

fn count(built: &Built<'_>) -> Parts {
    let (mut system, mut user, mut attached, mut assistant, mut results) = (0, 0, 0, 0, 0);
    let mut pictures = 0;
    let mut calls = HashMap::new();
    let mut largest: Vec<(u64, &str)> = Vec::new();
    for message in &built.request.messages {
        match message {
            Message::System { content } => system += estimate_tokens(content),
            Message::User {
                content,
                attachments,
                ..
            } => {
                // What the engine put after the person's words: the attached files, the lookup.
                let (typed, rest) = content.split_at(without_knowledge(content).len());
                user += estimate_tokens(typed);
                attached += estimate_tokens(rest);
                pictures += (attachments.iter().filter_map(|a| a.picture.as_ref()))
                    .filter(|p| p.data.is_some())
                    .count();
            }
            Message::Assistant {
                content,
                reasoning,
                tool_calls,
            } => {
                for text in [content, reasoning].into_iter().flatten() {
                    assistant += estimate_tokens(text);
                }
                for call in tool_calls {
                    assistant += estimate_tokens(&call.name) + estimate_tokens(&call.arguments);
                    calls.insert(call.id.as_str(), call);
                }
            }
            Message::Tool {
                tool_call_id,
                content,
                metadata,
                ..
            } => {
                let tokens = estimate_tokens(content);
                results += tokens;
                largest.push((tokens, tool_call_id));
                pictures += usize::from(metadata["image"]["data"].is_string());
            }
        }
    }
    let size = |t: &ToolDefinition| {
        estimate_tokens(&t.name)
            + estimate_tokens(&t.description)
            + estimate_tokens(&t.parameters.to_string())
    };
    let tools = &built.request.tools;
    let mcp = || tools.iter().filter(|t| built.mcp_tools.contains(&t.name));
    let pictures = if built.images { pictures } else { 0 };
    let part = |id, tokens, count| Part { id, tokens, count };
    let mut parts = vec![
        part("system", system, None),
        part("memory", estimate_tokens(built.memory), None),
        part("map", estimate_tokens(built.map), None),
        part("tools", tools.iter().map(size).sum(), Some(tools.len())),
        part("mcp_tools", mcp().map(size).sum(), Some(mcp().count())),
        part("user", user, None),
        part("attached", attached, None),
        part("assistant", assistant, None),
        part("tool_results", results, None),
        part("pictures", pictures as u64 * IMAGE_TOKENS, Some(pictures)),
    ];
    parts.retain(|p| p.tokens > 0);
    largest.sort_by_key(|(tokens, _)| std::cmp::Reverse(*tokens));
    let largest = (largest.into_iter().filter(|(tokens, _)| *tokens > 0))
        .filter_map(|(tokens, id)| {
            let call = calls.get(id)?;
            Some(Large {
                tool: shown(&call.name),
                arg: shown(&main_argument(&call.arguments)),
                tokens,
            })
        })
        .take(LARGEST)
        .collect();
    Parts { parts, largest }
}

/// The argument that says what a call was about; empty for a call with none of the known names.
fn main_argument(arguments: &str) -> String {
    let args: serde_json::Value = serde_json::from_str(arguments).unwrap_or_default();
    let found = [
        "command", "filePath", "pattern", "path", "url", "query", "name",
    ]
    .iter()
    .find_map(|key| Some((*key, args[*key].as_str()?)));
    match found {
        // These can carry a key; the others are names in the project.
        Some(("command" | "url" | "query", text)) => hide_credentials(text),
        Some((_, text)) => text.to_owned(),
        None => String::new(),
    }
}

/// The first line of a model's or a server's text, nothing hidden in it, cut.
fn shown(text: &str) -> String {
    let line = visible(text.trim().lines().next().unwrap_or_default());
    if line.chars().count() <= MAX_ARG {
        return line;
    }
    line.chars().take(MAX_ARG - 1).chain(['…']).collect()
}

impl Parts {
    fn text(&self) -> String {
        let mut text = "\nby part (estimated: characters / 4, so the parts do not add up to the \
                        line above):"
            .to_owned();
        for part in &self.parts {
            let label = LABELS.iter().find(|(id, _)| *id == part.id);
            let label = label.map_or(part.id, |(_, label)| label);
            let label = match part.count {
                Some(n) => format!("{label} ({n})"),
                None => label.to_owned(),
            };
            text.push_str(&format!("\n  {label:<24}{:>9}", commas(part.tokens)));
        }
        let largest: Vec<String> = (self.largest.iter())
            .map(|l| {
                let space = if l.arg.is_empty() { "" } else { " " };
                format!("{}{space}{} {}", l.tool, l.arg, commas(l.tokens))
            })
            .collect();
        if !largest.is_empty() {
            text.push_str(&format!("\nlargest tool results: {}", largest.join(" · ")));
        }
        text
    }
}

/// `(tokens used, percent of window)` of the last step: the TUI status line's numbers
/// (`hae-tui` `render.rs`). `None` before the first step.
pub(super) fn gauge(usage: &Usage, window: u64) -> Option<(u64, u64)> {
    let used = if usage.total_tokens > 0 {
        usage.total_tokens
    } else {
        usage.prompt_tokens + usage.completion_tokens
    };
    (window > 0 && used > 0).then(|| (used, used * 100 / window))
}

/// `12345 / 262144 tokens (4%)`, or that no step reported usage yet, with the window.
pub(super) fn line(ctx: &CommandCtx) -> String {
    let window = ctx.live.context_window;
    match gauge(&ctx.live.usage, window) {
        Some((used, pct)) => format!("{used} / {window} tokens ({pct}%)"),
        None if window > 0 => format!("no model step yet (window {window} tokens)"),
        None => "no model step yet".to_owned(),
    }
}

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    let window = ctx.live.context_window;
    let gauge = gauge(&ctx.live.usage, window);
    let parts = ctx.live.parts.as_ref();
    let by_part = parts.map(Parts::text).unwrap_or_default();
    Ok(
        Reply::plain(format!("context: {}{by_part}", line(ctx))).with_data(serde_json::json!({
            "used": gauge.map(|g| g.0),
            "window": window,
            "percent": gauge.map(|g| g.1),
            "parts": parts.map_or(&[][..], |p| &p.parts),
            "largest": parts.map_or(&[][..], |p| &p.largest),
        })),
    )
}

#[cfg(test)]
mod tests {
    use hae_protocol::Usage;

    use super::super::test_support::{ctx, reply};

    #[test]
    fn the_gauge_is_the_status_line_number() {
        let mut ctx = ctx();
        assert_eq!(
            reply(&ctx, "/context"),
            ("context: no model step yet".to_owned(), false)
        );
        ctx.live.context_window = 1000;
        ctx.live.usage = Usage {
            prompt_tokens: 200,
            completion_tokens: 50,
            reasoning_tokens: 0,
            total_tokens: 250,
            cached_tokens: 0,
        };
        assert_eq!(
            reply(&ctx, "/context"),
            ("context: 250 / 1000 tokens (25%)".to_owned(), false)
        );
    }
}
