//! Agent profiles: built-ins merged with `Config::agent`.

use std::collections::BTreeMap;

use hae_config::{AgentMode, Config};
use hae_protocol::{PermissionAction, Ruleset, keys};

use crate::CoreError;
use crate::learn::LEARNED_FILE;
use crate::permission::{default_ruleset, rule};

/// Fully resolved agent.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentProfile {
    pub name: String,
    pub description: Option<String>,
    pub mode: AgentMode,
    /// `None` = session model.
    pub model: Option<String>,
    /// Replaces the base system prompt body when set.
    pub prompt: Option<String>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub steps: Option<u32>,
    pub enable_thinking: Option<bool>,
    pub parallel_tool_calls: Option<bool>,
    /// defaults + agent built-in rules + global `permission` + agent `permission`.
    pub permission: Ruleset,
    pub hidden: bool,
}

/// The old `plan` agent's name, now reserved: plan is a permission mode (v0.2.1 §B5).
pub(crate) const PLAN_AGENT: &str = "plan";

/// Rules a built-in agent adds on top of [`default_ruleset`]. They head its floor too
/// (`run.rs::floor`), so only a non-project rule loosens them (T27-008).
pub(crate) fn builtin_rules(name: &str) -> Vec<hae_protocol::PermissionRule> {
    match name {
        // The ask on `learned.md` is the consent point of `/learn` (design §B6).
        "learn" => vec![
            rule(keys::EDIT, "*", PermissionAction::Deny),
            rule(keys::EDIT, LEARNED_FILE, PermissionAction::Ask),
            rule(keys::BASH, "*", PermissionAction::Deny),
            rule(keys::WEBFETCH, "*", PermissionAction::Deny),
            rule(keys::WEB_SEARCH, "*", PermissionAction::Deny),
            rule(keys::TASK, "*", PermissionAction::Deny),
            rule(keys::SKILL, "*", PermissionAction::Deny),
            // Its template says what to write; the `learned.md` ask is the consent point.
            rule(keys::ASK_USER, "*", PermissionAction::Deny),
        ],
        // `/review` and `/security-review` (CM5): read and search only, no edit, shell or network.
        REVIEW_AGENT => vec![
            rule(keys::EDIT, "*", PermissionAction::Deny),
            rule(keys::TODOWRITE, "*", PermissionAction::Deny),
            rule(keys::BASH, "*", PermissionAction::Deny),
            rule(keys::WEBFETCH, "*", PermissionAction::Deny),
            rule(keys::WEB_SEARCH, "*", PermissionAction::Deny),
            rule(keys::TASK, "*", PermissionAction::Deny),
        ],
        // `/init` (CM5): writes `AGENTS.md` only, after an ask (the consent point, as for `/learn`).
        INIT_AGENT => vec![
            rule(keys::EDIT, "*", PermissionAction::Deny),
            rule(keys::EDIT, "AGENTS.md", PermissionAction::Ask),
            rule(keys::BASH, "*", PermissionAction::Deny),
            rule(keys::WEBFETCH, "*", PermissionAction::Deny),
            rule(keys::WEB_SEARCH, "*", PermissionAction::Deny),
            rule(keys::TASK, "*", PermissionAction::Deny),
        ],
        _ => Vec::new(),
    }
}

/// The hidden agents of `/review` (and `/security-review`) and `/init`.
pub(crate) const REVIEW_AGENT: &str = "hae-review";
/// The tools that only look. Offered nothing else, an unattended review is told the team's
/// directives (T103-005): audit F9 keeps them from a turn that could run what a stolen lead key
/// says, and such a turn runs nothing.
pub(crate) const REVIEW_TOOLS: [&str; 7] = [
    keys::READ,
    keys::GREP,
    keys::GLOB,
    keys::LIST,
    keys::SKILL,
    crate::knowledge::NAME,
    crate::session_search::NAME,
];
pub(crate) const INIT_AGENT: &str = "hae-init";

fn profile(name: &str, description: Option<&str>, mode: AgentMode) -> AgentProfile {
    let mut permission = default_ruleset();
    permission.0.extend(builtin_rules(name));
    AgentProfile {
        name: name.to_owned(),
        description: description.map(str::to_owned),
        mode,
        model: None,
        prompt: None,
        temperature: None,
        top_p: None,
        steps: None,
        enable_thinking: None,
        parallel_tool_calls: None,
        permission,
        hidden: false,
    }
}

/// `build` (default, all tools) and the hidden `learn` (run only by `/learn`; edits only
/// `.hae/learned.md`, after an ask). Plan is a permission mode, not an agent.
pub fn builtin_agents() -> Vec<AgentProfile> {
    vec![
        profile(
            "build",
            Some("The default agent. Executes tools based on configured permissions."),
            AgentMode::Primary,
        ),
        AgentProfile {
            steps: Some(10),
            hidden: true,
            ..profile(
                "learn",
                Some("Proposes instructions for .hae/learned.md (run by /learn)."),
                AgentMode::Subagent,
            )
        },
        AgentProfile {
            hidden: true,
            ..profile(
                INIT_AGENT,
                Some("Writes AGENTS.md from the project's files (run by /init)."),
                AgentMode::Subagent,
            )
        },
        AgentProfile {
            hidden: true,
            ..profile(
                REVIEW_AGENT,
                Some("Reviews changes, read-only (run by /review and /security-review)."),
                AgentMode::Subagent,
            )
        },
    ]
}

/// Built-ins overlaid with config agents; `disable: true` removes one. A config agent named
/// `plan` is ignored with a warning. Errors if `default_agent` names a missing or non-primary
/// agent other than `plan` (which the engine maps to agent `build` in plan mode). Any agent or command
/// `model` id is kept: no model id is refused (PV0).
pub fn resolve_agents(
    config: &Config,
) -> Result<(BTreeMap<String, AgentProfile>, Vec<String>), CoreError> {
    let mut warnings = Vec::new();
    let mut agents: BTreeMap<String, AgentProfile> = builtin_agents()
        .into_iter()
        .map(|a| (a.name.clone(), a))
        .collect();
    for agent in agents.values_mut() {
        agent
            .permission
            .0
            .extend(config.permission.0.0.iter().cloned());
    }
    for (name, cfg) in &config.agent {
        // A user's `agent.plan.prompt` assumed read-only rules: not a normal agent.
        if name == PLAN_AGENT {
            continue;
        }
        if cfg.disable {
            agents.remove(name);
            continue;
        }
        let agent = agents.entry(name.clone()).or_insert_with(|| {
            let mut a = profile(name, None, AgentMode::All);
            a.permission.0.extend(config.permission.0.0.iter().cloned());
            a
        });
        // `mode` has no "unset" state; `all` (its default) keeps a built-in's mode.
        if cfg.mode != AgentMode::All {
            agent.mode = cfg.mode;
        }
        macro_rules! overlay {
            ($($field:ident),*) => { $( if cfg.$field.is_some() { agent.$field = cfg.$field.clone(); } )* };
        }
        overlay!(
            description,
            prompt,
            temperature,
            top_p,
            steps,
            enable_thinking,
            parallel_tool_calls,
            model
        );
        agent.hidden |= cfg.hidden;
        agent
            .permission
            .0
            .extend(cfg.permission.0.0.iter().cloned());
    }
    if config.agent.contains_key(PLAN_AGENT) {
        warnings.push(
            "agent plan: plan is now a permission mode (shift+tab); this definition is ignored"
                .to_owned(),
        );
    }
    // Again after the global and agent rules, so no configuration widens what a command's agent may do.
    for name in ["learn", INIT_AGENT, REVIEW_AGENT] {
        if let Some(agent) = agents.get_mut(name) {
            agent.permission.0.extend(builtin_rules(name));
        }
    }
    if let Some(name) = config.default_agent.as_ref().filter(|n| *n != PLAN_AGENT) {
        match agents.get(name) {
            Some(a) if is_primary(a) => {}
            Some(a) => {
                let kind = if a.mode == AgentMode::Subagent {
                    "a subagent"
                } else {
                    "hidden"
                };
                let primary = agents
                    .values()
                    .filter(|a| is_primary(a))
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(CoreError::NotPrimary {
                    name: name.clone(),
                    kind,
                    primary,
                });
            }
            None => return Err(CoreError::UnknownAgent(name.clone())),
        }
    }
    Ok((agents, warnings))
}

/// Selectable as the main agent (Tab cycling, `SetAgent`, `default_agent`).
pub(crate) fn is_primary(agent: &AgentProfile) -> bool {
    agent.mode != AgentMode::Subagent && !agent.hidden
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WE9 (WEB-ENGINE.md §4.1): the hidden agents deny `web_search` as they deny `webfetch`.
    #[test]
    fn hidden_agents_deny_the_web() {
        for name in ["learn", REVIEW_AGENT, INIT_AGENT] {
            let rules = builtin_rules(name);
            for key in [keys::WEBFETCH, keys::WEB_SEARCH] {
                assert!(
                    rules.iter().any(|r| r.permission == key
                        && r.pattern == "*"
                        && r.action == PermissionAction::Deny),
                    "{name} {key}"
                );
            }
        }
    }

    #[test]
    fn builtin_names_match_the_config_list() {
        let names: Vec<String> = builtin_agents().into_iter().map(|a| a.name).collect();
        assert_eq!(names, hae_config::BUILTIN_AGENTS);
    }

    #[test]
    fn any_model_id_is_kept_without_a_warning() {
        let config: Config = serde_json::from_value(serde_json::json!({
            "agent": {
                "review": {"model": "sonnet"},
                "ok": {"model": "nvidia/nemotron-3-super-120b-a12b"},
            },
            "command": {"c": {"template": "x", "model": "anthropic/claude"}},
        }))
        .unwrap();
        let (agents, warnings) = resolve_agents(&config).unwrap();
        assert_eq!(agents["review"].model.as_deref(), Some("sonnet"));
        assert_eq!(
            agents["ok"].model.as_deref(),
            Some("nvidia/nemotron-3-super-120b-a12b")
        );
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}
