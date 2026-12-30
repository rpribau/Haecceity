//! Catalog types a front end lists (UI1a; `docs/design/WIRE-V1.md` §5): the model picker's rows,
//! the wire form of a slash command, the agents and saved sessions. Data only; the host builds
//! them (UI1b).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::{Busy, CommandDef, Group, Run};

/// One row of the model picker; the host (`hae_host::model_choices`) builds them from the
/// provider's model table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ModelChoice {
    pub id: String,
    /// The provider id that serves it (`nvidia`, `openrouter`, a `providers` key; UI1b).
    pub provider: String,
    /// 0 when unknown (a configured model not in the table).
    pub context_window: u64,
    pub reasoning: bool,
    /// The budgets measured to work on this model (`ModelInfo::verified_budgets`).
    pub verified_budgets: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What a person reads (`Sonnet 5.5`, `nemotron-3-ultra-550b-a55b`); the provider is the
    /// group. Absent: the id. The id stays what is sent, saved and typed (UIB1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Other ids that select this same row (`claude-subscription/sonnet`), so a config that
    /// names an alias still finds its row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// 0.3.2: whether the model reads pictures. Absent: not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<bool>,
}

impl ModelChoice {
    /// The name a person reads.
    pub fn shown(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// Whether `id` is this row's id or one of its aliases.
    pub fn answers_to(&self, id: &str) -> bool {
        self.id == id || self.aliases.iter().any(|a| a == id)
    }
}

/// Where a slash command comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CommandSource {
    Builtin,
    /// A command file (`commands/*.md`) or a config `command` entry.
    Custom,
    /// A ready skill invoked as `/name`.
    Skill,
}

/// A slash command as the wire lists it (the TUI keeps its own smaller row type).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct CommandInfo {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub summary: String,
    /// Shown after the name (`[id]`, `<text>`); empty when it takes none.
    #[serde(default)]
    pub args: String,
    pub takes_args: bool,
    pub group: Group,
    pub run: Run,
    pub source: CommandSource,
    /// Defined by a project layer.
    #[serde(default)]
    pub project: bool,
    pub busy: Busy,
    #[serde(default)]
    pub hidden: bool,
    /// 0.3.2: a prompt snippet of the person (`snippets/<name>.md`): text only, no program.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snippet: bool,
}

impl CommandInfo {
    /// A built-in's row.
    pub fn builtin(def: &CommandDef) -> Self {
        Self {
            name: def.name.to_owned(),
            aliases: def.aliases.iter().map(|a| (*a).to_owned()).collect(),
            summary: def.summary.to_owned(),
            args: def.args.to_owned(),
            takes_args: def.takes_args,
            group: def.group,
            run: def.run,
            source: CommandSource::Builtin,
            project: false,
            busy: def.busy,
            hidden: def.hidden,
            snippet: false,
        }
    }
}

/// A primary agent the user can switch to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AgentInfo {
    pub name: String,
    /// The model it pins, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A subagent the person can start with `/task @name` or `@name` (SA7c, the `@` list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SubagentInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The model it pins, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// One of the harness's own agents (`explore`), not the person's or a project's.
    #[serde(default)]
    pub built_in: bool,
    #[serde(default)]
    pub read_only: bool,
    /// The project folder has a file or folder of this name: a typed `@name` refers to it and only
    /// `/task @name` runs the subagent (SUBAGENTS §8.2).
    #[serde(default)]
    pub file: bool,
}

/// A saved session as the wire lists it (`session/list`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SessionSummary {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_ms: u64,
    pub created_ms: u64,
    pub model: String,
    /// At most 120 characters, already passed through [`crate::visible`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_prompt: Option<String>,
    /// The slot that has this session open, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_slot: Option<String>,
    /// 0.3.2: what a live chat does now. Absent: at rest, not live, or an older host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ChatState>,
}

/// The dot beside a chat in the sidebar (SIDEBAR.md §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ChatState {
    /// An ask waits for the person.
    Waiting,
    Running,
    /// Its last turn failed; gone once the chat closes.
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wire_shapes_round_trip() {
        let def = CommandDef {
            name: "resume",
            aliases: &["continue"],
            summary: "s",
            args: "[n]",
            takes_args: true,
            ..CommandDef::DEFAULT
        };
        let info = CommandInfo::builtin(&def);
        let value = serde_json::to_value(&info).unwrap();
        assert_eq!(
            value,
            json!({
                "name": "resume", "aliases": ["continue"], "summary": "s", "args": "[n]",
                "takes_args": true, "group": "session", "run": "engine", "source": "builtin",
                "project": false, "busy": "wait", "hidden": false
            })
        );
        assert_eq!(serde_json::from_value::<CommandInfo>(value).unwrap(), info);
        let session = SessionSummary {
            id: "ses_1".into(),
            title: None,
            updated_ms: 2,
            created_ms: 1,
            model: "m".into(),
            first_prompt: None,
            live_slot: None,
            state: None,
        };
        let value = serde_json::to_value(&session).unwrap();
        assert_eq!(
            value,
            json!({ "id": "ses_1", "updated_ms": 2, "created_ms": 1, "model": "m" })
        );
        assert_eq!(
            serde_json::from_value::<SessionSummary>(value).unwrap(),
            session
        );
        let agent: AgentInfo = serde_json::from_value(json!({ "name": "build" })).unwrap();
        assert_eq!(agent.model, None);
    }
}
