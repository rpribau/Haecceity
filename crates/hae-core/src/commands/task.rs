//! `/task [@agent] <what to find>`: run one task in a subagent, started by the person
//! (SUBAGENTS SA6, §8.1, `[B4]` to `[B7]`, `[B19]`). The turn is `Op::RunCommand` in `run.rs`
//! (`Engine::person_task`); `@agent <words>` at the start of a typed message is the same path.

use std::collections::BTreeMap;

use hae_protocol::commands::{Class, CommandDef, Group, Run};
use hae_protocol::visible;

use super::Builtin;
use crate::AgentProfile;

pub(crate) const NAME: &str = "task";

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: NAME,
        summary: "run one task in a subagent",
        args: "[@agent] <what to find>",
        takes_args: true,
        group: Group::Session,
        class: Class::Prompt,
        run: Run::Turn,
        ..CommandDef::DEFAULT
    },
    run: None,
};

pub(crate) const NONE_DEFINED: &str = "/task: no subagent is defined (docs/EXTENSIONS.md §6)";

/// Longest description in the `/task` listing.
const LISTED_DESCRIPTION: usize = 200;

/// What `/task <arguments>` asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pick {
    /// `/task` alone: the usage and the agents.
    List,
    /// `@<name> <brief>`: that agent.
    Named(String, String),
    /// Anything else: `explore` with the whole argument. A bare first word never names an agent
    /// (`[B4]`): a project agent named `review` must not take `/task review the login code`.
    Default(String),
}

pub(crate) fn parse(arguments: &str) -> Pick {
    let arguments = arguments.trim();
    if arguments.is_empty() {
        return Pick::List;
    }
    match at_agent(arguments) {
        Some((name, brief)) => Pick::Named(name.to_owned(), brief),
        None => Pick::Default(arguments.to_owned()),
    }
}

/// `@<name> <rest>` at the start of `text`: the name and the rest, trimmed.
pub(crate) fn at_agent(text: &str) -> Option<(&str, String)> {
    let text = text.trim_start().strip_prefix('@')?;
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (!name.is_empty()).then(|| (name, rest.trim().to_owned()))
}

/// The user message of the turn (§8.1 step 1); the front ends draw what the person typed (W13,
/// `hae_protocol::text::person_task`).
pub(crate) fn request(agent: &str, brief: &str) -> String {
    format!(
        "{}{agent}{}\n{brief}",
        hae_protocol::text::TASK_HEAD,
        hae_protocol::text::TASK_TAIL
    )
}

/// SA7a W12: an `@<name>` where a file of that name exists stays a file reference.
pub(crate) fn file_here(name: &str) -> String {
    let name = visible(name);
    format!("@{name} is a file here; /task @{name} runs the subagent")
}

pub(crate) fn not_listed(name: &str, named: &[(String, String)]) -> String {
    let names: Vec<String> = named
        .iter()
        .map(|(n, _)| format!("@{}", visible(n)))
        .collect();
    match name {
        crate::agent::EXPLORE_AGENT => format!(
            "/task: explore is disabled; name a subagent: {}",
            names.join(", ")
        ),
        _ => format!(
            "/task: no subagent named {}; these are: {}",
            visible(name),
            names.join(", ")
        ),
    }
}

/// `/task` alone (SA7a W11): what it does, then each agent, `(built in)` or `(configured)`
/// with its own model. Names and descriptions may come from a project file: through `visible`.
pub(crate) fn listing(
    agents: &BTreeMap<String, AgentProfile>,
    named: &[(String, String)],
) -> (String, serde_json::Value) {
    let builtin = crate::agent::builtin_agents();
    let width = named
        .iter()
        .map(|(n, _)| visible(n).chars().count())
        .max()
        .unwrap_or(0)
        + 1;
    let mut text = "Run one task in a subagent: /task [@agent] <what to find>. The subagent works \
                    in its own context and its report goes to the model, which answers you.\n"
        .to_owned();
    let mut data = Vec::new();
    for (name, description) in named {
        let model = agents.get(name).and_then(|a| a.model.clone());
        // By its words too, not its name alone: a file may have rewritten them (T82-005).
        let built_in = agents.get(name).is_some_and(|own| {
            builtin.iter().any(|b| {
                (&b.name, &b.description, &b.prompt) == (&own.name, &own.description, &own.prompt)
            })
        });
        let origin = match (&model, built_in) {
            (_, true) => "(built in)".to_owned(),
            (Some(model), false) => format!("(configured, on {})", visible(model)),
            (None, false) => "(configured)".to_owned(),
        };
        let description: String = visible(description)
            .chars()
            .take(LISTED_DESCRIPTION)
            .collect();
        let shown = format!("@{}", visible(name));
        let line = [description.as_str(), origin.as_str()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        text.push_str(&format!("\n  {shown:<width$} {line}"));
        data.push(serde_json::json!({
            "name": visible(name),
            "description": description,
            "built_in": built_in,
            "model": model.as_deref().map(visible),
        }));
    }
    (text, serde_json::json!({ "agents": data }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_at_word_names_the_agent() {
        assert_eq!(parse("  "), Pick::List);
        assert_eq!(
            parse("review the login code"),
            Pick::Default("review the login code".into())
        );
        assert_eq!(
            parse("@review the login code"),
            Pick::Named("review".into(), "the login code".into())
        );
        assert_eq!(
            parse("@explore"),
            Pick::Named("explore".into(), String::new())
        );
        assert_eq!(parse("@ x"), Pick::Default("@ x".into()));
        assert_eq!(at_agent("look @explore"), None);
    }

    #[test]
    fn the_request_round_trips_for_the_front_ends() {
        let text = request(
            "explore",
            "where is the Retry-After header parsed?\nand why",
        );
        assert_eq!(
            hae_protocol::text::person_task(&text),
            Some((
                "explore",
                "where is the Retry-After header parsed?\nand why"
            ))
        );
        assert!(text.starts_with("Run this in the subagent explore and answer from its report:\n"));
    }
}
