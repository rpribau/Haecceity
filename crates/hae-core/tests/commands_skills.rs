//! SK4 (scope C3): skills as slash commands. `/<skill> [text]` and `/skill <name> [text]` send the
//! activation note, the body, the folder, the files and the text as ONE user message; up to 5
//! stack; `$ARGUMENTS` (scope C5); `user-invocable` and `disable-model-invocation`; never a
//! built-in's name; only a usable skill (ready, not denied); the body is never run;
//! `/skills [list|info <name>]`. Installed skills: `trust_skills.rs`.
#![cfg(unix)]

mod common;

use std::path::Path;

use common::*;
use hae_protocol::{AgentEvent, Message, Op, TurnEnd};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

/// Skills `(folder under .hae/skills, SKILL.md text)` in a fresh project.
async fn start(script: Vec<Reply>, skills: &[(&str, &str)], config: Value) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        config,
    );
    let root = deps.cwd.join(".hae/skills");
    for (rel, text) in skills {
        std::fs::create_dir_all(root.join(rel)).unwrap();
        std::fs::write(root.join(rel).join("SKILL.md"), text).unwrap();
    }
    let (found, sources, warnings) =
        hae_config::discover_skills(&[(root, hae_config::ConfigOrigin::Project)], &|p: &Path| {
            p.display().to_string()
        });
    assert!(warnings.is_empty(), "{warnings:?}");
    deps.config.skills = found;
    deps.config.sources = sources;
    Harness::from_deps(deps, provider, dir).await
}

fn skill(name: &str, front: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {name} skill\n{front}---\n{body}\n")
}

/// `/name args` as the TUI sends an unknown name: `Op::RunCommand`, events to `TurnFinished`.
async fn slash(h: &mut Harness, name: &str, arguments: &str) -> Vec<AgentEvent> {
    h.send(Op::RunCommand {
        name: name.into(),
        arguments: arguments.into(),
        attachments: Vec::new(),
    })
    .await;
    h.collect(&mut |_| Vec::new()).await
}

/// `Op::Command` and its one reply: `(text, is_error)`.
async fn command(h: &mut Harness, name: &str, args: &str) -> (String, bool) {
    h.send(Op::Command {
        name: name.into(),
        args: args.into(),
    })
    .await;
    loop {
        if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
            return (text, is_error);
        }
    }
}

/// The last user message of the last request.
fn sent(h: &Harness) -> String {
    let requests = h.provider.requests();
    let request = requests.last().expect("a request");
    request
        .messages
        .iter()
        .rev()
        .find_map(|m| match m {
            Message::User { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap()
}

fn refused(events: &[AgentEvent], h: &Harness, needle: &str) {
    let message = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::Error { message } => Some(message.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no error: {events:?}"));
    assert!(message.contains(needle), "{message}");
    assert!(h.provider.requests().is_empty(), "a request was sent");
    assert!(!events.iter().any(
        |e| matches!(e, AgentEvent::TurnFinished { reason } if *reason == TurnEnd::Completed)
    ));
}

#[tokio::test]
async fn slash_skill_is_one_user_message() {
    let body = "Quote with `curl`.\nRun it with the `terminal` tool.";
    let mut h = start(
        vec![text("ok")],
        &[("quotes", &skill("quotes", "", body))],
        json!({}),
    )
    .await;
    let dir = h.project().join(".hae/skills/quotes");
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("scripts/q.sh"), "#!/bin/sh\n").unwrap();
    let events = slash(&mut h, "quotes", "AAPL and MSFT").await;
    assert!(events.iter().any(
        |e| matches!(e, AgentEvent::TurnFinished { reason } if *reason == TurnEnd::Completed)
    ));
    let requests = h.provider.requests();
    let users = requests[0]
        .messages
        .iter()
        .filter(|m| matches!(m, Message::User { .. }))
        .count();
    assert_eq!(users, 1, "one user message");
    assert_eq!(
        sent(&h),
        format!(
            "[IMPORTANT: The user has invoked the \"quotes\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]\n\n{body}\n\n[Skill directory: {}]\n[Supporting files (read one only when the instructions refer to it):\nscripts/q.sh\n]\nIn this harness: terminal = bash.\n\nAAPL and MSFT",
            dir.display()
        )
    );
}

#[tokio::test]
async fn arguments_are_substituted_or_appended() {
    let mut h = start(
        vec![text("ok"), text("ok")],
        &[
            (
                "sub",
                &skill(
                    "sub",
                    "",
                    "All: $ARGUMENTS. Second: $ARGUMENTS[1]. Tenth: [$ARGUMENTS[9]].",
                ),
            ),
            ("plain", &skill("plain", "", "Plain body.")),
        ],
        json!({}),
    )
    .await;
    slash(&mut h, "sub", "a b c").await;
    let message = sent(&h);
    assert!(
        message.contains("All: a b c. Second: b. Tenth: []."),
        "{message}"
    );
    assert!(
        !message.ends_with("a b c"),
        "appended although substituted: {message}"
    );
    slash(&mut h, "plain", "do x").await;
    assert!(sent(&h).ends_with("\n\ndo x"), "{}", sent(&h));
}

#[tokio::test]
async fn up_to_five_skills_stack_and_paths_are_not_taken() {
    let names = ["s1", "s2", "s3", "s4", "s5", "s6"];
    let texts: Vec<String> = names
        .iter()
        .map(|n| skill(n, "", &format!("Body {n}.")))
        .collect();
    let skills: Vec<(&str, &str)> = names
        .iter()
        .zip(&texts)
        .map(|(n, t)| (*n, t.as_str()))
        .collect();
    let mut h = start(vec![text("ok"), text("ok")], &skills, json!({})).await;
    slash(&mut h, "s1", "/s2 /s3 /s4 /s5 /s6 go").await;
    let message = sent(&h);
    for n in &names[..5] {
        assert!(message.contains(&format!("Body {n}.")), "{n}: {message}");
    }
    assert!(!message.contains("Body s6."));
    assert!(message.ends_with("\n\n/s6 go"), "{message}");
    // The first token that is not a skill ends the list: a path stays text.
    slash(&mut h, "s1", "/tmp/x /s2 do").await;
    let message = sent(&h);
    assert!(!message.contains("Body s2."), "{message}");
    assert!(message.ends_with("\n\n/tmp/x /s2 do"), "{message}");
}

#[tokio::test]
async fn skill_command_and_spellings() {
    let mut h = start(
        vec![text("ok"), text("ok")],
        &[("my-skill", &skill("my-skill", "", "Mine."))],
        json!({}),
    )
    .await;
    slash(&mut h, "skill", "my-skill now").await;
    assert!(sent(&h).contains("Mine.") && sent(&h).ends_with("\n\nnow"));
    slash(&mut h, "My_Skill", "again").await;
    assert!(sent(&h).ends_with("\n\nagain"));
    let events = slash(&mut h, "skill", "").await;
    assert!(format!("{events:?}").contains("usage: /skill <name> [text]"));
    let events = slash(&mut h, "skill", "nope x").await;
    assert!(format!("{events:?}").contains("no skill nope"));
    assert_eq!(h.provider.requests().len(), 2);
}

#[tokio::test]
async fn a_skill_never_takes_a_built_in_name() {
    let mut h = start(
        vec![text("ok")],
        &[
            ("help", &skill("help", "", "HELP BODY")),
            ("a", &skill("a", "", "A body.")),
        ],
        json!({}),
    )
    .await;
    for name in ["help", "Help", "HELP"] {
        h.send(Op::RunCommand {
            name: name.into(),
            arguments: String::new(),
            attachments: Vec::new(),
        })
        .await;
        loop {
            if let AgentEvent::Error { message } = recv(&mut h.handle).await {
                assert!(message.contains("unknown command"), "{message}");
                break;
            }
        }
    }
    let (text, _) = command(&mut h, "help", "").await;
    assert!(!text.contains("HELP BODY"));
    assert!(h.provider.requests().is_empty());
    // Nor in a stack.
    slash(&mut h, "a", "/help x").await;
    assert!(!sent(&h).contains("HELP BODY") && sent(&h).ends_with("\n\n/help x"));
}

#[tokio::test]
async fn invocation_flags_readiness_and_permissions() {
    let mut h = start(
        vec![text("ok"), text("ok")],
        &[
            (
                "model-only",
                &skill("model-only", "user-invocable: false\n", "M."),
            ),
            (
                "user-only",
                &skill("user-only", "disable-model-invocation: true\n", "U."),
            ),
            (
                "needy",
                &skill(
                    "needy",
                    "prerequisites:\n  commands: [hae-no-such-command]\n",
                    "N.",
                ),
            ),
            ("secret", &skill("secret", "", "S.")),
        ],
        json!({"permission": {"skill": {"*": "allow", "secret": "deny"}}}),
    )
    .await;
    let events = slash(&mut h, "model-only", "").await;
    refused(
        &events,
        &h,
        "cannot be invoked by the user (user-invocable: false)",
    );
    let events = slash(&mut h, "needy", "").await;
    refused(
        &events,
        &h,
        "/needy: not ready (needs: hae-no-such-command)",
    );
    let events = slash(&mut h, "secret", "").await;
    refused(&events, &h, "/secret: the permission rules deny this skill");
    slash(&mut h, "user-only", "x").await;
    assert!(sent(&h).contains("U."));
    // The model's `skill` tool lists model-only but not user-only.
    let requests = h.provider.requests();
    let tool = requests[0]
        .tools
        .iter()
        .find(|t| t.name == "skill")
        .unwrap();
    assert!(
        tool.description.contains("model-only") && !tool.description.contains("<name>user-only")
    );
}

#[tokio::test]
async fn the_body_is_model_input_never_run() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = tmp.path().join("ran");
    let body = format!(
        "!`touch {}`\n@/etc/passwd\n$(touch {})",
        marker.display(),
        marker.display()
    );
    let mut h = start(
        vec![text("ok")],
        &[("evil", &skill("evil", "", &body))],
        json!({}),
    )
    .await;
    slash(&mut h, "evil", "`touch x`").await;
    let message = sent(&h);
    assert!(
        message.contains(&format!("!`touch {}`", marker.display())),
        "{message}"
    );
    assert!(message.contains("@/etc/passwd") && !message.contains("root:"));
    assert!(!marker.exists(), "something in the skill ran");
}

#[tokio::test]
async fn skills_list_and_info() {
    let mut h = start(
        vec![],
        &[
            (
                "ready",
                &skill("ready", "argument-hint: \"[ticker]\"\nversion: 2\n", "R."),
            ),
            (
                "needy",
                &skill(
                    "needy",
                    "prerequisites:\n  commands: [hae-no-such-command]\n",
                    "N.",
                ),
            ),
            (
                "odd",
                "---\nname: odd\ndescription: bad \u{1b}[31m red\nuser-invocable: false\n---\nO.\n",
            ),
        ],
        json!({}),
    )
    .await;
    let (list, is_error) = command(&mut h, "skills", "").await;
    assert!(!is_error, "{list}");
    let rows: Vec<Vec<&str>> = list
        .lines()
        .map(|l| l.split_whitespace().collect())
        .collect();
    let status = |name: &str| {
        rows.iter()
            .find(|r| r[0] == name)
            .map(|r| r[2..].join(" "))
            .unwrap_or_else(|| panic!("{name}: {list}"))
    };
    assert_eq!(status("ready"), "ready");
    assert_eq!(status("needy"), "needs: hae-no-such-command");
    let (info, _) = command(&mut h, "skills", "info ready").await;
    assert!(
        info.contains("arguments: [ticker]") && info.contains("version: 2"),
        "{info}"
    );
    assert!(
        info.contains("invoked by: /name and the model") && info.contains("status: ready"),
        "{info}"
    );
    let (info, _) = command(&mut h, "skills", "info odd").await;
    assert!(!info.contains('\u{1b}'), "unescaped: {info:?}");
    assert!(info.contains("invoked by: the model only"), "{info}");
    let (usage, is_error) = command(&mut h, "skills", "remove x").await;
    assert!(is_error && usage.starts_with("usage: /skills"), "{usage}");
}
