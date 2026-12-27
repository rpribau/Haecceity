//! Pinned native routes (port of `model_catalog.py`): a loopback gateway needs explicit
//! long-context selection, so a model pinned at 1M is sent as `<id>[1m]`; an unpinned plain id is
//! sent bare and sized at native's 200K gateway default.

/// `(canonical id, window)`, in picker order (`model_catalog.py::CONTEXT_WINDOWS`).
pub const CONTEXT_WINDOWS: &[(&str, u64)] = &[
    ("claude-sonnet-5-5", 1_000_000),
    ("claude-sonnet-5", 1_000_000),
    ("claude-haiku-5-5", 1_000_000),
    ("claude-haiku-4-5-20251001", 200_000),
    ("claude-opus-5-5", 1_000_000),
    ("claude-opus-5", 1_000_000),
    ("claude-opus-4-8", 1_000_000),
    ("claude-fable-5-2", 1_000_000),
    ("claude-fable-5-1", 1_000_000),
    ("claude-mythos-5-2", 1_000_000),
    ("claude-mythos-5-1", 1_000_000),
];

/// Granted per organization (Mythos: verified organizations only): pinned for window and thinking
/// policy, never listed from this table.
pub const ACCESS_GATED: &[&str] = &["claude-mythos-5-1", "claude-mythos-5-2"];

pub const ALIASES: &[(&str, &str)] = &[
    ("sonnet", "claude-sonnet-5-5"),
    ("haiku", "claude-haiku-5-5"),
    ("claude-haiku-4-5", "claude-haiku-4-5-20251001"),
    ("opus", "claude-opus-5-5"),
    ("fable", "claude-fable-5-2"),
];

/// Routes without effort levels in Claude Code's model table (no `effort` capability): thinking
/// on or off only. Every other pinned route has `effort`, `xhigh_effort` and `max_effort`
/// (Claude Code 2.1.332's table; docs/design/notes/UIB1.md).
pub const NO_EFFORT: &[&str] = &["claude-haiku-4-5-20251001"];

/// The level codes (`profile::{LOW, MEDIUM, XHIGH, MAX}`) a route offers besides off and
/// `high`: all four on a pinned route with effort, none without, `low`/`medium` on a route the
/// table does not know (the CLI lowers what a model cannot take).
pub fn effort_levels(model: &str) -> &'static [u32] {
    use crate::profile::{LOW, MAX, MEDIUM, XHIGH};
    let c = canonical(model);
    if NO_EFFORT.contains(&c.as_str()) {
        &[]
    } else if window(&c).is_some() {
        &[LOW, MEDIUM, XHIGH, MAX]
    } else {
        &[LOW, MEDIUM]
    }
}

/// Routes that 400 on `thinking: {"type": "adaptive"}`.
pub const NO_ADAPTIVE_THINKING: &[&str] = &["claude-haiku-4-5-20251001"];

/// Leading words of other vendors' model ids, refused before Claude Code starts.
const FOREIGN_FAMILIES: &[&str] = &[
    "gpt",
    "chatgpt",
    "gemini",
    "gemma",
    "llama",
    "codellama",
    "mistral",
    "mixtral",
    "codestral",
    "devstral",
    "magistral",
    "ministral",
    "pixtral",
    "deepseek",
    "grok",
    "qwen",
    "qwq",
    "kimi",
    "glm",
    "minimax",
    "nemotron",
];
const FOREIGN_VENDORS: &[&str] = &[
    "openai",
    "google",
    "meta-llama",
    "mistralai",
    "x-ai",
    "xai",
    "deepseek",
    "qwen",
    "moonshotai",
    "z-ai",
    "zhipuai",
    "minimax",
    "microsoft",
    "nvidia",
    "cohere",
    "perplexity",
    "amazon",
    "ai21",
];

fn window(canonical: &str) -> Option<u64> {
    CONTEXT_WINDOWS
        .iter()
        .find(|(id, _)| *id == canonical)
        .map(|(_, w)| *w)
}

fn alias(base: &str) -> Option<&'static str> {
    ALIASES.iter().find(|(a, _)| *a == base).map(|(_, t)| *t)
}

fn known(base: &str) -> bool {
    alias(base).is_some() || window(base).is_some()
}

/// The catalogued id a short name points at (`sonnet-5.5` → `claude-sonnet-5-5`), or the name as
/// typed when it points at none.
fn route_base(base: &str) -> String {
    if known(base) {
        return base.to_owned();
    }
    let dotted = base.replace('.', "-");
    if dotted != base {
        return route_base(&dotted);
    }
    // An OpenRouter-style canonical id: only a vendor we recognise is stripped (#377).
    if let Some((vendor, short)) = base.split_once('/')
        && matches!(vendor, "anthropic" | "openrouter")
        && !short.is_empty()
    {
        return route_base(short);
    }
    let with = format!("claude-{}", base.strip_prefix("claude-").unwrap_or(base));
    if known(&with) {
        return with;
    }
    base.to_owned()
}

fn canonical(model: &str) -> String {
    let base = route_base(model.strip_suffix("[1m]").unwrap_or(model));
    alias(&base).map_or(base, str::to_owned)
}

/// The `--model` sent to native: `<id>[1m]` for a route pinned at 1M, the id for one pinned at
/// 200K, anything else unchanged. `Err` for a 1M request on a 200K-only route.
pub fn native_model(model: &str) -> Result<String, String> {
    let canonical = canonical(model);
    match window(&canonical) {
        Some(1_000_000) => Ok(format!("{canonical}[1m]")),
        Some(_) if model.ends_with("[1m]") => {
            Err("Haiku 4.5 does not support a 1M context window".to_owned())
        }
        Some(_) => Ok(canonical),
        None => Ok(model.to_owned()),
    }
}

/// The window Haecceity budgets for `model`: the pinned one, else native's 200K gateway default
/// for a plain id; `None` for an unknown `[1m]` id (no promise of 1M).
pub fn context_window(model: &str) -> Option<u64> {
    let route = native_model(model).unwrap_or_else(|_| model.to_owned());
    let canonical = route.strip_suffix("[1m]").unwrap_or(&route);
    window(canonical).or((!route.ends_with("[1m]")).then_some(200_000))
}

/// Whether `model` is clearly another vendor's id (`gpt-5.1`, `o3`, `google/gemini-3-pro`).
pub fn names_foreign_model(model: &str) -> bool {
    let lower = model.trim().to_lowercase();
    let base = lower.strip_suffix("[1m]").unwrap_or(&lower);
    if base.contains("claude") || alias(base).is_some() {
        return false;
    }
    let (vendor, short) = match base.split_once('/') {
        Some((v, s)) => (Some(v), s),
        None => (None, base),
    };
    if vendor.is_some_and(|v| FOREIGN_VENDORS.contains(&v)) {
        return true;
    }
    let dashed = short.replace('.', "-");
    let word = dashed.split('-').next().unwrap_or("");
    let family = word.trim_end_matches(|c: char| c.is_ascii_digit());
    FOREIGN_FAMILIES.contains(&family)
        || (word.len() > 1
            && word.starts_with('o')
            && word[1..].chars().all(|c| c.is_ascii_digit()))
}

/// Whether the Messages API answers `thinking: {"type": "disabled"}` with a 400 for `model`: Opus
/// and Sonnet from 5.5 on, every Fable and Mythos (Anthropic's docs, thinking/reference/
/// configuration, 2026-12-27). A rule on the version, not a list: the next model is in it
/// (T105-001). A model it does not know is told by its own 400 (`ChatRequest::without_param`).
pub fn always_thinks(model: &str) -> bool {
    let c = canonical(model);
    let mut parts = c.strip_prefix("claude-").unwrap_or(&c).split('-');
    match parts.next() {
        Some("fable" | "mythos") => true,
        Some("opus" | "sonnet") => {
            // Three digits or more are a snapshot date, not a version.
            let mut version = parts.map_while(|p| p.parse::<u32>().ok().filter(|_| p.len() < 3));
            (version.next().unwrap_or(0), version.next().unwrap_or(0)) >= (5, 5)
        }
        _ => false,
    }
}

/// The same through Claude Code, whose docs (model-config) count Haiku 5.5 too.
pub fn accepts_thinking_disable(model: &str) -> bool {
    !always_thinks(model) && !canonical(model).starts_with("claude-haiku-5-5")
}

pub fn supports_adaptive_thinking(model: &str) -> bool {
    !NO_ADAPTIVE_THINKING.contains(&canonical(model).as_str())
}

/// `claude-opus-4-8` → `Opus 4.8`; a trailing snapshot date is dropped.
pub fn label(model: &str) -> String {
    let mut parts: Vec<&str> = model
        .strip_prefix("claude-")
        .unwrap_or(model)
        .split('-')
        .collect();
    if parts
        .last()
        .is_some_and(|p| p.len() == 8 && p.chars().all(|c| c.is_ascii_digit()))
    {
        parts.pop();
    }
    let Some((family, rest)) = parts.split_first() else {
        return model.to_owned();
    };
    let mut name: String = family
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .chain(family.chars().skip(1))
        .collect();
    let version: Vec<&str> = rest
        .iter()
        .copied()
        .filter(|p| p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty())
        .collect();
    if !version.is_empty() {
        name.push(' ');
        name.push_str(&version.join("."));
    }
    name
}

/// The routes every account may be offered, as native routes (the static picker and the rows
/// discovery appends): every pinned model but the access-gated ones.
pub fn picker_routes() -> Vec<(String, &'static str)> {
    CONTEXT_WINDOWS
        .iter()
        .filter(|(id, _)| !ACCESS_GATED.contains(id))
        .map(|(id, _)| (native_model(id).unwrap_or_else(|_| (*id).to_owned()), *id))
        .collect()
}

/// Whether a native route is one of the pinned ones.
pub fn is_pinned_route(route: &str) -> bool {
    CONTEXT_WINDOWS
        .iter()
        .any(|(id, _)| native_model(id).is_ok_and(|r| r == route))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UIB1: the levels Claude Code 2.1.332's model table gives each pinned route.
    #[test]
    fn effort_levels_follow_claude_codes_table() {
        use crate::profile::{LOW, MAX, MEDIUM, XHIGH};
        for route in [
            "sonnet",
            "claude-sonnet-5",
            "haiku",
            "opus",
            "claude-opus-5",
            "claude-opus-4-8",
            "fable",
            "claude-fable-5-1[1m]",
        ] {
            assert_eq!(effort_levels(route), [LOW, MEDIUM, XHIGH, MAX], "{route}");
        }
        assert!(effort_levels("claude-haiku-4-5").is_empty());
        assert_eq!(effort_levels("claude-unknown-9"), [LOW, MEDIUM]);
    }

    #[test]
    fn routes_match_the_original_table() {
        // tests/test_directsdk_models.py::EXPECTED, in substance.
        for (asked, route, window) in [
            ("sonnet", "claude-sonnet-5-5[1m]", Some(1_000_000)),
            ("sonnet-5.5", "claude-sonnet-5-5[1m]", Some(1_000_000)),
            (
                "anthropic/claude-sonnet-5",
                "claude-sonnet-5[1m]",
                Some(1_000_000),
            ),
            ("haiku", "claude-haiku-5-5[1m]", Some(1_000_000)),
            (
                "claude-haiku-4-5",
                "claude-haiku-4-5-20251001",
                Some(200_000),
            ),
            ("opus", "claude-opus-5-5[1m]", Some(1_000_000)),
            ("fable", "claude-fable-5-2[1m]", Some(1_000_000)),
            ("claude-fable-5-1", "claude-fable-5-1[1m]", Some(1_000_000)),
            (
                "claude-mythos-5-1",
                "claude-mythos-5-1[1m]",
                Some(1_000_000),
            ),
            ("claude-new-9", "claude-new-9", Some(200_000)),
            ("claude-new-9[1m]", "claude-new-9[1m]", None),
        ] {
            assert_eq!(native_model(asked).unwrap(), route, "{asked}");
            assert_eq!(context_window(asked), window, "{asked}");
        }
        assert!(native_model("claude-haiku-4-5[1m]").is_err());
    }

    #[test]
    fn foreign_ids_are_refused_and_claude_ids_never() {
        for id in [
            "gpt-5.1",
            "o3",
            "o4-mini",
            "openai/gpt-5.1",
            "gemini-3-pro",
            "qwen3-coder",
        ] {
            assert!(names_foreign_model(id), "{id}");
        }
        for id in [
            "sonnet",
            "claude-anything",
            "lyric",
            "unqualified-future-model",
            "opus[1m]",
        ] {
            assert!(!names_foreign_model(id), "{id}");
        }
    }

    #[test]
    fn thinking_policy_and_labels() {
        assert!(!accepts_thinking_disable("opus"));
        assert!(!accepts_thinking_disable("claude-fable-5-1"));
        assert!(accepts_thinking_disable("claude-opus-5"));
        assert!(accepts_thinking_disable("claude-haiku-4-5"));
        assert!(!accepts_thinking_disable("haiku"));
        // T105-001: by version, so a model newer than this table is in the rule.
        for always in [
            "claude-sonnet-5-6",
            "claude-opus-5-6[1m]",
            "anthropic/claude-sonnet-5.6",
            "claude-opus-6",
            "claude-sonnet-5-7-20270101",
            "claude-fable-6",
        ] {
            assert!(always_thinks(always), "{always}");
        }
        for not in [
            "claude-sonnet-5",
            "claude-opus-5-20260401",
            "claude-opus-4-8",
            "claude-sonnet-4-5-20250929",
            "claude-3-7-sonnet-20250219",
            "claude-haiku-5-5",
            "glm-5.3",
        ] {
            assert!(!always_thinks(not), "{not}");
        }
        assert!(!supports_adaptive_thinking("claude-haiku-4-5"));
        assert!(supports_adaptive_thinking("sonnet"));
        assert_eq!(label("claude-opus-4-8"), "Opus 4.8");
        assert_eq!(label("claude-haiku-4-5-20251001"), "Haiku 4.5");
        let routes = picker_routes();
        assert_eq!(routes.len(), 9, "Mythos is never listed from the table");
        assert!(routes.iter().all(|(r, _)| !r.contains("mythos")));
    }
}
