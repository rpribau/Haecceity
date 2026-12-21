//! `/effort [off|low|medium|high|xhigh|max]`: show or set the thinking level (`Op::SetModel`).
//! The levels come from the model's profile (PV3): `low` (1024) and `medium` (4096) where the
//! profile has them (`ModelProfile::level_budgets`: Nemotron's verified budgets, both for the
//! effort kinds), `xhigh` and `max` on the Claude Code routes that take them (UIB1), `off` and
//! `high` for every model that thinks.

use hae_protocol::Op;
use hae_protocol::commands::{CommandDef, Group};

use hae_provider::profile::{LOW, MAX, MEDIUM, XHIGH, level_word};

use super::mode::INTERACTIVE;
use super::{Builtin, CommandCtx, Reply};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "effort",
        summary: "show or set the thinking level",
        group: Group::Model,
        args: "[off|low|medium|high|xhigh|max]",
        takes_args: true,
        surfaces: INTERACTIVE,
        ..CommandDef::DEFAULT
    },
    run: Some(run),
};

/// `(word, thinking, budget)`; `high` is thinking with no budget.
const LEVELS: [(&str, bool, Option<u32>); 6] = [
    ("off", false, None),
    ("low", true, Some(LOW)),
    ("medium", true, Some(MEDIUM)),
    ("high", true, None),
    ("xhigh", true, Some(XHIGH)),
    ("max", true, Some(MAX)),
];

fn run(ctx: &CommandCtx, args: &str) -> Result<Reply, String> {
    let model = ctx.live.model.as_str();
    let config = &ctx.loaded.config;
    let (provider, id) = config.parse_model_ref(model);
    let overrides = config.models.get(model).or_else(|| config.models.get(&id));
    // Discovery never changes levels, so the profile without it is the engine's for this.
    let profile = hae_provider::profile::resolve(&provider, &id, None, overrides);
    if !profile.thinks() {
        return Err(format!("{model} has no thinking levels"));
    }
    let budgets = profile.level_budgets();
    let verified = |b: Option<u32>| b.is_none_or(|b| budgets.contains(&b));
    let levels: Vec<&str> = LEVELS
        .iter()
        .filter(|(_, _, b)| verified(*b))
        .map(|(w, _, _)| *w)
        .collect();
    if args.is_empty() {
        let current = level_word(ctx.live.thinking, ctx.live.reasoning_budget);
        return Ok(Reply::plain(format!(
            "effort: {current} ({model})\nlevels: {}\nchange it with /effort <level>",
            levels.join(", ")
        ))
        .with_data(serde_json::json!({ "effort": current, "levels": levels })));
    }
    let wanted = args.to_lowercase();
    let Some(&(word, thinking, budget)) = LEVELS.iter().find(|(w, _, _)| *w == wanted) else {
        return Err(format!(
            "unknown level {args}; levels: {}",
            levels.join(", ")
        ));
    };
    if !verified(budget) {
        return Err(format!(
            "/effort {word}: the reasoning budget {} is not verified for {model}; levels: {}",
            budget.unwrap_or_default(),
            levels.join(", ")
        ));
    }
    // `off` keeps the session's budget, as the picker does.
    let budget = if thinking {
        budget
    } else {
        ctx.live.reasoning_budget
    };
    Ok(Reply::plain(format!("effort: {word} ({model})"))
        .with_data(serde_json::json!({ "effort": word }))
        .then(Op::SetModel {
            model: model.to_owned(),
            thinking: Some(thinking),
            reasoning_budget: budget,
        }))
}

#[cfg(test)]
mod tests {
    use hae_protocol::Op;

    use super::super::test_support::{ctx, full, reply};

    const ULTRA: &str = "nvidia/nemotron-3-ultra-550b-a55b";
    const BOLT: &str = "nvidia/nemotron-3.5-bolt-e4b";

    #[test]
    fn shows_the_current_level_and_the_verified_levels() {
        let mut ctx = ctx();
        ctx.live.model = ULTRA.into();
        ctx.live.thinking = true;
        ctx.live.reasoning_budget = Some(4096);
        assert_eq!(
            reply(&ctx, "/effort"),
            (
                format!(
                    "effort: medium ({ULTRA})\nlevels: off, low, medium, high\nchange it with /effort <level>"
                ),
                false
            )
        );
    }

    #[test]
    fn maps_to_set_model() {
        let mut ctx = ctx();
        ctx.live.model = ULTRA.into();
        ctx.live.reasoning_budget = Some(1024);
        let (_, error, ops) = full(&ctx, "/effort LOW");
        assert!(!error);
        let set = |thinking, reasoning_budget| Op::SetModel {
            model: ULTRA.into(),
            thinking: Some(thinking),
            reasoning_budget,
        };
        assert_eq!(ops, [set(true, Some(1024))]);
        assert_eq!(full(&ctx, "/effort high").2, [set(true, None)]);
        // off keeps the budget for later
        assert_eq!(full(&ctx, "/effort off").2, [set(false, Some(1024))]);
    }

    #[test]
    fn refuses_a_budget_not_verified_for_the_model() {
        let mut ctx = ctx();
        ctx.live.model = "nvidia/nemotron-3.5-super-vl-120b-a12b".into();
        let (text, error, ops) = full(&ctx, "/effort medium");
        assert!(error && ops.is_empty());
        assert!(text.contains("budget 4096 is not verified"), "{text}");
        assert!(text.ends_with("levels: off, low, high"), "{text}");
        assert!(reply(&ctx, "/effort max").1);
    }

    #[test]
    fn levels_follow_the_reasoning_kind() {
        let mut ctx = ctx();
        // An unknown model gets no thinking field, so it has no levels.
        ctx.live.model = "ollama/qwen3:8b".into();
        assert!(reply(&ctx, "/effort").1);
        // An OpenAI reasoning model (effort kind): every word.
        ctx.live.model = "openai/gpt-5".into();
        let (text, error) = reply(&ctx, "/effort");
        assert!(!error, "{text}");
        assert!(text.contains("levels: off, low, medium, high"), "{text}");
        // MiniMax's toggle on NVIDIA: off and high.
        ctx.live.model = "minimaxai/minimax-m3.1-flash".into();
        assert!(reply(&ctx, "/effort").0.contains("levels: off, high"));
    }

    #[test]
    fn a_model_without_reasoning_has_no_levels() {
        let mut ctx = ctx();
        ctx.live.model = BOLT.into();
        assert_eq!(
            reply(&ctx, "/effort"),
            (format!("{BOLT} has no thinking levels"), true)
        );
    }
}
