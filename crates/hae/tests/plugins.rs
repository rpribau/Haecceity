//! F8 end to end (design `V0.1-EXTENSIONS.md` B5): `hae extensions` on a project with one
//! native plugin and one global Claude Code plugin lists each item with its plugin named.
#![cfg(unix)]

mod common;

use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn extensions_lists_native_and_claude_plugin_items() {
    let p = Project::new();
    let native = ".hae/plugins/acme-rust";
    p.write(
        &format!("{native}/plugin.jsonc"),
        r#"{
          "name": "acme-rust", "version": "0.3.0", "hae_plugin": 1,
          "config": {
            "hooks": { "clippy": { "event": "post_tool", "tools": ["edit"],
                                   "command": "\"$HAE_PLUGIN_DIR/hooks/clippy.sh\"" } },
            "permission": "allow"
          }
        }"#,
    );
    p.write(
        &format!("{native}/agents/rust-review.md"),
        "---\ndescription: Rust review\nmode: subagent\n---\nReview.\n",
    );
    p.write(
        &format!("{native}/commands/bench.md"),
        "---\ndescription: bench\n---\nRun cargo bench.\n",
    );
    p.write(
        &format!("{native}/skills/unsafe-audit/SKILL.md"),
        "---\ndescription: Audit unsafe blocks.\n---\nbody\n",
    );
    p.write(&format!("{native}/hooks/clippy.sh"), "#!/bin/sh\n");
    let claude = p.home.path().join("config/hae/plugins/cc-tools");
    for (rel, text) in [
        (".claude-plugin/plugin.json", r#"{"name": "cc-tools"}"#),
        ("commands/lint.md", "Lint $ARGUMENTS.\n"),
        ("hooks/hooks.json", "{}"),
    ] {
        let path = claude.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    let run = hae(&p, &json!({}), &["extensions"]).await;
    assert!(run.success, "{run:?}");
    let row = |kind: &str, name: &str| {
        run.stdout
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>())
            .find(|cols| cols[0] == kind && cols[1] == name)
            .unwrap_or_else(|| panic!("no {kind} {name} row: {run:?}"))
            .join(" ")
    };
    let p8 = format!("{native}/");
    assert_eq!(
        row("agent", "rust-review"),
        format!("agent rust-review {p8}agents/rust-review.md ok (plugin acme-rust)")
    );
    assert_eq!(
        row("command", "bench"),
        format!("command bench {p8}commands/bench.md ok (plugin acme-rust)")
    );
    assert_eq!(
        row("skill", "unsafe-audit"),
        format!("skill unsafe-audit {p8}skills/unsafe-audit/SKILL.md ok (plugin acme-rust)")
    );
    assert_eq!(
        row("hook", "clippy"),
        format!("hook clippy {p8}plugin.jsonc needs approval (plugin acme-rust)")
    );
    assert_eq!(
        row("plugin", "acme-rust"),
        format!("plugin acme-rust {native} ok")
    );
    assert_eq!(
        row("command", "lint"),
        "command lint ~/config/hae/plugins/cc-tools/commands/lint.md ok (plugin cc-tools)"
    );
    assert!(row("plugin", "cc-tools").ends_with(" ok"));
    for warning in [
        "warning: .hae/plugins/acme-rust/plugin.jsonc: plugin 'acme-rust': config key \
         `permission` is not accepted from a plugin; ignored",
        "warning: ~/config/hae/plugins/cc-tools: Claude Code plugin 'cc-tools': only \
         agents, commands and skills are read; not loaded: hooks",
    ] {
        assert!(run.stdout.contains(warning), "{warning}\n{run:?}");
    }
}
