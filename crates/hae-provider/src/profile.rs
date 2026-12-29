//! Model profiles (PV2, docs/research/providers.md §4.4-4.5): what Haecceity knows about one
//! `(provider, model)`, merged from four sources, lowest first:
//!
//! 1. the trimmed models.dev snapshot (`data/models-dev.json`, shared data: a hint);
//! 2. built-in profiles, measured on the live API (the Nemotron table in `models.rs` and the
//!    NVIDIA models of providers.md §2.3), which win over the shared data;
//! 3. what the provider's own server reports (discovery: Ollama, LM Studio, OpenRouter);
//! 4. the user's `models.<id>` record.
//!
//! Every field is optional: `None` is "unknown", and core applies the safe default of §4.5.

use std::collections::HashMap;
use std::sync::OnceLock;

use hae_config::{DEFAULT_PROVIDER, ModelOverride};

use crate::{ReasoningKind, model_info};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelProfile {
    pub context_window: Option<u64>,
    /// `max_tokens` to send by default (a measured or chosen value).
    pub max_output: Option<u32>,
    /// The model's own output limit (shared data): the default never exceeds it.
    pub output_cap: Option<u32>,
    /// `false`: send no `tools`.
    pub tools: Option<bool>,
    pub parallel_tool_calls: Option<bool>,
    /// How thinking is sent (PV3); `None` with `thinking_toggle: Some(true)` is a toggle.
    pub reasoning: Option<ReasoningKind>,
    /// For the Nemotron and toggle kinds: `true` the model thinks and has levels; `false` it
    /// does not (Bolt), so the field is only sent to force thinking off.
    pub thinking_toggle: Option<bool>,
    /// `reasoning_effort: "none"` is accepted (off is sent); else off sends nothing. On
    /// OpenRouter `false` is a model that must reason: off sends `low` (T105-001).
    pub effort_none: Option<bool>,
    /// Reasoning arrives inside `<think>…</think>` in the text.
    pub think_tags: Option<bool>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    /// Default top-level `reasoning_budget`.
    pub reasoning_budget: Option<u32>,
    /// Picker budgets measured to work (`ModelInfo::verified_budgets`).
    pub verified_budgets: Vec<u32>,
    /// The level codes an effort model offers when a table says (Claude Code's routes, UIB1);
    /// `None`: `low` and `medium` (1024, 4096) besides off and `high`.
    pub effort_levels: Option<Vec<u32>>,
    /// Body fields this model is known to reject; never sent.
    pub rejects: Vec<String>,
    /// Wait for the response headers (slow queues).
    pub first_byte_timeout_ms: Option<u64>,
    /// Text arrives with Bolt's `<|channel>thought` markers and no `reasoning_content`.
    pub thought_markers: Option<bool>,
    /// SUBAGENTS SA0 (docs/design/SUBAGENTS.md §3.4, `[Q2]`): `Some(false)` and the built-in
    /// `explore` is not offered to this model while `subagents.explore` is `"auto"`; `None`
    /// (unknown) offers it.
    pub delegates: Option<bool>,
    /// The model reads pictures, a person's and a tool result's (T76-001, AT9); set by
    /// [`resolve`] alone: `models.<key>.images`, else the snapshot, else the provider.
    pub images: bool,
    pub note: Option<String>,
    /// The sources merged into this profile, lowest first (`models.dev`, `measured`,
    /// `discovered`, `config`).
    pub sources: Vec<&'static str>,
}

impl ModelProfile {
    /// `higher` over `self`: each field `higher` knows wins; lists win when not empty.
    pub fn under(mut self, higher: ModelProfile) -> ModelProfile {
        macro_rules! take {
            ($($f:ident),*) => { $( if higher.$f.is_some() { self.$f = higher.$f; } )* };
        }
        take!(
            context_window,
            max_output,
            output_cap,
            tools,
            parallel_tool_calls,
            reasoning,
            thinking_toggle,
            effort_none,
            think_tags,
            temperature,
            top_p,
            reasoning_budget,
            first_byte_timeout_ms,
            thought_markers,
            effort_levels,
            delegates,
            note
        );
        if !higher.verified_budgets.is_empty() {
            self.verified_budgets = higher.verified_budgets;
        }
        if !higher.rejects.is_empty() {
            self.rejects = higher.rejects;
        }
        self.sources.extend(higher.sources);
        self
    }

    /// The reasoning kind in effect: the profile's; else Nemotron's fields when a
    /// `reasoning_budget` is set (the user's `models.<id>.reasoning_budget` is sent, U3); else a
    /// toggle when one is known to work.
    pub fn kind(&self) -> ReasoningKind {
        match (self.reasoning, self.thinking_toggle) {
            (Some(kind), _) => kind,
            (None, _) if self.reasoning_budget.is_some() => ReasoningKind::Nemotron,
            (None, Some(true)) => ReasoningKind::Toggle,
            (None, _) => ReasoningKind::None,
        }
    }

    /// The model has thinking levels (the picker and `/effort` offer them).
    pub fn thinks(&self) -> bool {
        match self.kind() {
            ReasoningKind::Nemotron | ReasoningKind::Toggle => self.thinking_toggle == Some(true),
            ReasoningKind::Effort | ReasoningKind::OpenRouter | ReasoningKind::Anthropic => true,
            ReasoningKind::None => false,
        }
    }

    /// The budgets that stand for the picker's `low` (1024) and `medium` (4096) on this model:
    /// Nemotron's measured `verified_budgets`; both for the effort kinds (they become the words
    /// `low`/`medium`); none otherwise (`off` and `high` only).
    pub fn level_budgets(&self) -> Vec<u32> {
        match self.kind() {
            ReasoningKind::Nemotron => self.verified_budgets.clone(),
            ReasoningKind::Effort | ReasoningKind::OpenRouter if self.thinks() => self
                .effort_levels
                .clone()
                .unwrap_or_else(|| vec![LOW, MEDIUM]),
            _ => Vec::new(),
        }
    }

    /// `max_tokens` to send: the profile's value, else 16 384 but at most a quarter of `window`
    /// and at most the output limit.
    pub fn max_tokens(&self, window: u64) -> u32 {
        const DEFAULT: u32 = 16_384;
        self.max_output.unwrap_or_else(|| {
            let quarter = u32::try_from(window / 4).unwrap_or(u32::MAX);
            DEFAULT
                .min(quarter)
                .min(self.output_cap.unwrap_or(u32::MAX))
        })
    }
}

/// A non-Nemotron NVIDIA model measured on 2026-12-07 (providers.md §2.3): streaming and tool
/// calls worked with our request shape. Window and output limit come from the snapshot.
struct Measured {
    id: &'static str,
    /// Returned both calls when asked for two (Laguna returned one, 3 of 3 runs).
    parallel: bool,
    /// `enable_thinking: false` turned reasoning off (MiniMax only).
    toggle: bool,
    /// Answered 400 "Unsupported parameter(s)" (or an in-stream error) to these.
    rejects: &'static [&'static str],
    first_byte_timeout_ms: Option<u64>,
    /// What was last measured and when (EV3, docs/research/providers-measured.md).
    note: &'static str,
}

const SEEN: &str = "seen working 2026-12-07";
/// Tool round trip, 20-tool schema and a 100k-token prompt answered on 2026-12-08 (EV3).
const MEASURED_EV3: &str = "measured 2026-12-08: tool round trip, 20 tools, 100k-token prompt";

const MEASURED: &[Measured] = &[
    Measured {
        id: "minimaxai/minimax-m3.1-flash",
        parallel: true,
        toggle: true,
        rejects: &["reasoning_budget"],
        first_byte_timeout_ms: None,
        note: MEASURED_EV3,
    },
    Measured {
        id: "mistralai/mistral-large-4-1t-a52b",
        parallel: true,
        toggle: false,
        rejects: &["reasoning_budget"],
        first_byte_timeout_ms: None,
        note: MEASURED_EV3,
    },
    Measured {
        id: "moonshotai/kimi-k3.1-pro",
        parallel: true,
        toggle: false,
        rejects: &[],
        first_byte_timeout_ms: None,
        note: SEEN,
    },
    Measured {
        id: "poolside/laguna-xs-2.1",
        parallel: false,
        toggle: false,
        rejects: &["reasoning_budget"],
        first_byte_timeout_ms: None,
        note: MEASURED_EV3,
    },
    Measured {
        id: "stepfun-ai/step-5-preview",
        parallel: true,
        toggle: false,
        rejects: &["reasoning_budget"],
        first_byte_timeout_ms: None,
        note: SEEN,
    },
    Measured {
        id: "thinkingmachines/inkling-2-small",
        parallel: true,
        toggle: false,
        rejects: &["reasoning_budget"],
        first_byte_timeout_ms: None,
        note: MEASURED_EV3,
    },
    Measured {
        id: "z-ai/glm-5.3-flash",
        parallel: true,
        toggle: false,
        rejects: &["reasoning_budget"],
        // Answered after 142-175 s, twice not within 180 s: twice the slowest answer.
        first_byte_timeout_ms: Some(360_000),
        note: SEEN,
    },
];

/// SUBAGENTS `[Q2]`: the built-in profiles that are not offered `explore` by default
/// (`delegates: Some(false)`). The coordinator took the audit's advice (SUBAGENTS-AUDIT-2.md
/// `[B17]`): all five built-in Nemotron profiles, until 0.4.0 measures the new `task` text.
pub const NOT_DELEGATING: &[&str] = &[
    "nvidia/nemotron-3-ultra-550b-a55b",
    "nvidia/nemotron-3.5-super-vl-120b-a12b",
    "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning",
    "nvidia/nemotron-3.5-lightning-30b-a3b",
    "nvidia/nemotron-3.5-bolt-e4b",
];

/// The measured ids on `nvidia`: the Nemotron table, then §2.3's models (picker order).
pub fn builtin_ids() -> Vec<&'static str> {
    crate::KNOWN_MODELS
        .iter()
        .map(|m| m.id)
        .chain(MEASURED.iter().map(|m| m.id))
        .collect()
}

/// The built-in (measured) profile; only on `nvidia`, where it was measured, and the pinned
/// Claude routes of `claude-subscription` (CS1).
pub fn builtin(provider: &str, model: &str) -> Option<ModelProfile> {
    if provider == hae_config::CLAUDE_SUBSCRIPTION {
        return Some(claude_subscription(model));
    }
    if provider != DEFAULT_PROVIDER {
        return None;
    }
    if let Some(i) = model_info(model) {
        return Some(ModelProfile {
            context_window: Some(i.context_window),
            max_output: Some(i.default_max_tokens),
            parallel_tool_calls: Some(i.supports_parallel_tool_calls),
            reasoning: Some(ReasoningKind::Nemotron),
            thinking_toggle: Some(i.supports_reasoning),
            temperature: Some(i.temperature),
            top_p: Some(i.top_p),
            reasoning_budget: i.reasoning_budget,
            verified_budgets: i.verified_budgets.to_vec(),
            thought_markers: Some(!i.supports_reasoning),
            delegates: NOT_DELEGATING.contains(&model).then_some(false),
            note: i.note.map(str::to_owned),
            sources: vec!["measured"],
            ..ModelProfile::default()
        });
    }
    let m = MEASURED.iter().find(|m| m.id == model)?;
    Some(ModelProfile {
        tools: Some(true),
        parallel_tool_calls: Some(m.parallel),
        // §4.6: no portable switch proven on NVIDIA for these models except MiniMax's toggle.
        reasoning: Some(if m.toggle {
            ReasoningKind::Toggle
        } else {
            ReasoningKind::None
        }),
        thinking_toggle: m.toggle.then_some(true),
        rejects: m.rejects.iter().map(|r| (*r).to_owned()).collect(),
        first_byte_timeout_ms: m.first_byte_timeout_ms,
        note: Some(m.note.to_owned()),
        sources: vec!["measured"],
        ..ModelProfile::default()
    })
}

/// One model row of `data/models-dev.json`.
#[derive(serde::Deserialize)]
struct Row {
    context: Option<u64>,
    output: Option<u32>,
    tool_call: Option<bool>,
    reasoning: Option<bool>,
    images: Option<bool>,
}

type Snapshot = HashMap<String, HashMap<String, Row>>;

fn snapshot_data() -> &'static Snapshot {
    static DATA: OnceLock<Snapshot> = OnceLock::new();
    DATA.get_or_init(|| {
        #[derive(serde::Deserialize)]
        struct File {
            providers: Snapshot,
        }
        let text = include_str!("../../../data/models-dev.json");
        serde_json::from_str::<File>(text)
            .map(|f| f.providers)
            .unwrap_or_default()
    })
}

/// The level codes a picker sends as `reasoning_budget` for the effort words (a model with a
/// real budget, Nemotron, uses its measured numbers; the words follow `level_word`).
pub const LOW: u32 = 1024;
pub const MEDIUM: u32 = 4096;
pub const XHIGH: u32 = 16_384;
pub const MAX: u32 = 32_768;

/// The word for a level: thinking off, a level code, or `high` (no code).
pub fn level_word(thinking: bool, budget: Option<u32>) -> &'static str {
    match (thinking, budget) {
        (false, _) => "off",
        (true, Some(LOW)) => "low",
        (true, Some(MEDIUM)) => "medium",
        (true, Some(XHIGH)) => "xhigh",
        (true, Some(MAX)) => "max",
        (true, _) => "high",
    }
}

/// A Claude model through Claude Code: the pinned window (native's 200K gateway default for an
/// unpinned plain id, unknown for an unpinned `[1m]` one), thinking as effort levels with off.
fn claude_subscription(model: &str) -> ModelProfile {
    ModelProfile {
        context_window: crate::claude_code::catalog::context_window(model),
        max_output: Some(crate::anthropic::DEFAULT_MAX_TOKENS),
        tools: Some(true),
        reasoning: Some(ReasoningKind::Effort),
        effort_none: Some(true),
        effort_levels: Some(crate::claude_code::catalog::effort_levels(model).to_vec()),
        note: Some("Claude Code (subscription)".to_owned()),
        sources: vec!["pinned"],
        ..ModelProfile::default()
    }
}

fn row(provider: &str, model: &str) -> Option<&'static Row> {
    snapshot_data().get(provider)?.get(model)
}

/// The models.dev snapshot's row as a profile. A reasoning model gets the kind its provider's
/// API uses (`openai` effort, `openrouter` reasoning object, `anthropic` thinking); on `nvidia`
/// none, since no portable switch was proven there (§2.3, §4.6).
pub fn snapshot(provider: &str, model: &str) -> Option<ModelProfile> {
    let row = row(provider, model)?;
    let kind = match provider {
        "openai" => Some(ReasoningKind::Effort),
        "openrouter" => Some(ReasoningKind::OpenRouter),
        "anthropic" => Some(ReasoningKind::Anthropic),
        _ => None,
    };
    Some(ModelProfile {
        context_window: row.context,
        output_cap: row.output,
        tools: row.tool_call,
        reasoning: kind.filter(|_| row.reasoning == Some(true)),
        sources: vec!["models.dev"],
        ..ModelProfile::default()
    })
}

/// The user's `models.<id>` record as a profile.
pub fn from_override(ov: &ModelOverride) -> ModelProfile {
    ModelProfile {
        context_window: ov.context_window,
        max_output: ov.max_output_tokens,
        parallel_tool_calls: ov.parallel_tool_calls,
        // A toggle the user names (`enable_thinking`, or `reasoning: "toggle"`/`"nemotron"`) thinks.
        thinking_toggle: ov.enable_thinking.map(|_| true).or_else(|| {
            matches!(ov.reasoning.as_deref(), Some("toggle" | "nemotron")).then_some(true)
        }),
        reasoning: ov.reasoning.as_deref().and_then(|word| match word {
            "none" => Some(ReasoningKind::None),
            "nemotron" => Some(ReasoningKind::Nemotron),
            "toggle" => Some(ReasoningKind::Toggle),
            "effort" => Some(ReasoningKind::Effort),
            "openrouter" => Some(ReasoningKind::OpenRouter),
            "anthropic" => Some(ReasoningKind::Anthropic),
            _ => None,
        }),
        think_tags: ov.think_tags,
        temperature: ov.temperature,
        top_p: ov.top_p,
        reasoning_budget: ov.reasoning_budget,
        sources: vec!["config"],
        ..ModelProfile::default()
    }
}

/// Snapshot → built-in → discovered → user (each over the one before).
pub fn resolve(
    provider: &str,
    model: &str,
    discovered: Option<&ModelProfile>,
    user: Option<&ModelOverride>,
) -> ModelProfile {
    let mut profile = [
        snapshot(provider, model),
        builtin(provider, model),
        discovered.cloned(),
        user.map(from_override),
    ]
    .into_iter()
    .flatten()
    .fold(ModelProfile::default(), ModelProfile::under);
    // Unknown is false, but for Claude: a server that takes no picture refuses the whole request.
    profile.images = (user.and_then(|u| u.images))
        .or_else(|| row(provider, model)?.images)
        .unwrap_or(provider == "anthropic" || provider == hae_config::CLAUDE_SUBSCRIPTION);
    profile
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SUBAGENTS SA0 `[Q2]`: the five Nemotron profiles carry `delegates: Some(false)`, every
    /// other built-in and an unknown model `None`, and `under` keeps a higher source's value.
    #[test]
    fn delegates_is_false_on_the_nemotron_profiles_only() {
        for id in builtin_ids() {
            let want = NOT_DELEGATING.contains(&id).then_some(false);
            assert_eq!(builtin("nvidia", id).unwrap().delegates, want, "{id}");
            assert_eq!(resolve("nvidia", id, None, None).delegates, want, "{id}");
        }
        assert_eq!(NOT_DELEGATING.len(), crate::KNOWN_MODELS.len());
        assert_eq!(
            resolve("nvidia", "some/unknown", None, None).delegates,
            None
        );
        assert_eq!(resolve("openai", "gpt-x", None, None).delegates, None);
        let on = ModelProfile {
            delegates: Some(true),
            ..ModelProfile::default()
        };
        let base = builtin("nvidia", NOT_DELEGATING[0]).unwrap();
        assert_eq!(base.clone().under(on).delegates, Some(true));
        assert_eq!(base.under(ModelProfile::default()).delegates, Some(false));
    }

    #[test]
    fn merge_order_snapshot_builtin_discovered_user() {
        // Nemotron Ultra: models.dev says 1 000 000; the measured table (262 144) wins.
        let ultra = resolve("nvidia", "nvidia/nemotron-3-ultra-550b-a55b", None, None);
        assert_eq!(ultra.context_window, Some(262_144));
        assert_eq!(ultra.output_cap, Some(65_536), "from the snapshot");
        assert_eq!(ultra.max_tokens(262_144), 16_384, "the measured default");
        assert_eq!(ultra.sources, ["models.dev", "measured"]);
        // Discovery beats both; the user beats everything.
        let discovered = ModelProfile {
            context_window: Some(100_000),
            parallel_tool_calls: Some(false),
            sources: vec!["discovered"],
            ..ModelProfile::default()
        };
        let user = ModelOverride {
            context_window: Some(50_000),
            ..ModelOverride::default()
        };
        let p = resolve(
            "nvidia",
            "nvidia/nemotron-3-ultra-550b-a55b",
            Some(&discovered),
            Some(&user),
        );
        assert_eq!(p.context_window, Some(50_000));
        assert_eq!(p.parallel_tool_calls, Some(false));
        assert_eq!(p.temperature, Some(1.0), "untouched fields stay");
        assert_eq!(
            p.sources,
            ["models.dev", "measured", "discovered", "config"]
        );
        let p = resolve(
            "nvidia",
            "nvidia/nemotron-3-ultra-550b-a55b",
            Some(&discovered),
            None,
        );
        assert_eq!(p.context_window, Some(100_000));
    }

    #[test]
    fn measured_nvidia_models_and_shared_data() {
        let glm = resolve("nvidia", "z-ai/glm-5.3-flash", None, None);
        assert_eq!(glm.rejects, ["reasoning_budget"]);
        assert_eq!(glm.first_byte_timeout_ms, Some(360_000));
        assert_eq!(glm.context_window, Some(1_000_000), "from models.dev");
        assert_eq!(
            glm.temperature, None,
            "no sampling for a non-Nemotron model"
        );
        let laguna = resolve("nvidia", "poolside/laguna-xs-2.1", None, None);
        assert_eq!(laguna.parallel_tool_calls, Some(false));
        // EV3: only the models measured before the host slept are marked measured.
        assert_eq!(laguna.note.as_deref(), Some(MEASURED_EV3));
        assert_eq!(glm.note.as_deref(), Some(SEEN));
        // Measured only on nvidia: the same id elsewhere has no built-in profile.
        assert!(builtin("openrouter", "z-ai/glm-5.3-flash").is_none());
        // Shared data only.
        let claude = resolve("anthropic", "claude-haiku-4-5", None, None);
        assert!(claude.context_window.is_some());
        assert_eq!(claude.sources, ["models.dev"]);
        // T105-003: the 5.6 models, as Anthropic's models overview states them (2026-12-27).
        for id in ["claude-opus-5-6", "claude-sonnet-5-6"] {
            let p = resolve("anthropic", id, None, None);
            assert_eq!(
                (p.context_window, p.output_cap, p.kind()),
                (Some(1_000_000), Some(128_000), ReasoningKind::Anthropic),
                "{id}"
            );
        }
        // A refresh keeps the models models.dev dropped (`--keep-missing`).
        for m in MEASURED {
            let p = resolve("nvidia", m.id, None, None);
            assert!(p.context_window.is_some(), "{}", m.id);
        }
        // Nothing known.
        let unknown = resolve("ollama", "qwen3:8b", None, None);
        assert_eq!(unknown, ModelProfile::default());
        assert_eq!(unknown.max_tokens(128_000), 16_384);
        assert_eq!(unknown.max_tokens(32_000), 8_000);
        let capped = ModelProfile {
            output_cap: Some(4_096),
            ..ModelProfile::default()
        };
        assert_eq!(capped.max_tokens(128_000), 4_096);
    }

    /// AT9: the snapshot says which model reads pictures; nothing known is no, but for Claude.
    #[test]
    fn which_models_read_pictures() {
        for (provider, model, want) in [
            ("nvidia", "nvidia/nemotron-3.5-super-vl-120b-a12b", true),
            ("nvidia", "nvidia/nemotron-3-ultra-550b-a55b", false),
            ("openai", "gpt-4o", true),
            ("anthropic", "claude-opus-5-6", true),
            ("anthropic", "claude-not-listed", true),
            ("claude-subscription", "claude-sonnet-5-6[1m]", true),
            ("openrouter", "some/unknown", false),
            ("ollama", "qwen3-vl:8b", false),
            // The same id somewhere else is another server.
            ("my-server", "gpt-4o", false),
        ] {
            let images = resolve(provider, model, None, None).images;
            assert_eq!(images, want, "{provider}/{model}");
        }
    }

    #[test]
    fn the_override_wins() {
        for (provider, model) in [
            ("nvidia", "nvidia/nemotron-3.5-super-vl-120b-a12b"),
            ("nvidia", "nvidia/nemotron-3-ultra-550b-a55b"),
            ("ollama", "qwen3-vl:8b"),
            ("anthropic", "claude-opus-5-6"),
        ] {
            for images in [true, false] {
                let user = ModelOverride {
                    images: Some(images),
                    ..ModelOverride::default()
                };
                let p = resolve(provider, model, None, Some(&user));
                assert_eq!(p.images, images, "{provider}/{model}");
            }
        }
    }

    #[test]
    fn snapshot_parses_and_carries_the_licence() {
        let text = include_str!("../../../data/models-dev.json");
        assert!(text.contains("MIT License") && text.contains("models.dev"));
        for provider in ["nvidia", "openrouter", "openai", "anthropic"] {
            assert!(
                snapshot_data().get(provider).is_some_and(|m| !m.is_empty()),
                "{provider}"
            );
        }
    }
}
