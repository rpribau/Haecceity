//! `/usage` (also `/cost`): tokens of the session and of the last step. No money: there is no
//! price table per provider yet.

use hae_protocol::commands::{Busy, CommandDef, Group};
use hae_protocol::text::visible;
use hae_protocol::{Message, Usage};

use super::{Builtin, CommandCtx, Reply, saved_session};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "usage",
        aliases: &["cost"],
        summary: "show the tokens used (also /cost)",
        group: Group::Usage,
        busy: Busy::Now,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

const NO_COST: &str = "cost not available (no price table for the provider yet)";

fn run(ctx: &CommandCtx, _: &str) -> Result<Reply, String> {
    // The saved session holds the total (with subagents and earlier runs of a resumed session);
    // it is saved after every step, so it can lag a step that is still running.
    let session = match saved_session(ctx) {
        // The plan limits below are the account's: shown before the first turn too.
        Err(e) if e == super::NO_TURN_YET => Default::default(),
        other => other?,
    };
    let mut text = format!(
        "session: {}\nlast step: {}\ncontext: {}\n{NO_COST}",
        tokens(&session.total_usage),
        tokens(&session.last_usage),
        super::context::line(ctx)
    );
    let subagents = subagents(&session.messages);
    if let Some(lines) = &subagents.0 {
        text.push('\n');
        text.push_str(lines);
    }
    // CS1: the Claude plan limits, asked of Claude Code itself (`get_usage`, no Messages request).
    let c = &ctx.loaded.config;
    if c.parse_model_ref(&super::config::model(ctx)).0 == hae_config::CLAUDE_SUBSCRIPTION
        && let Some(config) = c.provider_config(hae_config::CLAUDE_SUBSCRIPTION)
    {
        text.push_str("\nClaude plan limits:");
        let env = hae_config::legacy::process_env();
        let lines = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            runtime.block_on(hae_provider::ClaudeCodeProvider::new(&config, &env, &[]).usage())
        })
        .join()
        .unwrap_or_else(|_| Err("the usage probe failed".to_owned()));
        match lines {
            Ok(lines) => lines
                .iter()
                .for_each(|l| text.push_str(&format!("\n  {l}"))),
            Err(reason) => text.push_str(&format!("\n  Unavailable: {reason}")),
        }
    }
    Ok(Reply::plain(text).with_data(serde_json::json!({
        "session": session.total_usage,
        "last_step": session.last_usage,
        "cost": null,
        "subagents": subagents.1,
    })))
}

/// Children shown by name (§8.5).
const LAST_CHILDREN: usize = 5;

/// The subagents that worked for a chat: how many runs, their tokens, and the last of them.
pub(super) struct Ran {
    pub(super) runs: usize,
    pub(super) tokens: u64,
    /// Oldest first, for a reply's data: `agent`, `label`, `status`, `steps`, `seconds`, `tokens`.
    pub(super) last: Vec<serde_json::Value>,
}

/// The last `keep` children of every tool message's `metadata.children` (written cleaned by the
/// `task` tool; cleaned again here, since a session file can be edited). `None` without a child.
pub(super) fn ran(messages: &[Message], keep: usize) -> Option<Ran> {
    let children: Vec<&serde_json::Value> = messages
        .iter()
        .filter_map(|m| match m {
            Message::Tool { metadata, .. } => metadata["children"].as_array(),
            _ => None,
        })
        .flatten()
        .collect();
    let used = |c: &serde_json::Value| {
        let tokens = |key: &str| c["usage"][key].as_u64().unwrap_or(0);
        tokens("prompt_tokens").saturating_add(tokens("completion_tokens"))
    };
    let shown = |c: &serde_json::Value, key: &str| {
        let text = c[key].as_str().unwrap_or_default();
        visible(text).chars().take(60).collect::<String>()
    };
    let runs = children.len();
    let last = (children[runs.saturating_sub(keep)..].iter())
        .map(|c| {
            serde_json::json!({
                "agent": shown(c, "agent"),
                "label": shown(c, "label"),
                "status": shown(c, "status"),
                "tokens": used(c),
                "steps": c["steps"].as_u64().unwrap_or(0),
                "seconds": c["seconds"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    (runs > 0).then(|| Ran {
        runs,
        tokens: (children.iter()).fold(0, |sum, c| sum.saturating_add(used(c))),
        last,
    })
}

/// `1 step`, `2 steps`.
pub(super) fn counted(n: u64, one: &str) -> String {
    format!("{} {one}{}", commas(n), if n == 1 { "" } else { "s" })
}

/// SUBAGENTS SA2 (§8.5): the children's lines and the reply's `subagents` data. `(None, null)`
/// when the session ran no child.
fn subagents(messages: &[Message]) -> (Option<String>, serde_json::Value) {
    let Some(Ran { runs, tokens, last }) = ran(messages, LAST_CHILDREN) else {
        return (None, serde_json::Value::Null);
    };
    let mut text = format!(
        "subagents: {} tokens in {} (included above)",
        commas(tokens),
        counted(runs as u64, "run")
    );
    for c in &last {
        let number = |key: &str| c[key].as_u64().unwrap_or(0);
        text.push_str(&format!(
            "\n  {} \"{}\": {} tokens, {}, {} s",
            c["agent"].as_str().unwrap_or_default(),
            c["label"].as_str().unwrap_or_default(),
            commas(number("tokens")),
            counted(number("steps"), "step"),
            number("seconds"),
        ));
    }
    let data = serde_json::json!({ "tokens": tokens, "runs": runs, "last": last });
    (Some(text), data)
}

/// `31200` → `31,200`.
pub(super) fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn tokens(u: &Usage) -> String {
    format!(
        "{} in, {} out ({} reasoning), {} total",
        u.prompt_tokens, u.completion_tokens, u.reasoning_tokens, u.total_tokens
    )
}

#[cfg(test)]
mod tests {
    use hae_protocol::Usage;

    use super::super::test_support::{ctx, reply};
    use crate::session::{Session, SessionStore};

    #[test]
    fn subagent_tokens_are_grouped_by_thousands() {
        assert_eq!(super::commas(31_200), "31,200");
        assert_eq!(super::commas(1_234_567), "1,234,567");
        assert_eq!(super::commas(999), "999");
    }

    #[test]
    fn totals_from_the_saved_session_and_no_money() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore {
            dir: dir.path().into(),
        };
        let mut session = Session {
            id: "ses_1".into(),
            ..Session::default()
        };
        session.total_usage = Usage {
            prompt_tokens: 100,
            completion_tokens: 20,
            reasoning_tokens: 5,
            total_tokens: 120,
            cached_tokens: 0,
        };
        store.save(&session).unwrap();
        let mut ctx = ctx();
        assert!(reply(&ctx, "/usage").1, "no store: an error");
        ctx.store = Some(store);
        ctx.live.session_id = session.id.clone();
        let (text, error) = reply(&ctx, "/cost");
        assert!(!error);
        ctx.live.session_id = "ses_new".into();
        let (new, error) = reply(&ctx, "/usage");
        assert!(!error, "T99-005: a chat with no turn yet: {new}");
        assert!(new.starts_with("session: 0 in, 0 out"), "{new}");
        assert_eq!(
            text,
            "session: 100 in, 20 out (5 reasoning), 120 total\n\
             last step: 0 in, 0 out (0 reasoning), 0 total\n\
             context: no model step yet\n\
             cost not available (no price table for the provider yet)"
        );
    }
}
