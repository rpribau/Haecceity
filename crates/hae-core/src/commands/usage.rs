//! `/usage` (also `/cost`): tokens of the session and of the last step. No money: there is no
//! price table per provider yet.

use hae_protocol::Usage;
use hae_protocol::commands::{Busy, CommandDef, Group};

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
    })))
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
