//! Re-test of the T1/T2 fixes (docs/bugs/T3-summary.md): cases next to each reported one.
//! Tests that fail because of a new defect are ignored with their T3 id.
#![cfg(unix)]

mod common;

use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

use common::{Fixture, read};
use futures::future::BoxFuture;
use hae_tools::builtin::{BashTool, EditTool, GrepTool, ReadTool, WriteTool};
use hae_tools::{PermissionAsk, PermissionGate, ToolError};
use serde_json::json;
use std::sync::Arc;

/// Permission patterns of a `bash` call. The `bash` ask is rejected, so nothing runs.
async fn bash_patterns(command: &str) -> Vec<String> {
    let fx = Fixture::new();
    fx.gate.reject.lock().unwrap().push("bash".into());
    let _ = fx.run(&BashTool, json!({ "command": command })).await;
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    asks[0].patterns.clone()
}

// ---- T1-001: bash permission splitting ----

#[tokio::test]
async fn bash_splits_every_operator_around_a_background_job() {
    let cases: &[(&str, &[&str])] = &[
        ("a; b & c", &["a", "b", "c"]),
        ("a | b & c", &["a", "b", "c"]),
        ("a && b & c || d", &["a", "b", "c", "d"]),
        ("a &\nb", &["a", "b"]),
        ("a&b", &["a", "b"]),
        ("echo \"x & y\" & touch z", &["echo \"x & y\"", "touch z"]),
        ("echo 'x & y' & touch z", &["echo 'x & y'", "touch z"]),
        ("a 2>&1 | b", &["a 2>&1", "b"]),
        ("a >&2 & b", &["a >&2", "b"]),
        ("a &>> log & b", &["a &>> log", "b"]),
        ("a <&3 & b", &["a <&3", "b"]),
        ("a 2>&1& b", &["a 2>&1", "b"]),
        ("a |& b & c", &["a", "b", "c"]),
    ];
    for (command, want) in cases {
        assert_eq!(bash_patterns(command).await, *want, "{command}");
    }
}

#[tokio::test]
async fn bash_subshell_is_not_hidden_behind_an_allowed_prefix() {
    // The subshell's command is its own pattern; it never joins the previous command's pattern.
    assert_eq!(
        bash_patterns("git status & (touch x)").await,
        ["git status", "touch x"]
    );
    assert_eq!(
        bash_patterns("git status; (touch x) &").await,
        ["git status", "touch x"]
    );
}

/// T3-001: in a shell, `\` is literal inside single quotes, so `'a\'` is a complete word. The
/// splitter treats it as an escape, never closes the quote and merges the rest into one pattern.
#[tokio::test]
async fn bash_backslash_inside_single_quotes_does_not_hide_a_command() {
    assert_eq!(
        bash_patterns(r"git status 'a\' ; touch pwned").await,
        [r"git status 'a\'", "touch pwned"]
    );
    assert_eq!(
        bash_patterns(r"echo '\' & touch pwned").await,
        [r"echo '\'", "touch pwned"]
    );
}

/// T3-001 at the shell: the merged pattern really runs the second command.
#[tokio::test]
async fn bash_single_quote_backslash_runs_the_hidden_command() {
    let fx = Fixture::new();
    fx.run(&BashTool, json!({ "command": r"echo 'a\' ; touch pwned" }))
        .await
        .unwrap();
    assert!(fx.path("pwned").exists());
}

// ---- T1-002 / T1-003: protected files and symlinks ----

/// T3-002: `read` deny rules are matched on the path as written, so a symlink to `.env`
/// reads it under the link's own name.
#[tokio::test]
async fn read_through_symlink_asks_with_the_target_path() {
    let fx = Fixture::new();
    fx.write(".env", "key=secret\n");
    symlink(fx.path(".env"), fx.path("notes.txt")).unwrap();
    let _ = fx.run(&ReadTool, json!({ "filePath": "notes.txt" })).await;
    let patterns: Vec<String> = fx
        .gate
        .asks()
        .into_iter()
        .filter(|a| a.permission == "read")
        .flat_map(|a| a.patterns)
        .collect();
    assert!(patterns.iter().any(|p| p.ends_with(".env")), "{patterns:?}");
}

/// T3-002 via `grep` on the link itself.
#[tokio::test]
async fn grep_through_symlink_asks_with_the_target_path() {
    let fx = Fixture::new();
    fx.write(".env", "key=secret\n");
    symlink(fx.path(".env"), fx.path("notes.txt")).unwrap();
    let _ = fx
        .run(
            &GrepTool,
            json!({ "pattern": "secret", "path": "notes.txt" }),
        )
        .await;
    let patterns: Vec<String> = fx
        .gate
        .asks()
        .into_iter()
        .filter(|a| a.permission == "read")
        .flat_map(|a| a.patterns)
        .collect();
    assert!(patterns.iter().any(|p| p.ends_with(".env")), "{patterns:?}");
}

#[tokio::test]
async fn grep_walk_skips_symlinked_files() {
    let fx = Fixture::new();
    fx.write("secret.env", "key=secret\n");
    symlink(fx.path("secret.env"), fx.path("notes.txt")).unwrap();
    fx.gate.reject.lock().unwrap().push("read".into());
    let out = fx
        .run(
            &GrepTool,
            json!({ "pattern": "secret", "include": "*.txt" }),
        )
        .await
        .unwrap();
    assert!(!out.output.contains("key=secret"), "{}", out.output);
}

/// Denies any ask with a pattern ending in `suffix`, as a `… <suffix>: deny` rule would.
struct DenySuffix(&'static str);

impl PermissionGate for DenySuffix {
    fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        let hit = request
            .patterns
            .iter()
            .find(|p| p.ends_with(self.0))
            .cloned();
        Box::pin(async move {
            match hit {
                Some(pattern) => Err(ToolError::PermissionDenied {
                    permission: request.permission,
                    pattern,
                }),
                None => Ok(()),
            }
        })
    }
}

fn deny_suffix(fx: &mut Fixture, suffix: &'static str) {
    fx.ctx.permissions = Arc::new(DenySuffix(suffix));
}

/// T3-002: a `read *.env: deny` rule also covers a link to `.env` under another name.
#[tokio::test]
async fn read_of_a_link_to_env_is_denied_by_the_env_rule() {
    let mut fx = Fixture::new();
    fx.write(".env", "key=secret\n");
    symlink(fx.path(".env"), fx.path("notes.txt")).unwrap();
    deny_suffix(&mut fx, ".env");
    let res = fx.run(&ReadTool, json!({ "filePath": "notes.txt" })).await;
    assert!(
        matches!(res, Err(ToolError::PermissionDenied { .. })),
        "{res:?}"
    );
}

/// T3-002 adjacent: a grep of the link finds nothing in `.env`, and `edit` cannot write it.
#[tokio::test]
async fn grep_and_edit_through_a_link_to_env_are_denied() {
    let mut fx = Fixture::new();
    fx.write(".env", "key=secret\n");
    symlink(fx.path(".env"), fx.path("notes.txt")).unwrap();
    deny_suffix(&mut fx, ".env");
    let out = fx
        .run(
            &GrepTool,
            json!({ "pattern": "secret", "path": "notes.txt" }),
        )
        .await
        .unwrap();
    assert!(!out.output.contains("secret"), "{}", out.output);
    let res = fx
        .run(
            &EditTool,
            json!({ "filePath": "notes.txt", "oldString": "secret", "newString": "x" }),
        )
        .await;
    assert!(
        matches!(res, Err(ToolError::PermissionDenied { .. })),
        "{res:?}"
    );
    assert_eq!(read(&fx.path(".env")), "key=secret\n");
}

/// T3-002 adjacent: a deny on the link's own name denies the read, even though the target is
/// an ordinary file (both spellings are asked).
#[tokio::test]
async fn a_deny_on_the_link_name_denies_the_target() {
    let mut fx = Fixture::new();
    fx.write("plain.txt", "hello\n");
    symlink(fx.path("plain.txt"), fx.path("alias.txt")).unwrap();
    deny_suffix(&mut fx, "alias.txt");
    let res = fx.run(&ReadTool, json!({ "filePath": "alias.txt" })).await;
    assert!(
        matches!(res, Err(ToolError::PermissionDenied { .. })),
        "{res:?}"
    );
    let ok = fx.run(&ReadTool, json!({ "filePath": "plain.txt" })).await;
    assert!(ok.is_ok(), "{ok:?}");
}

/// T3-002 adjacent: a write through a dangling link creates the link's target, so the target's
/// name is asked and a `.env` deny stops it.
#[tokio::test]
async fn write_through_a_dangling_link_to_env_is_denied() {
    let mut fx = Fixture::new();
    symlink(fx.path(".env"), fx.path("notes.txt")).unwrap();
    deny_suffix(&mut fx, ".env");
    let res = fx
        .run(
            &WriteTool,
            json!({ "filePath": "notes.txt", "content": "k=v\n" }),
        )
        .await;
    assert!(
        matches!(res, Err(ToolError::PermissionDenied { .. })),
        "{res:?}"
    );
    assert!(!fx.path(".env").exists());
}

/// T3-002 adjacent: a grep through a symlinked directory is asked with the directory's real files.
#[tokio::test]
async fn grep_through_a_symlinked_directory_is_denied_for_the_real_name() {
    let mut fx = Fixture::new();
    fx.write("vault/key.env", "secret=1\n");
    symlink(fx.path("vault"), fx.path("docs")).unwrap();
    // Only the resolved spelling ends in `vault/key.env`; the name under `docs/` does not.
    deny_suffix(&mut fx, "vault/key.env");
    let out = fx
        .run(&GrepTool, json!({ "pattern": "secret", "path": "docs" }))
        .await
        .unwrap();
    assert!(!out.output.contains("secret=1"), "{}", out.output);
}

fn external_asks(fx: &Fixture) -> usize {
    fx.gate
        .permissions()
        .iter()
        .filter(|p| *p == "external_directory")
        .count()
}

#[tokio::test]
async fn symlink_chain_out_of_the_project_asks_external_directory() {
    let fx = Fixture::new();
    let outside = fx.tmp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("s.txt"), "x").unwrap();
    symlink(&outside, fx.path("hop2")).unwrap();
    symlink(fx.path("hop2"), fx.path("hop1")).unwrap();
    let _ = fx.run(&ReadTool, json!({ "filePath": "hop1/s.txt" })).await;
    assert_eq!(external_asks(&fx), 1);
}

#[tokio::test]
async fn write_of_a_new_file_through_an_outside_link_asks_external_directory() {
    let fx = Fixture::new();
    let outside = fx.tmp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    symlink(&outside, fx.path("out")).unwrap();
    fx.gate
        .reject
        .lock()
        .unwrap()
        .push("external_directory".into());
    let res = fx
        .run(
            &WriteTool,
            json!({ "filePath": "out/new/deep.txt", "content": "x" }),
        )
        .await;
    assert!(res.is_err(), "{res:?}");
    assert!(!outside.join("new").exists());
}

#[tokio::test]
async fn dangling_link_to_the_outside_asks_external_directory() {
    let fx = Fixture::new();
    let target = fx.tmp.path().join("missing.txt");
    symlink(&target, fx.path("dl")).unwrap();
    fx.gate
        .reject
        .lock()
        .unwrap()
        .push("external_directory".into());
    let res = fx
        .run(&WriteTool, json!({ "filePath": "dl", "content": "x" }))
        .await;
    assert!(res.is_err(), "{res:?}");
    assert!(!target.exists());
}

#[tokio::test]
async fn symlinked_project_root_is_not_external() {
    let mut fx = Fixture::new();
    fx.write("a.txt", "hello\n");
    let alias = fx.tmp.path().join("alias");
    symlink(&fx.root, &alias).unwrap();
    fx.ctx.project_root = alias.clone();
    fx.ctx.cwd = alias.clone();
    let out = fx
        .run(&ReadTool, json!({ "filePath": "a.txt" }))
        .await
        .unwrap();
    assert!(out.output.contains("hello"));
    let out = fx
        .run(
            &ReadTool,
            json!({ "filePath": fx.root.join("a.txt").display().to_string() }),
        )
        .await
        .unwrap();
    assert!(out.output.contains("hello"));
    assert_eq!(external_asks(&fx), 0, "{:?}", fx.gate.asks());
}

#[tokio::test]
async fn link_inside_the_project_to_the_project_is_not_external() {
    let fx = Fixture::new();
    fx.write("src/a.txt", "hello\n");
    symlink(fx.path("src"), fx.path("alias")).unwrap();
    fx.run(&ReadTool, json!({ "filePath": "alias/a.txt" }))
        .await
        .unwrap();
    assert_eq!(external_asks(&fx), 0);
}

// ---- T1-011: background jobs ----

#[tokio::test]
async fn background_job_output_written_before_return_is_captured() {
    let fx = Fixture::new();
    let out = fx
        .run(
            &BashTool,
            json!({ "command": "(sleep 0.1; echo late) & echo early", "timeout": 10000 }),
        )
        .await
        .unwrap();
    assert!(out.output.contains("early"), "{}", out.output);
    assert!(out.output.contains("late"), "{}", out.output);
    assert_eq!(out.metadata["timedOut"], false);
}

#[tokio::test]
async fn background_job_with_closed_streams_returns_at_once() {
    let fx = Fixture::new();
    let start = Instant::now();
    fx.run(
        &BashTool,
        json!({ "command": "sleep 20 >/dev/null 2>&1 & echo started", "timeout": 30000 }),
    )
    .await
    .unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
}

/// T3-003: after the tool returns, the pipe readers keep draining a background job's output into
/// a buffer nobody reads. A chatty job (`yes &`, a dev server) grows hae's memory without bound.
/// Here 64 MB are consumed after the call returned; with the readers stopped, `head` would get
/// SIGPIPE and the marker would never be written.
#[tokio::test]
async fn background_output_after_return_is_not_buffered_forever() {
    let fx = Fixture::new();
    let out = fx
        .run(
            &BashTool,
            json!({
                "command": "(sleep 1; head -c 67108864 /dev/zero && touch drained) & echo started",
                "timeout": 30000
            }),
        )
        .await
        .unwrap();
    assert!(out.output.contains("started"));
    tokio::time::sleep(Duration::from_secs(4)).await;
    // The job was not SIGPIPEd: it wrote all 64 MB and finished. Nothing kept them (see the
    // unit test `pump_keeps_nothing_once_the_buffer_is_taken`).
    assert!(
        fx.path("drained").exists(),
        "the job was killed by SIGPIPE after the tool returned"
    );
}

// ---- T2-001: fuzzy edit re-indentation ----

async fn edit(fx: &Fixture, file: &str, old: &str, new: &str) -> String {
    fx.run(
        &EditTool,
        json!({ "filePath": fx.path(file), "oldString": old, "newString": new }),
    )
    .await
    .unwrap();
    read(&fx.path(file))
}

#[tokio::test]
async fn fuzzy_edit_keeps_newstring_indented_deeper() {
    let fx = Fixture::new();
    fx.write("a.py", "def f():\n    x = 1\n    return x\n");
    let got = edit(
        &fx,
        "a.py",
        "x = 1\n     return x",
        "    if True:\n        x = 2\n    return x",
    )
    .await;
    assert_eq!(got, "def f():\n    if True:\n        x = 2\n    return x\n");
}

#[tokio::test]
async fn fuzzy_edit_on_crlf_file_keeps_indent_and_endings() {
    let fx = Fixture::new();
    fx.write("a.py", "def f():\r\n    x = find()\r\n    return x\r\n");
    let got = edit(&fx, "a.py", "x = find()\n     return x", "return find()").await;
    assert_eq!(got, "def f():\r\n    return find()\r\n");
}

/// T3-004: a dedented (relative) `oldString` matches through `indentation_flexible`; the
/// per-line "starts with the block indent" test leaves a nested line whose relative indent equals
/// the block indent at the wrong level.
#[tokio::test]
async fn fuzzy_edit_reindents_a_dedented_multi_level_block() {
    let fx = Fixture::new();
    fx.write(
        "a.py",
        "def f(x):\n    if x:\n        y = 1\n    return y\n",
    );
    let got = edit(
        &fx,
        "a.py",
        "if x:\n    y = 1\nreturn y",
        "if x:\n    y = 2\nreturn y",
    )
    .await;
    assert_eq!(got, "def f(x):\n    if x:\n        y = 2\n    return y\n");
}

/// T3-004: when `oldString` already had the file's indentation (a fuzzy match on trailing
/// whitespace), a line the model deliberately wrote at column 0 is pushed into the block.
#[tokio::test]
async fn fuzzy_edit_keeps_a_deliberate_dedent() {
    let fx = Fixture::new();
    fx.write("a.py", "class A:\n    def f(self):\n        return 1\n");
    let got = edit(
        &fx,
        "a.py",
        "        return 1  ",
        "        return 1\n\n\ndef helper():\n    return 2",
    )
    .await;
    assert_eq!(
        got,
        "class A:\n    def f(self):\n        return 1\n\n\ndef helper():\n    return 2\n"
    );
}

/// T3-004 adjacent: a dedented block nested two levels deep keeps its inner level.
#[tokio::test]
async fn fuzzy_edit_dedented_block_nested_two_levels() {
    let fx = Fixture::new();
    fx.write(
        "a.py",
        "class A:\n    def f(self):\n        if x:\n            y = 1\n        return y\n",
    );
    let got = edit(
        &fx,
        "a.py",
        "if x:\n    y = 1\nreturn y",
        "if x:\n    y = 2\nreturn y",
    )
    .await;
    assert_eq!(
        got,
        "class A:\n    def f(self):\n        if x:\n            y = 2\n        return y\n"
    );
}

/// T3-004 adjacent: the same relative dedent in a tab-indented Go block.
#[tokio::test]
async fn fuzzy_edit_dedented_tab_indented_block() {
    let fx = Fixture::new();
    fx.write("run.go", "func f() {\n\tif ok {\n\t\tstep()\n\t}\n}\n");
    let got = edit(
        &fx,
        "run.go",
        "if ok {\n\tstep()\n}",
        "if !ok {\n\treturn -1\n}",
    )
    .await;
    assert_eq!(got, "func f() {\n\tif !ok {\n\t\treturn -1\n\t}\n}\n");
}

/// T3-004 adjacent: `oldString` in the file's columns (trailing spaces make it fuzzy); a column-0
/// line after the nested block is a deliberate dedent and stays at column 0.
#[tokio::test]
async fn fuzzy_edit_deliberate_dedent_after_a_nested_block() {
    let fx = Fixture::new();
    fx.write(
        "a.py",
        "def f(self):\n    if x:\n        y = 1\n    return y\n",
    );
    let got = edit(
        &fx,
        "a.py",
        "    if x:\n        y = 1  ",
        "    if x:\n        y = 2\nreturn y",
    )
    .await;
    assert_eq!(
        got,
        "def f(self):\n    if x:\n        y = 2\nreturn y\n    return y\n"
    );
}

// ---- T1-010: line endings ----

#[tokio::test]
async fn write_keeps_crlf_of_an_existing_file_and_lf_for_a_new_one() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "one\r\ntwo\r\n");
    fx.run(
        &WriteTool,
        json!({ "filePath": "a.txt", "content": "one\ntwo\nthree\n" }),
    )
    .await
    .unwrap();
    assert_eq!(read(&path), "one\r\ntwo\r\nthree\r\n");
    fx.run(
        &WriteTool,
        json!({ "filePath": "new.txt", "content": "a\nb\n" }),
    )
    .await
    .unwrap();
    assert_eq!(read(&fx.path("new.txt")), "a\nb\n");
}

#[tokio::test]
async fn edit_on_mixed_endings_inserting_lines_uses_the_majority_ending() {
    let fx = Fixture::new();
    let path = fx.write("a.txt", "a\r\nb\nc\r\nd\r\n");
    let got = edit(&fx, "a.txt", "b\n", "b\nb2\n").await;
    assert_eq!(got, "a\r\nb\nb2\r\nc\r\nd\r\n");
    assert_eq!(read(&path), got);
}

// ---- T4-001: heredoc bodies are data (bash) ----

/// T4-001 reproduction: an apostrophe in a heredoc body no longer refuses the command, and the file is written.
#[tokio::test]
async fn heredoc_body_with_an_apostrophe_still_runs() {
    let fx = Fixture::new();
    let command = "cat > notes.txt <<EOF\nit is Bob's file\nEOF";
    let out = fx.run(&BashTool, json!({ "command": command })).await;
    assert!(out.is_ok(), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(fx.path("notes.txt")).unwrap(),
        "it is Bob's file\n"
    );
}

/// T4-001: the body is not a pattern, but the line after its delimiter is still split and checked.
#[tokio::test]
async fn heredoc_body_is_not_a_pattern_and_the_next_line_is() {
    let fx = Fixture::new();
    fx.gate.reject.lock().unwrap().push("bash".into());
    let command = "cat > notes.txt <<EOF\nit is Bob's \"file;\nEOF\nrm -rf x";
    let _ = fx.run(&BashTool, json!({ "command": command })).await;
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].patterns, ["cat > notes.txt <<EOF", "rm -rf x"]);
    assert!(!fx.path("notes.txt").exists());
}

/// T4-001 adjacent: a quoted delimiter, a second heredoc on the same line and a double quote in a body:
/// each body reaches its file unchanged.
#[tokio::test]
async fn two_heredocs_on_one_line_both_run() {
    let fx = Fixture::new();
    let command = "cat <<'A' > a.txt; cat <<B > b.txt\nit's a\nA\nsay \"b\nB\n";
    let out = fx.run(&BashTool, json!({ "command": command })).await;
    assert!(out.is_ok(), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(fx.path("a.txt")).unwrap(),
        "it's a\n"
    );
    assert_eq!(
        std::fs::read_to_string(fx.path("b.txt")).unwrap(),
        "say \"b\n"
    );
}

/// T4-001 adjacent: a heredoc whose delimiter never appears is refused, and nothing before it runs.
#[tokio::test]
async fn heredoc_without_its_delimiter_runs_nothing() {
    let fx = Fixture::new();
    let err = fx
        .run(
            &BashTool,
            json!({ "command": "touch pwned; cat <<EOF\nbody'" }),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unterminated"), "{err}");
    assert!(fx.gate.asks().is_empty());
    assert!(!fx.path("pwned").exists());
}
