//! hermes-agent skills in the `skill` tool (research `hermes-agent.md` §3.3-3.4, packages SK1
//! and SK3): the tool-name block, `${HERMES_SKILL_DIR}`/`${HERMES_SESSION_ID}`, the
//! `~/.hermes/skills/` rewrite, the 160-character index cut and the 12-skill index with `query`;
//! SK2: only ready skills are offered, and `BUILTIN_TOOLS` matches the registry.

mod common;

use std::path::Path;

use common::*;
use hae_provider::ChatRequest;
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

/// Skills `(dir under .hae/skills, SKILL.md text)` in a fresh project.
async fn start(script: Vec<Reply>, skills: &[(&str, String)]) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(script);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    let root = deps.cwd.join(".hae/skills");
    for (rel, text) in skills {
        std::fs::create_dir_all(root.join(rel)).unwrap();
        std::fs::write(root.join(rel).join("SKILL.md"), text).unwrap();
    }
    let (found, _, warnings) =
        hae_config::discover_skills(&[(root, hae_config::ConfigOrigin::Project)], &|p: &Path| {
            p.display().to_string()
        });
    assert!(warnings.is_empty(), "{warnings:?}");
    deps.config.skills = found;
    Harness::from_deps(deps, provider, dir).await
}

fn skill(name: &str, description: &str, body: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: {description}\nversion: 1.0.0\nauthor: X\nplatforms: [linux, macos]\n---\n{body}\n"
    )
}

fn tool(request: &ChatRequest) -> &hae_protocol::ToolDefinition {
    request.tools.iter().find(|t| t.name == "skill").unwrap()
}

fn call(id: &str, args: Value) -> Reply {
    calls(&[(id, "skill", &args.to_string())])
}

/// The output of the tool result for `id` in the second request.
fn result(h: &Harness, id: &str) -> String {
    let requests = h.provider.requests();
    tool_results(&requests[1])
        .into_iter()
        .find(|(call, _)| call == id)
        .unwrap()
        .1
}

#[tokio::test]
async fn hermes_names_and_paths_are_mapped() {
    // `clarify` maps to `ask_user`, which a headless request does not offer: not named.
    let body = "Run it with the `terminal` tool, read with read_file(path), and `patch` it. Or `clarify`.\n\
                Script: python ~/.hermes/skills/finance/quotes/scripts/q.py --x\n\
                Other: ${HERMES_SKILL_DIR}/ref.md and $HERMES_HOME/skills/helper/run.sh\n\
                Unknown: ~/.hermes/skills/other/gone/x.py; session ${HERMES_SESSION_ID}.\n\
                A terminal word alone is prose.";
    let mut h = start(
        vec![call("c1", json!({"name": "quotes"})), text("done")],
        &[
            ("finance/quotes", skill("quotes", "Stock quotes.", body)),
            ("helper", skill("helper", "Helps.", "Help.")),
        ],
    )
    .await;
    h.turn("go").await;
    let root = h.project().join(".hae/skills");
    let (quotes, helper) = (root.join("finance/quotes"), root.join("helper"));
    let (quotes, helper) = (quotes.display(), helper.display());
    let output = result(&h, "c1");
    let session = output
        .split("session ")
        .nth(1)
        .and_then(|s| s.split('.').next())
        .unwrap();
    assert!(session.starts_with("ses_"), "{output}");
    assert_eq!(
        output,
        format!(
            "<skill name=\"quotes\" dir=\"{quotes}\">\nRun it with the `terminal` tool, read with read_file(path), and `patch` it. Or `clarify`.\n\
             Script: python {quotes}/scripts/q.py --x\n\
             Other: {quotes}/ref.md and {helper}/run.sh\n\
             Unknown: ~/.hermes/skills/other/gone/x.py; session {session}.\n\
             A terminal word alone is prose.\n</skill>\n\
             In this harness: terminal = bash; read_file = read; patch = edit."
        )
    );
}

#[tokio::test]
async fn plain_skill_gets_no_block() {
    let mut h = start(
        vec![call("c1", json!({"name": "plain"})), text("done")],
        &[("plain", skill("plain", "Plain.", "Use the terminal."))],
    )
    .await;
    h.turn("go").await;
    assert!(!result(&h, "c1").contains("In this harness"));
}

#[tokio::test]
async fn index_cuts_descriptions_at_160() {
    let long = "d".repeat(300);
    let mut h = start(vec![text("hi")], &[("long", skill("long", &long, "b"))]).await;
    h.turn("hello").await;
    let requests = h.provider.requests();
    let description = &tool(&requests[0]).description;
    assert!(
        description.contains(&format!("<description>{}…</description>", "d".repeat(160))),
        "{description}"
    );
}

#[tokio::test]
async fn over_twelve_skills_the_rest_are_searched() {
    let skills: Vec<(String, String)> = (0..15)
        .map(|i| {
            let name = format!("s{i:02}");
            let description = match i {
                13 => "Deploy containers to the cluster.".to_owned(),
                14 => "Rotate the cluster certificates.".to_owned(),
                _ => format!("Skill {i}."),
            };
            (name.clone(), skill(&name, &description, "body"))
        })
        .collect();
    let skills: Vec<(&str, String)> = skills
        .iter()
        .map(|(n, t)| (n.as_str(), t.clone()))
        .collect();
    let mut h = start(
        vec![call("c1", json!({"query": "cluster deploy"})), text("done")],
        &skills,
    )
    .await;
    h.turn("go").await;
    let requests = h.provider.requests();
    let definition = tool(&requests[0]);
    assert!(definition.description.contains("<name>s11</name>"));
    assert!(!definition.description.contains("<name>s12</name>"));
    assert!(
        definition
            .description
            .contains("\n3 more skills are not listed")
    );
    assert!(
        definition.parameters["properties"]["name"]
            .get("enum")
            .is_none()
    );
    assert_eq!(
        result(&h, "c1"),
        "<available_skills>\n<skill><name>s13</name><description>Deploy containers to the cluster.</description></skill>\n<skill><name>s14</name><description>Rotate the cluster certificates.</description></skill>\n</available_skills>"
    );
}

#[test]
fn builtin_tools_match_the_registry() {
    let mut names: Vec<String> = ToolRegistry::with_builtins()
        .definitions(&|_| true)
        .into_iter()
        .map(|t| t.name)
        .collect();
    // Core registers these (the web tools need the process's engine, WE9).
    names.extend(["ask_user", "skill", "task", "web_search", "webfetch"].map(str::to_owned));
    names.sort();
    assert_eq!(names, hae_config::BUILTIN_TOOLS);
}

#[tokio::test]
async fn only_ready_skills_are_offered() {
    let other = if std::env::consts::OS == "linux" {
        "windows"
    } else {
        "linux"
    };
    let gated = |requires: &str| {
        format!(
            "---\ndescription: d\nmetadata:\n  hermes:\n    requires_toolsets: [{requires}]\n---\nb\n"
        )
    };
    let mut h = start(
        vec![text("hi")],
        &[
            ("ready", gated("terminal")),
            ("board", gated("kanban")),
            (
                "elsewhere",
                format!("---\ndescription: d\nplatforms: [{other}]\n---\nb\n"),
            ),
            (
                "no-cli",
                "---\ndescription: d\nprerequisites:\n  commands: [hae-no-such-command]\n---\nb\n"
                    .to_owned(),
            ),
        ],
    )
    .await;
    h.turn("hello").await;
    let requests = h.provider.requests();
    assert_eq!(
        tool(&requests[0]).parameters["properties"]["name"]["enum"],
        json!(["ready"])
    );
}
