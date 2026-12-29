//! `/retry` (docs/design/REWIND.md D11, D12): take back the last answer and ask again. The engine
//! runs it itself (`run/going_back.rs`), as the other commands that go back.

use hae_protocol::RewindPlan;
use hae_protocol::commands::CommandDef;

use super::Builtin;
use super::rewind::{DEF, count, engine_only};

pub(super) const COMMAND: Builtin = Builtin {
    def: CommandDef {
        name: "retry",
        summary: "take back the last answer and ask again",
        args: "[--yes]",
        ..DEF
    },
    run: Some(engine_only),
};

/// The command that started the turn is not there any more.
pub(crate) fn gone(name: &str) -> String {
    format!(
        "/retry: the command /{} that started this turn is no longer there. /undo it and run what \
         you want.",
        hae_protocol::visible(name)
    )
}

/// What the turn did that asking again may do again: the sentence and the reply's `ask`. `None`:
/// nothing but edits, which are put back.
pub(crate) fn ask(plan: &RewindPlan) -> Option<(String, serde_json::Value)> {
    // A subagent's commands are among the turn's where the trace has them.
    let children = match plan.by_commands.watched {
        true => 0,
        false => plan.children,
    };
    let mut ran = Vec::new();
    if plan.commands_count > 0 {
        ran.push(count(plan.commands_count, "command"));
    }
    if children > 0 {
        ran.push(count(children, "subagent"));
    }
    let mut outside: Vec<&str> = (plan.outside.iter())
        .map(|o| o.server.as_deref().unwrap_or(&o.tool))
        .collect();
    outside.dedup();
    let mut did = Vec::new();
    if !ran.is_empty() {
        did.push(format!("ran {}", ran.join(" and ")));
    }
    if !outside.is_empty() {
        did.push(format!("reached {}", outside.join(", ")));
    }
    if did.is_empty() {
        return None;
    }
    let mut ask = serde_json::json!({ "commands": plan.commands_count, "outside": outside });
    if children > 0 {
        ask["subagents"] = children.into();
    }
    let said = format!(
        "This turn {}. Asking again may do that again. /retry --yes asks again.",
        did.join(" and ")
    );
    Some((said, ask))
}

#[cfg(test)]
mod tests {
    use hae_protocol::{OutsideCalls, RewindTurn, SeenChanged};

    use super::*;

    fn plan(
        commands: u32,
        children: u32,
        watched: bool,
        outside: &[(Option<&str>, &str)],
    ) -> RewindPlan {
        RewindPlan {
            turn: RewindTurn {
                n: 1,
                message: 0,
                is: String::new(),
                hidden: false,
                prompt: String::new(),
                at: None,
                edits: 2,
                commands,
                outside: outside.len() as u32,
                kept: true,
            },
            turns: 1,
            back: Vec::new(),
            changed: Vec::new(),
            left: Vec::new(),
            more: [0; 3],
            by_commands: SeenChanged {
                paths: Vec::new(),
                count: 0,
                cut: false,
                watched,
            },
            commands: Vec::new(),
            commands_count: commands,
            commits: Vec::new(),
            outside: (outside.iter())
                .map(|(server, tool)| OutsideCalls {
                    server: server.map(str::to_owned),
                    tool: (*tool).to_owned(),
                    calls: 1,
                })
                .collect(),
            children,
            running: false,
            record: None,
            lost_attachments: 0,
            force: String::new(),
        }
    }

    #[test]
    fn what_the_turn_did_is_asked_about() {
        assert_eq!(ask(&plan(0, 1, true, &[])), None);
        let linear = Some("linear");
        let (text, data) = ask(&plan(3, 0, true, &[(linear, "a"), (linear, "b")])).unwrap();
        assert_eq!(
            text,
            "This turn ran 3 commands and reached linear. Asking again may do that again. \
             /retry --yes asks again."
        );
        assert_eq!(
            data,
            serde_json::json!({"commands": 3, "outside": ["linear"]})
        );
        // Without the trace nothing says what a subagent did.
        let (text, data) = ask(&plan(0, 1, false, &[(None, "tool")])).unwrap();
        assert!(
            text.starts_with("This turn ran 1 subagent and reached tool."),
            "{text}"
        );
        assert_eq!(data["subagents"], 1);
    }
}
