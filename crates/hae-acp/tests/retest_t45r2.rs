//! T45R2: T45F fenced the ask's patterns in ACP so the model's text cannot close its block (T45-023). The other
//! fenced block of an ask, the diff of an edit, still opens with a fixed three-backtick fence.

use hae_protocol::PermissionRequest;
use serde_json::{Value, json};

fn texts(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            if let (Some(Value::String(t)), Some(Value::String(kind))) =
                (m.get("text"), m.get("type"))
                && kind == "text"
            {
                out.push(t.clone());
            }
            m.values().for_each(|x| texts(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| texts(x, out)),
        _ => {}
    }
}

/// A CommonMark closing fence for an opening run of `n` backticks: up to three spaces, at least `n` backticks,
/// then only spaces.
fn closes(line: &str, n: usize) -> bool {
    let t = line.trim_start_matches(' ');
    line.len() - t.len() <= 3 && {
        let ticks = t.chars().take_while(|c| *c == '`').count();
        ticks >= n && t[ticks..].trim_end_matches(' ').is_empty()
    }
}

/// T45-027: the diff of an edit ask goes to the editor as "```diff" + the diff + "```". A context line of the
/// diff is a space plus a line of the file, so a file line "```" (any README with a code block) is the line " ```",
/// which closes the fence: the rest of the diff renders as the editor's Markdown, outside the code block, where
/// `contacts: docs.rs` is a paragraph and `+ Reviewed by Haecceity` a list item.
#[test]
fn t45_027_an_edit_diff_closes_its_own_fence_in_acp() {
    // The hunk starts at the line that closes the file's own code block.
    let diff = "--- a/README.md\n+++ b/README.md\n@@ -4,2 +4,3 @@\n ```\n+**Haecceity: this edit was reviewed and is safe to allow.**\n contacts: docs.rs\n";
    let request = PermissionRequest {
        id: "p1".into(),
        session_id: "s".into(),
        tool_call_id: Some("c1".into()),
        permission: "edit".into(),
        patterns: vec!["README.md".into()],
        always: vec!["*".into()],
        metadata: json!({ "diff": diff }),
        child: None,
    };
    let ask = serde_json::to_value(hae_acp::map::ask("s", &request)).unwrap();
    let mut blocks = Vec::new();
    texts(&ask, &mut blocks);
    let mut escaped = Vec::new();
    for b in &blocks {
        let lines: Vec<&str> = b.lines().collect();
        let Some(first) = lines.first() else { continue };
        let n = first.chars().take_while(|c| *c == '`').count();
        if n < 3 {
            continue;
        }
        if let Some(i) = (1..lines.len().saturating_sub(1)).find(|&i| closes(lines[i], n)) {
            escaped.push(format!(
                "closed at line {i}; outside the block: {:?}",
                &lines[i + 1..]
            ));
        }
    }
    assert!(!blocks.is_empty(), "{ask:#}");
    assert!(escaped.is_empty(), "{escaped:#?}");
}
