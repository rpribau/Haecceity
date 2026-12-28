//! `/context`: how full the model's context window is, as the status line counts it.

use hae_protocol::Usage;
use hae_protocol::commands::{Busy, CommandDef, Group};

use super::{Builtin, CommandCtx, Reply};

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
    Ok(
        Reply::plain(format!("context: {}", line(ctx))).with_data(serde_json::json!({
            "used": gauge.map(|g| g.0),
            "window": window,
            "percent": gauge.map(|g| g.1),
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
