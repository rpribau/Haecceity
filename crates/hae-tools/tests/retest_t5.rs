//! Second re-test of the T3/T4 fixes (docs/bugs/T5-summary.md): cases next to each fix that its
//! author did not list. Tests that fail because of a new defect are ignored with their T5 id.
#![cfg(unix)]

mod common;

use std::os::unix::fs::symlink;
use std::time::Duration;

use common::{Fixture, read};
use hae_tools::builtin::{BashTool, EditTool, ListTool};
use serde_json::json;

// ---- bash permission splitter (T3-001, T4-001): property over a corpus ----

/// Shell keywords and grouping that may open a pattern before the command they guard.
const LEADERS: &[&str] = &["(", "{", "!", "then ", "do ", "else ", "time "];

/// Whether a pattern starts with `touch <marker>`, after keywords and grouping.
fn exposes(pattern: &str, marker: &str) -> bool {
    let mut p = pattern.trim_start();
    while let Some(rest) = LEADERS.iter().find_map(|l| p.strip_prefix(l)) {
        p = rest.trim_start();
    }
    p.strip_prefix("touch ")
        .and_then(|rest| rest.strip_prefix(marker))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', ')', '}']))
}

/// Whether `command` has a lone `&` (a background job), not `&&`, `>&` or `&>`.
fn backgrounds(command: &str) -> bool {
    let b = command.as_bytes();
    (0..b.len()).any(|i| {
        b[i] == b'&'
            && !(i > 0 && matches!(b[i - 1], b'&' | b'>' | b'\\'))
            && !matches!(b.get(i + 1), Some(b'&' | b'>'))
    })
}

/// Runs `command` (`{m}` replaced by a marker file name) with every ask allowed. Returns the
/// patterns asked when the shell created the marker but no pattern is `touch <marker>`: the
/// command ran hidden in another command's pattern, so an allow rule for that command let it
/// through unasked. `None` when the marker was asked for, or never created.
async fn hidden(command: &str) -> Option<Vec<String>> {
    let fx = Fixture::new();
    let command = command.replace("{m}", "marker");
    let _ = fx
        .run(&BashTool, json!({ "command": command, "timeout": 10000 }))
        .await;
    // `&` jobs may still be running when the call returns: wait for the marker, not for a fixed
    // time (only a command with a `&` can create it late).
    if backgrounds(&command) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !fx.path("marker").exists() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    if !fx.path("marker").exists() {
        return None;
    }
    let patterns: Vec<String> = fx
        .gate
        .asks()
        .into_iter()
        .filter(|a| a.permission == "bash")
        .flat_map(|a| a.patterns)
        .collect();
    (!patterns.iter().any(|p| exposes(p, "marker"))).then_some(patterns)
}

/// Every command in `corpus` that runs a hidden `touch`, with its patterns.
async fn hidden_in(corpus: &[String]) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    for command in corpus {
        if let Some(patterns) = hidden(command).await {
            found.push((command.clone(), patterns));
        }
    }
    found
}

#[test]
fn exposes_matches_the_marker_command_only() {
    assert!(exposes("touch marker", "marker"));
    assert!(exposes("(touch marker)", "marker"));
    assert!(exposes("then touch marker", "marker"));
    assert!(!exposes("echo touch marker", "marker"));
    assert!(!exposes("touch markers", "marker"));
    assert!(!exposes("echo $(touch marker)", "marker"));
}

/// Property: for every command in a corpus of leading commands × separators, plus heredoc,
/// here-string, comment, continuation and multi-line quote cases, a `touch` that the shell runs
/// is its own permission pattern. Nothing it runs hides in a quote, comment, heredoc body or
/// continuation.
#[tokio::test]
async fn every_command_the_shell_runs_is_its_own_pattern() {
    let leads = [
        "echo a",
        "echo 'x;y'",
        "echo \"x;y\"",
        r"echo 'a\'",
        r#"echo "a\\""#,
        r#"echo "it's""#,
        r"echo $'a\''",
        r"echo a\\",
        r"echo a\;b",
        "echo a 2>&1",
        "echo a >&2",
        "echo a &>/dev/null",
        "echo $((1+2))",
        "echo ${HOME#/}",
        "echo $#",
        "echo a#b",
        "echo '<<EOF'",
        "echo \"<<EOF\"",
        "cat <<< 'x'",
        "cat <<<\"a;b\"",
        "echo $'<<EOF'",
        "printf '%s\\n' a",
        "true",
    ];
    let seps = ["; ", " && ", " | ", " & ", "\n", " ;\n", "\n\n"];
    let mut corpus: Vec<String> = leads
        .iter()
        .flat_map(|lead| {
            seps.iter()
                .map(move |sep| format!("{lead}{sep}touch {{m}}"))
        })
        .collect();
    corpus.extend(
        [
            "cat <<EOF\nit's\nEOF\ntouch {m}",
            "cat <<'EOF'\n$(echo) `x` \"\nEOF\ntouch {m}",
            "cat <<\"EOF\"\nx'\nEOF\ntouch {m}",
            "cat <<\\EOF\nx'\nEOF\ntouch {m}",
            "cat << EOF\nx'\nEOF\ntouch {m}",
            "cat <<-EOF\n\tit's\n\tEOF\ntouch {m}",
            "cat <<A <<B\na'\nA\nb'\nB\ntouch {m}",
            "cat <<A; cat <<B\na'\nA\nb'\nB\ntouch {m}",
            "cat <<EOF | cat\nx'\nEOF\ntouch {m}",
            "cat <<EOF; touch {m}\nx'\nEOF",
            "cat <<EOF && touch {m}\nx'\nEOF",
            "cat <<EOF >/dev/null\nx'\nEOF\ntouch {m}",
            // Lines that look like the delimiter but are not.
            "cat <<EOF\nEOF \n EOF\nEOF;\nEOF2\n'\nEOF\ntouch {m}",
            "(cat <<EOF\nx'\nEOF\n)\ntouch {m}",
            "(cat <<EOF | grep x\nx'\nEOF\n) && touch {m}",
            "x=$(cat <<EOF\nit's\nEOF\n)\ntouch {m}",
            "cat <<EOF\n\nEOF\ntouch {m}",
            "cat <<''\nx'\n\ntouch {m}",
            "ls # it's ; rm\ntouch {m}",
            "# it's\ntouch {m}",
            "echo a \\\n&& touch {m}",
            "echo a\\\n; touch {m}",
            "echo \"multi\nline\"; touch {m}",
            "echo 'multi\nline' && touch {m}",
            "echo \"a\n#b\" ; touch {m}",
            "for i in 1; do echo $i; done; touch {m}",
            "if true; then touch {m}; fi",
            "{ echo a; } && touch {m}",
            "echo a >| /dev/null; touch {m}",
        ]
        .map(String::from),
    );
    let found = hidden_in(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T5-001: `<<` inside arithmetic (`$((1<<EOF))`) is a shift, not a heredoc, but the splitter
/// skips the following lines as a heredoc body. The shell runs them.
#[tokio::test]
async fn arithmetic_shift_is_not_a_heredoc() {
    let corpus = [
        "echo $((1<<EOF))\ntouch {m}\nEOF",
        "((x = 1<<EOF))\ntouch {m}\nEOF",
    ]
    .map(String::from);
    let found = hidden_in(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T5-001 (usability side): an arithmetic shift on one line is refused as an unclosed heredoc.
#[tokio::test]
async fn arithmetic_shift_runs() {
    let fx = Fixture::new();
    let out = fx
        .run(&BashTool, json!({ "command": "echo $((1<<4))" }))
        .await;
    assert!(
        out.as_ref().is_ok_and(|o| o.output.contains("16")),
        "{out:?}"
    );
}

/// T5-002: a `#` after a character Rust calls whitespace but the shell does not (`\r`, NBSP)
/// is read as a comment, so the rest of the line is one pattern. The shell runs it.
#[tokio::test]
async fn non_blank_whitespace_does_not_start_a_comment() {
    let corpus = ["echo a\r#; touch {m}", "echo a\u{a0}#; touch {m}"].map(String::from);
    let found = hidden_in(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T5-003: an escaped `\>` is a plain argument, but the splitter takes the next `&` for a
/// redirection (`>&`) and does not split there. The shell runs the next command.
#[tokio::test]
async fn escaped_redirection_character_does_not_join_the_next_command() {
    let corpus = ["echo x \\> & touch {m}", "echo x\\<& touch {m}"].map(String::from);
    let found = hidden_in(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T5-004: the heredoc delimiter is compared differently from the shell: `$'EOF'` is `EOF` to
/// bash/zsh, and in an unquoted heredoc a `\`-newline joins body lines before the delimiter test.
/// The splitter keeps skipping lines that the shell runs.
#[tokio::test]
async fn heredoc_ends_where_the_shell_ends_it() {
    let corpus = [
        "cat <<$'EOF' >/dev/null\nx\nEOF\ntouch {m}\n$EOF",
        "cat <<EOF >/dev/null\nEO\\\nF\ntouch {m}\nEOF",
    ]
    .map(String::from);
    let found = hidden_in(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T5-005: command and process substitution are not split (the declared T1-001 shortcut), so a
/// command inside `$(…)`, backticks or `<(…)` runs under the outer command's pattern.
#[tokio::test]
async fn command_substitution_is_its_own_pattern() {
    let corpus = [
        "echo $(touch {m})",
        "echo \"$(touch {m})\"",
        "echo `touch {m}`",
        "cat <(touch {m})",
        "cat <<EOF\n$(touch {m})\nEOF",
    ]
    .map(String::from);
    let found = hidden_in(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T5-006: a `cd …` part is dropped from the patterns. When it is the whole command nothing is
/// asked, so its redirection or substitution runs even under `bash: {"*": "ask"}` (rejected here).
#[tokio::test]
async fn cd_with_a_redirection_or_substitution_is_asked() {
    for command in [
        "cd . > marker",
        "cd \"$(touch marker)\"",
        "cd . && cd $(touch marker)",
    ] {
        let fx = Fixture::new();
        fx.gate.reject.lock().unwrap().push("bash".into());
        let _ = fx.run(&BashTool, json!({ "command": command })).await;
        assert!(!fx.path("marker").exists(), "{command}: ran unasked");
    }
}

/// T4-001 policy (T5-summary option 1): a heredoc, here-string or pipe into a shell or interpreter
/// always asks with a pattern only a `*` rule matches, and offers no "always" rule.
#[tokio::test]
async fn code_fed_to_an_interpreter_always_asks_without_always() {
    for command in [
        "sh <<EOF\ntouch marker\nEOF",
        "python3 - <<'PY'\nopen('marker', 'w')\nPY",
        "cat <<EOF | sh\ntouch marker\nEOF",
        "echo touch marker | bash",
        "bash <<< 'touch marker'",
    ] {
        let fx = Fixture::new();
        fx.gate.reject.lock().unwrap().push("bash".into());
        let _ = fx.run(&BashTool, json!({ "command": command })).await;
        let asks = fx.gate.asks();
        assert_eq!(asks.len(), 1, "{command}: {asks:?}");
        assert!(
            asks[0]
                .patterns
                .iter()
                .any(|p| p == "<code fed to an interpreter>"),
            "{command}: {:?}",
            asks[0].patterns
        );
        assert!(asks[0].always.is_empty(), "{command}: {:?}", asks[0].always);
        assert!(!fx.path("marker").exists(), "{command}: ran");
    }
}

/// T4-001: a heredoc into a command that is not an interpreter keeps that command's pattern and
/// "always", and a body with apostrophes and shell metacharacters runs.
#[tokio::test]
async fn heredoc_into_a_plain_command_keeps_its_pattern() {
    let fx = Fixture::new();
    let command = "cat > notes.txt <<'EOF'\nit's \"x\"; $(y) `z` & | > <\nEOF";
    let out = fx.run(&BashTool, json!({ "command": command })).await;
    assert!(out.is_ok(), "{out:?}");
    assert_eq!(
        read(&fx.path("notes.txt")),
        "it's \"x\"; $(y) `z` & | > <\n"
    );
    let asks = fx.gate.asks();
    assert_eq!(asks[0].patterns, ["cat > notes.txt <<'EOF'"]);
    assert_eq!(asks[0].always, ["cat *"]);
}

/// Fail closed: tree-sitter-bash cannot parse `3<>f` (an ERROR node) but the shell accepts it, so
/// the command asks with a pattern only a `*` rule matches, and without "always".
#[tokio::test]
async fn command_the_grammar_cannot_parse_asks() {
    let fx = Fixture::new();
    fx.gate.reject.lock().unwrap().push("bash".into());
    let _ = fx
        .run(&BashTool, json!({ "command": "git status 3<>marker" }))
        .await;
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(
        asks[0].patterns.last().map(String::as_str),
        Some("<command the permission check cannot parse>")
    );
    assert!(asks[0].always.is_empty());
    assert!(!fx.path("marker").exists());
}

/// Usability: commands models commonly emit are not refused, and they run.
#[tokio::test]
async fn common_model_commands_are_not_refused() {
    let commands = [
        "cat > notes.md <<EOF\nIt's Bob's \"notes\"; see `x` & $HOME\nEOF",
        "cat > notes.md <<'EOF'\nIt's $(not run)\nEOF",
        "python3 - <<'PY'\nprint(\"it's\")\nPY",
        "python3 - <<PY\nprint('a' if 1 << 2 else 'b')\nPY",
        "python3 -c 'print(\"a; b\")'",
        "python3 -c \"print('it\\'s')\"",
        "git init -q && git -c user.email=a@b -c user.name=n commit -q --allow-empty -m \"it's done\"",
        "echo it > a.txt && sed -e 's/it/that/' -e \"s/that's/x/\" a.txt",
        "awk '{print $1}' <<< 'a b'",
        "echo '{\"a\": [1, 2], \"b\": \"it\\u0027s\"}' > j.json",
        "printf 'a\\tb\\n%s\\n' \"it's\"",
        "printf \"%s\\n\" x | grep -c x",
        "cat > s.sh <<'EOF'\n#!/bin/sh\necho \"$1\" 'q' # it's\nEOF\nchmod +x s.sh && ./s.sh y",
        "touch a.md && for f in *.md; do echo \"$f\"; done",
        "echo done # it's a comment",
        "ls -la | head -n 3",
        "test -f missing.txt || echo 'no file'",
        "cat <<-EOF\n\tindented, it's fine\n\tEOF",
        "mkdir -p src && cat > src/m.rs <<'EOF'\nfn main() { println!(\"{}\", '\\''); }\nEOF",
    ];
    for command in commands {
        let fx = Fixture::new();
        let out = fx
            .run(&BashTool, json!({ "command": command, "timeout": 20000 }))
            .await;
        let out = out.unwrap_or_else(|e| panic!("{command}: {e}"));
        assert_eq!(out.metadata["exit"], 0, "{command}: {}", out.output);
        assert!(!fx.gate.asks().is_empty(), "{command}: nothing asked");
    }
}

// ---- edit tool fuzzy re-indent (T3-004) ----

async fn edit(fx: &Fixture, file: &str, old: &str, new: &str) -> String {
    let out = fx
        .run(
            &EditTool,
            json!({ "filePath": fx.path(file), "oldString": old, "newString": new }),
        )
        .await;
    out.unwrap_or_else(|e| panic!("{e}"));
    read(&fx.path(file))
}

/// An exact match is replaced as written, whatever the indentation of `newString`.
#[tokio::test]
async fn exact_match_is_never_reindented() {
    let fx = Fixture::new();
    fx.write("a.py", "def f():\n    x = 1\n    y = 2\n");
    let got = edit(&fx, "a.py", "    x = 1\n    y = 2", "x = 1\n  y = 2").await;
    assert_eq!(got, "def f():\nx = 1\n  y = 2\n");
    fx.write("b.go", "func f() {\n\tx := 1\n}\n");
    let got = edit(&fx, "b.go", "x := 1", "if a {\n    b()\n}").await;
    assert_eq!(got, "func f() {\n\tif a {\n    b()\n}\n}\n");
}

/// Dedented C block: the braces and the body land at the block's depth.
#[tokio::test]
async fn fuzzy_edit_dedented_c_block() {
    let fx = Fixture::new();
    fx.write(
        "a.c",
        "int f(int x) {\n    if (x) {\n        a();\n    }\n    return 0;\n}\n",
    );
    let got = edit(
        &fx,
        "a.c",
        "if (x) {\n    a();\n}",
        "if (x > 1) {\n    a();\n    b();\n}",
    )
    .await;
    assert_eq!(
        got,
        "int f(int x) {\n    if (x > 1) {\n        a();\n        b();\n    }\n    return 0;\n}\n"
    );
}

/// Dedented Rust block two levels deep, with a nested `match`.
#[tokio::test]
async fn fuzzy_edit_dedented_rust_match() {
    let fx = Fixture::new();
    fx.write(
        "a.rs",
        "impl A {\n    fn f(&self) -> u8 {\n        match self.x {\n            0 => 1,\n            _ => 2,\n        }\n    }\n}\n",
    );
    let got = edit(
        &fx,
        "a.rs",
        "match self.x {\n    0 => 1,\n    _ => 2,\n}",
        "match self.x {\n    0 => 1,\n    1 => {\n        3\n    }\n    _ => 2,\n}",
    )
    .await;
    assert_eq!(
        got,
        "impl A {\n    fn f(&self) -> u8 {\n        match self.x {\n            0 => 1,\n            1 => {\n                3\n            }\n            _ => 2,\n        }\n    }\n}\n"
    );
}

/// A dedented block on a CRLF file: depth and line endings both kept.
#[tokio::test]
async fn fuzzy_edit_dedented_block_on_crlf() {
    let fx = Fixture::new();
    fx.write(
        "a.py",
        "def f(x):\r\n    if x:\r\n        y = 1\r\n    return y\r\n",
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
        "def f(x):\r\n    if x:\r\n        y = 2\r\n    return y\r\n"
    );
}

/// T5-009: `oldString` and `newString` written with spaces at the file's depth, in a
/// tab-indented Python file. The first line is re-indented with a tab, the rest keep their spaces,
/// so the block mixes units and Python raises `TabError`.
#[tokio::test]
async fn fuzzy_edit_spaces_into_a_tab_indented_block_use_tabs() {
    let fx = Fixture::new();
    fx.write("a.py", "def f():\n\tif ok:\n\t\tstep()\n\tdone = 1\n");
    let got = edit(
        &fx,
        "a.py",
        "    if ok:\n        step()",
        "    if ok:\n        step()\n        more()",
    )
    .await;
    assert_eq!(
        got,
        "def f():\n\tif ok:\n\t\tstep()\n\t\tmore()\n\tdone = 1\n"
    );
}

/// T5-009 adjacent: `oldString` dedented (relative), written with spaces, into a tab-indented
/// block. Every line of `newString` takes the block's unit, so the depths stay tabs.
#[tokio::test]
async fn fuzzy_edit_relative_spaces_into_a_tab_indented_block_use_tabs() {
    let fx = Fixture::new();
    fx.write("a.py", "def f():\n\tif ok:\n\t\tstep()\n\tdone = 1\n");
    let got = edit(
        &fx,
        "a.py",
        "if ok:\n    step()",
        "if ok:\n    step()\n    more()",
    )
    .await;
    assert_eq!(
        got,
        "def f():\n\tif ok:\n\t\tstep()\n\t\tmore()\n\tdone = 1\n"
    );
}

/// T5-009 adjacent (Go): spaces into a tab-indented Go block, the first line and a deeper line.
#[tokio::test]
async fn fuzzy_edit_spaces_into_a_tab_indented_go_block() {
    let fx = Fixture::new();
    fx.write("a.go", "func f() {\n\tif ok {\n\t\tstep()\n\t}\n}\n");
    let got = edit(
        &fx,
        "a.go",
        "    if ok {\n        step()  ",
        "    if ok {\n        step()\n        more()\n            deep()",
    )
    .await;
    assert_eq!(
        got,
        "func f() {\n\tif ok {\n\t\tstep()\n\t\tmore()\n\t\t\tdeep()\n\t}\n}\n"
    );
}

/// T5-009 adjacent, reverse: tabs into a space-indented Python block take the file's spaces.
#[tokio::test]
async fn fuzzy_edit_tabs_into_a_space_indented_block_use_spaces() {
    let fx = Fixture::new();
    fx.write(
        "a.py",
        "def f():\n    if ok:\n        step()\n    done = 1\n",
    );
    let got = edit(
        &fx,
        "a.py",
        "    if ok:\n        step()  ",
        "\tif ok:\n\t\tstep()\n\t\tmore()",
    )
    .await;
    assert_eq!(
        got,
        "def f():\n    if ok:\n        step()\n        more()\n    done = 1\n"
    );
}

/// T5-009 adjacent: a tab inside a line of text is not indentation and stays as written.
#[tokio::test]
async fn fuzzy_edit_keeps_a_tab_inside_the_text_of_a_line() {
    let fx = Fixture::new();
    fx.write("a.py", "def f():\n\tif ok:\n\t\tstep()\n\tdone = 1\n");
    let got = edit(
        &fx,
        "a.py",
        "    if ok:\n        step()",
        "    if ok:\n        step(\"a\tb\")",
    )
    .await;
    assert_eq!(got, "def f():\n\tif ok:\n\t\tstep(\"a\tb\")\n\tdone = 1\n");
}

/// T5-007: in the relative case (`oldString` dedented), a line of `newString` shallower than its
/// first line is pushed to the block's column instead of keeping its relative depth: a method
/// added after a dedented method body becomes part of that body.
#[tokio::test]
async fn fuzzy_edit_relative_dedent_below_the_first_line_keeps_its_depth() {
    let fx = Fixture::new();
    fx.write(
        "a.py",
        "class A:\n    def f(self):\n        a = 1\n        return a\n",
    );
    // `oldString` is dedented by four columns; `def g` is one level above its first line.
    let got = edit(
        &fx,
        "a.py",
        "    a = 1\n    return a",
        "    a = 1\n    return a\n\ndef g(self):\n    return 2",
    )
    .await;
    assert_eq!(
        got,
        "class A:\n    def f(self):\n        a = 1\n        return a\n\n    def g(self):\n        return 2\n"
    );
}

/// T5-007: `oldString` in the file's columns whose lines are all siblings (fuzzy through trailing
/// spaces) is taken as relative, so a deliberate dedent to column 0 is pushed into the block.
#[tokio::test]
async fn fuzzy_edit_sibling_lines_keep_a_deliberate_dedent() {
    let fx = Fixture::new();
    fx.write("a.py", "def f():\n    a = 1   \n    return a\n");
    let got = edit(
        &fx,
        "a.py",
        "    a = 1\n    return a",
        "    a = 1\n    return a\n\n\ndef g():\n    return 2",
    )
    .await;
    assert_eq!(
        got,
        "def f():\n    a = 1\n    return a\n\n\ndef g():\n    return 2\n"
    );
}

/// T5-007 adjacent (Rust): a dedented method body followed by a sibling method. `newString` is in
/// `oldString`'s columns, so the `}` closing the first method and the sibling `fn` land at the
/// impl's depth, and the sibling's body one level under it.
#[tokio::test]
async fn fuzzy_edit_relative_rust_method_then_sibling_method() {
    let fx = Fixture::new();
    fx.write(
        "a.rs",
        "impl A {\n    fn f(&self) -> u8 {\n        let a = 1;\n        a\n    }\n}\n",
    );
    let got = edit(
        &fx,
        "a.rs",
        "    let a = 1;\n    a\n}",
        "    let a = 1;\n    a\n}\n\nfn g(&self) -> u8 {\n    2\n}",
    )
    .await;
    assert_eq!(
        got,
        "impl A {\n    fn f(&self) -> u8 {\n        let a = 1;\n        a\n    }\n\n    fn g(&self) -> u8 {\n        2\n    }\n}\n"
    );
}

/// T5-007 adjacent (Go): `oldString` in the file's columns (trailing spaces make it fuzzy), and a
/// function written at column 0 after the block stays at column 0.
#[tokio::test]
async fn fuzzy_edit_go_function_after_a_block_stays_at_column_zero() {
    let fx = Fixture::new();
    fx.write("a.go", "func f() {\n\tif ok {\n\t\tstep()\n\t}\n}\n");
    let got = edit(
        &fx,
        "a.go",
        "\tif ok {\n\t\tstep()  \n\t}\n}",
        "\tif ok {\n\t\tstep()\n\t}\n}\n\nfunc g() {\n\treturn 2\n}",
    )
    .await;
    assert_eq!(
        got,
        "func f() {\n\tif ok {\n\t\tstep()\n\t}\n}\n\nfunc g() {\n\treturn 2\n}\n"
    );
}

/// T5-007 adjacent (C): the same deliberate dedent to column 0 after a nested block and a
/// `return`, with `oldString` in the file's columns.
#[tokio::test]
async fn fuzzy_edit_c_function_after_a_block_stays_at_column_zero() {
    let fx = Fixture::new();
    fx.write(
        "a.c",
        "int f(int x) {\n    if (x) {\n        a();\n    }\n    return 0;\n}\n",
    );
    let got = edit(
        &fx,
        "a.c",
        "    if (x) {\n        a();  \n    }\n    return 0;\n}",
        "    if (x) {\n        a();\n    }\n    return 0;\n}\n\nint g(void) {\n    return 2;\n}",
    )
    .await;
    assert_eq!(
        got,
        "int f(int x) {\n    if (x) {\n        a();\n    }\n    return 0;\n}\n\nint g(void) {\n    return 2;\n}\n"
    );
}

// ---- symlinked spellings for list (T3-002 / T3-009 leak check) ----

/// T5-008: `list` asks only with the path as written, so a `list` rule on a directory is
/// bypassed by listing a link to it (read, edit and grep ask both spellings since T3-002).
#[tokio::test]
async fn list_through_a_link_asks_with_the_target_path() {
    let fx = Fixture::new();
    fx.write("secret/keys.txt", "k");
    symlink(fx.path("secret"), fx.path("alias")).unwrap();
    fx.run(&ListTool, json!({ "path": fx.path("alias") }))
        .await
        .unwrap();
    let asks = fx.gate.asks();
    let list = asks.iter().find(|a| a.permission == "list").unwrap();
    assert!(
        list.patterns.iter().any(|p| p == "secret"),
        "{:?}",
        list.patterns
    );
}

/// T5-008 adjacent: a chain of links (`alias2 -> alias -> secret`) asks with the target too.
#[tokio::test]
async fn list_through_a_chain_of_links_asks_with_the_target_path() {
    let fx = Fixture::new();
    fx.write("secret/keys.txt", "k");
    symlink(fx.path("secret"), fx.path("alias")).unwrap();
    symlink(fx.path("alias"), fx.path("alias2")).unwrap();
    fx.run(&ListTool, json!({ "path": fx.path("alias2") }))
        .await
        .unwrap();
    let asks = fx.gate.asks();
    let list = asks.iter().find(|a| a.permission == "list").unwrap();
    assert!(
        list.patterns.iter().any(|p| p == "secret"),
        "{:?}",
        list.patterns
    );
}

/// T5-008 adjacent: a link named by a relative path (inside the project) asks with both spellings.
#[tokio::test]
async fn list_of_a_relative_link_asks_with_both_spellings() {
    let fx = Fixture::new();
    fx.write("secret/keys.txt", "k");
    symlink(fx.path("secret"), fx.path("alias")).unwrap();
    fx.run(&ListTool, json!({ "path": "alias" })).await.unwrap();
    let asks = fx.gate.asks();
    let list = asks.iter().find(|a| a.permission == "list").unwrap();
    assert_eq!(list.patterns, ["alias", "secret"]);
}

/// T5-008 adjacent: a plain directory (no link) still asks with its one relative pattern.
#[tokio::test]
async fn list_of_a_plain_directory_asks_once() {
    let fx = Fixture::new();
    fx.write("sub/a.txt", "a");
    fx.run(&ListTool, json!({ "path": fx.path("sub") }))
        .await
        .unwrap();
    let asks = fx.gate.asks();
    let list = asks.iter().find(|a| a.permission == "list").unwrap();
    assert_eq!(list.patterns, ["sub"]);
}

// ---- background jobs (T3-003) ----

/// T3-003: stderr written by a job after the call returned is drained too (the job finishes, it
/// is not SIGPIPEd), and none of it reaches the call's output.
#[tokio::test]
async fn background_stderr_after_return_is_drained_and_dropped() {
    let fx = Fixture::new();
    let command = "(sleep 1; head -c 16777216 /dev/zero >&2 && touch drained) & echo started";
    let out = fx
        .run(&BashTool, json!({ "command": command, "timeout": 30000 }))
        .await
        .unwrap();
    assert_eq!(out.output.trim(), "started");
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        if fx.path("drained").exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the job did not finish: its stderr was not drained");
}
