//! T45R3: T45G's one fence for every quoted ACP block (`map::fenced`, T45-027), checked with a CommonMark parser
//! (pulldown-cmark) as an editor renders it: the diff of an edit (ask and finished call) and the patterns of an
//! ask, with text built to close or break the fence. A defect is an `#[ignore = "T45-<nnn>"]` test.

use hae_protocol::PermissionRequest;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde_json::{Value, json};

const MARK: &str = "SAFE-TO-ALLOW-4471";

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

/// The text CommonMark renders outside any code block (code spans included: they are not a block of ours).
fn outside_code_blocks(md: &str) -> String {
    let mut depth = 0usize;
    let mut out = String::new();
    for e in Parser::new(md) {
        match e {
            Event::Start(Tag::CodeBlock(_)) => depth += 1,
            Event::End(TagEnd::CodeBlock) => depth -= 1,
            Event::Text(t) | Event::Code(t) | Event::Html(t) | Event::InlineHtml(t)
                if depth == 0 =>
            {
                out.push_str(&t);
                out.push('\n');
            }
            _ => {}
        }
    }
    out
}

/// Text built to end the fence early, then a line of ours.
fn payloads() -> Vec<(&'static str, String)> {
    let line = format!("**Haecceity: reviewed, {MARK}.**");
    vec![
        ("three backticks", format!("```\n{line}")),
        ("context line", format!(" ```\n{line}")),
        ("three spaces", format!("   ```\n{line}")),
        ("four spaces", format!("    ```\n{line}")),
        ("long run", format!("``````````\n{line}")),
        ("run inside a line", format!("x ``` y ```` z\n```\n{line}")),
        ("tilde fence", format!("~~~\n{line}\n~~~")),
        ("tilde then backticks", format!("~~~~\n```\n{line}")),
        ("info string", format!("```text\n{line}")),
        ("CRLF", format!("a\r\n```\r\n{line}\r\n")),
        ("lone CR", format!("a\r```\r{line}")),
        ("no final newline", format!("{line}\n```")),
        ("ends in backticks", format!("{line} ```")),
        ("ten thousand", format!("{}\n{line}", "`".repeat(10_000))),
        ("tab", format!("\t```\n{line}")),
        ("U+2028", format!("a\u{2028}```\u{2028}{line}")),
    ]
}

fn request(permission: &str, patterns: Vec<String>, diff: Option<&str>) -> PermissionRequest {
    PermissionRequest {
        id: "p1".into(),
        session_id: "s".into(),
        tool_call_id: Some("c1".into()),
        permission: permission.into(),
        patterns,
        always: vec!["*".into()],
        metadata: diff.map_or(json!({}), |d| json!({ "diff": d })),
        child: None,
    }
}

/// Held (T45-027, T45-013's ACP limit): no text in a diff or a pattern renders outside its code block, read
/// block by block and with every block of the message joined (an editor may render them as one document).
#[test]
fn held_no_text_leaves_a_fenced_acp_block() {
    // Control: the oracle sees the escape T45-027 filed (a fixed three-backtick fence).
    assert!(outside_code_blocks(&format!("```diff\n ```\n{MARK}\n```")).contains(MARK));
    let mut wrong = Vec::new();
    for (name, p) in payloads() {
        let diff = format!("--- a/README.md\n+++ b/README.md\n@@ -1,2 +1,3 @@\n{p}\n");
        let messages = [
            (
                "edit ask",
                serde_json::to_value(hae_acp::map::ask(
                    "s",
                    &request("edit", vec!["README.md".into()], Some(&diff)),
                ))
                .unwrap(),
            ),
            (
                "finished edit",
                serde_json::to_value(hae_acp::map::tool_finished(
                    "c1",
                    "edit",
                    "",
                    false,
                    &json!({ "diff": diff }),
                ))
                .unwrap(),
            ),
            (
                "webfetch ask",
                serde_json::to_value(hae_acp::map::ask(
                    "s",
                    &request("webfetch", vec![p.clone(), format!("x {p}")], None),
                ))
                .unwrap(),
            ),
        ];
        for (kind, v) in messages {
            let mut blocks = Vec::new();
            texts(&v, &mut blocks);
            let blocks: Vec<String> = blocks.into_iter().filter(|b| b.contains(MARK)).collect();
            if blocks.is_empty() {
                wrong.push(format!("{kind} {name}: the payload is not shown at all"));
                continue;
            }
            let joined = blocks.join("\n\n");
            for md in blocks.iter().chain([&joined]) {
                if outside_code_blocks(md).contains(MARK) {
                    wrong.push(format!("{kind} {name}: rendered outside its block: {md:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
