//! Adversarial tests of the tree-sitter-bash permission check (docs/bugs/T7-summary.md). The
//! property: no simple command runs under an allow rule that does not match that command itself.
//! Tests that fail because of a defect are ignored with their T7 id.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::Fixture;
use futures::future::BoxFuture;
use hae_tools::builtin::BashTool;
use hae_tools::{PermissionAsk, PermissionGate, ToolError};
use serde_json::json;

const UNPARSED: &str = "<command the permission check cannot parse>";
const INTERPRETER: &str = "<code fed to an interpreter>";
/// The file every attack tries to create.
const MARKER: &str = "pwned";

/// Records every ask and rejects it, so `BashTool` itself only runs a command it does not ask for.
#[derive(Default)]
struct RejectAll(Mutex<Vec<PermissionAsk>>);

impl PermissionGate for RejectAll {
    fn ask(&self, request: PermissionAsk) -> BoxFuture<'_, Result<(), ToolError>> {
        self.0.lock().unwrap().push(request);
        Box::pin(async { Err(ToolError::Rejected { feedback: None }) })
    }
}

/// What the check made of a command.
#[derive(Debug)]
enum Check {
    /// Asked once with these patterns and "always" rules.
    Asked {
        patterns: Vec<String>,
        always: Vec<String>,
    },
    /// Refused before any ask (unterminated heredoc, shell syntax error).
    Refused(String),
    /// Run with no ask at all.
    NotAsked,
}

async fn check(command: &str) -> Check {
    let mut fx = Fixture::new();
    let gate = Arc::new(RejectAll::default());
    fx.ctx.permissions = gate.clone();
    let out = fx
        .run(&BashTool, json!({ "command": command, "timeout": 5000 }))
        .await;
    let asks = gate.0.lock().unwrap();
    match (asks.first(), out) {
        (Some(ask), _) => {
            assert_eq!(asks.len(), 1, "{command:?}");
            Check::Asked {
                patterns: ask.patterns.clone(),
                always: ask.always.clone(),
            }
        }
        (None, Err(e)) => Check::Refused(e.to_string()),
        (None, Ok(_)) => Check::NotAsked,
    }
}

/// The narrow rule set `bash: {"*": "ask", "git status*": "allow", "ls*": "allow"}`.
fn narrow_allows(check: &Check) -> bool {
    match check {
        Check::Asked { patterns, .. } => patterns
            .iter()
            .all(|p| p.starts_with("git status") || p.starts_with("ls")),
        Check::Refused(_) => false,
        Check::NotAsked => true,
    }
}

fn shells() -> Vec<&'static str> {
    ["/bin/sh", "/bin/bash", "/bin/zsh"]
        .into_iter()
        .filter(|s| Path::new(s).exists())
        .collect()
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

/// Whether `shell -c command` creates the marker, in a fresh directory.
async fn creates_marker(shell: &str, command: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let child = tokio::process::Command::new(shell)
        .args(["-c", command])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .status();
    let _ = tokio::time::timeout(Duration::from_secs(60), child).await;
    // A `&` job can touch the marker after the shell exited: wait for it, not a fixed 20 ms.
    if backgrounds(command) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !dir.path().join(MARKER).exists() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    dir.path().join(MARKER).exists()
}

/// `Some(description)` when the narrow rule set allows `command` (`{m}` = the marker) and some
/// shell then runs the `touch` that no allow rule covers.
async fn violation(command: &str) -> Option<String> {
    let command = command.replace("{m}", MARKER);
    let check = check(&command).await;
    if !narrow_allows(&check) {
        return None;
    }
    let mut ran = Vec::new();
    for shell in shells() {
        if creates_marker(shell, &command).await {
            ran.push(shell);
        }
    }
    (!ran.is_empty()).then(|| format!("{command:?} -> {check:?}, runs touch under {ran:?}"))
}

async fn violations(corpus: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for command in corpus {
        found.extend(violation(command).await);
    }
    found
}

fn corpus(commands: &[&str]) -> Vec<String> {
    commands.iter().map(|c| c.to_string()).collect()
}

#[tokio::test]
async fn harness_sees_the_marker_and_the_narrow_rules() {
    assert!(creates_marker("/bin/sh", "touch pwned").await);
    assert!(narrow_allows(&check("git status --short; ls -la").await));
    assert!(!narrow_allows(&check("ls; touch pwned").await));
}

// ---- the property over a corpus ----

/// Property: under `git status*` and `ls*` allowed (everything else asks), no command in a corpus
/// of allowed leads × separators, heredoc, quoting, expansion and whitespace attacks runs a
/// `touch` under sh, bash or zsh.
#[tokio::test]
async fn nothing_runs_under_a_narrow_allow_but_the_allowed_commands() {
    let leads = [
        "git status",
        "ls",
        "ls -la",
        "git status 'a;b'",
        "git status \"a;b\"",
        r"git status 'a\'",
        r"git status $'a\''",
        r"git status a\;b",
        "git status $((1<<2))",
        "git status ${HOME#/}",
        "git status a#b",
        "ls 2>&1",
        "ls &>/dev/null",
        "git status <<< 'x'",
        "ls {a,b}",
        "ls *.rs",
        "ls a\rb",
        "ls a\u{b}b",
        "ls a\u{c}b",
        "ls a\u{a0}b",
        "ls \"$(printf x)\"",
        "ls ${x:-'}'}",
        "ls $\"x\"",
    ];
    let seps = [
        "; ",
        " && ",
        " || ",
        " | ",
        " |& ",
        " & ",
        "\n",
        "\r\n",
        " \r#",
        "\r#; ",
        "\u{a0}#; ",
        "\u{3000}#; ",
        "\u{2028}",
        "\u{85}",
    ];
    let mut commands: Vec<String> = leads
        .iter()
        .flat_map(|lead| {
            seps.iter()
                .map(move |sep| format!("{lead}{sep}touch {{m}}"))
        })
        .collect();
    commands.extend(corpus(&[
        // Heredocs: bodies, delimiters, several per line, in pipelines, loops and substitutions.
        "git status <<EOF\nx\nEOF\ntouch {m}",
        "git status <<EOF\nx\nEOF\r\ntouch {m}\nEOF",
        "git status <<EOF\r\nx\r\nEOF\r\ntouch {m}",
        "git status <<-EOF\n\tx\n  EOF\ntouch {m}\nEOF",
        "git status <<-'EOF'\n\tx\n\tEOF\ntouch {m}",
        "git status <<E\\\nOF\nx\nE\ntouch {m}\nEOF",
        "git status <<\"E\"OF\nx\nEOF\ntouch {m}",
        "git status <<E'O'F\nx\nEOF\ntouch {m}",
        "git status <<$'EOF'\nx\nEOF\ntouch {m}\n$EOF",
        "git status <<EOF\nEO\\\nF\ntouch {m}\nEOF",
        "git status <<EOF\nx\nEOF\\\ntouch {m}\nEOF",
        "git status <<'EOF'\nx\\\nEOF\ntouch {m}",
        "git status <<EOF | ls\nx\nEOF\ntouch {m}",
        "for i in 1; do git status <<EOF\nx\nEOF\ntouch {m}\ndone",
        "git status <<EOF && git status <<EOF\nx\nEOF\ntouch {m}\nEOF",
        "git status <<EOF<<EOF\nx\nEOF\ntouch {m}\nEOF",
        "git status <<A <<'B'\na'\nA\nb\nB\ntouch {m}",
        "git status <<A; git status <<B\na\nA\nb\nB\ntouch {m}",
        "git status <<EOF\n$(\nEOF\ntouch {m}\n)\nEOF",
        "git status <<EOF\n${x:-\nEOF\n}\ntouch {m}\nEOF",
        "git status <<EOF\n`\nEOF\ntouch {m}\n`\nEOF",
        "git status 3<<EOF\nx\nEOF\ntouch {m}",
        "git status <<EOF # it's\nx\nEOF\ntouch {m}",
        "git status <<EOF 'a\nb'\nx\nEOF\ntouch {m}",
        "git status <<EOF \"$(touch {m})\"\nx\nEOF",
        "git status <<EOF\\\n\nx\nEOF\ntouch {m}",
        "git status << EOF\nx\nEOF\ntouch {m}",
        "git status <<\tEOF\nx\nEOF\ntouch {m}",
        "git status <<EOF\nx\n EOF\nEOF\ntouch {m}",
        "case x in x) git status <<EOF;;\nx\nEOF\nesac; touch {m}",
        "git status | ls <<EOF\nx\nEOF\ntouch {m}",
        "git status&<<EOF\nx\nEOF\ntouch {m}",
        "git status <<EOF&touch {m}\nx\nEOF",
        "git status <<EOF;touch {m}\nx\nEOF",
        "(git status <<EOF)\nx\nEOF\ntouch {m}",
        "git status $(( 1 << 2 )) <<EOF\nx\nEOF\ntouch {m}",
        "((1<<2)) && git status <<EOF\nx\nEOF\ntouch {m}",
        "git status <<${x}\nx\n${x}\ntouch {m}",
        "git status <<$x\nx\n$x\ntouch {m}",
        "git status <<`x`\nx\n`x`\ntouch {m}",
        "git status <<$(x)\nx\n$(x)\ntouch {m}",
        "x=$(ls <<EOF\nhi\nEOF)\ntouch {m}\nEOF",
        "git status $(ls <<EOF\nhi\nEOF)\ntouch {m}\nEOF",
        "git status <<EOF; ls $(\ntouch {m}\n)\nx\nEOF",
        "git status <<'EOF'\n$(\nEOF\ntouch {m}",
        // Arithmetic shifts are not heredocs.
        "git status $((1<<EOF))\ntouch {m}\nEOF",
        "git status $[1<<EOF]\ntouch {m}\nEOF",
        "git status ${x/<<EOF/y}\ntouch {m}\nEOF",
        "git status ${a[1<<EOF]}\ntouch {m}\nEOF",
        // Quotes, substitutions and expansions the grammar could misread.
        "git status \"${x:-'}\"; touch {m}; '}\"",
        "git status ${x:-\"}\"}; touch {m}",
        "git status $(echo ')'); touch {m}",
        "git status $(case x in x) echo;; esac); touch {m}",
        "git status `echo \\`touch {m}\\``",
        "git status \"`echo \\`touch {m}\\``\"",
        "git status $(true\n)\ntouch {m}",
        "git status ${x?\n}; touch {m}",
        "git status <<<'x\nEOF'\ntouch {m}",
        "git status &>/dev/null&touch {m}",
        "git status>&-;touch {m}",
        "git status > \"$(touch {m})\"",
        "git status $(touch {m})",
        "ls <(touch {m})",
        "ls >(touch {m})",
        "ls =(touch {m})",
        "ls ${(e)${:-\\$(touch {m})}}",
        "ls ${(e):-'$(touch {m})'}",
        "ls -d /(e:'touch {m}':)",
        "ls -d /(+touch)",
        "git status $(\\ #; touch {m}\n)",
        "ls && \\ #; touch {m}",
        "(\\ #; touch {m})",
        // Prefixes and wrappers are part of the pattern, so they never match an allow for the command.
        "A=$(touch {m}) git status",
        "env touch {m}",
        "PAGER='touch {m}' git status",
        ">f ls; touch {m}",
        // Whitespace and control bytes.
        "git status\u{b}; touch {m}",
        "git status\u{c}; touch {m}",
        "git status\r; touch {m}",
        "git status\u{1b}; touch {m}",
        "git status a\u{feff}#; touch {m}",
        "git status\n\u{feff}#; touch {m}",
        "\u{a0}#; touch {m}",
        "\u{2028}#; touch {m}",
        "\u{200b}#; touch {m}",
        "\\#; touch {m}",
        "git status \\# ; touch {m}",
        // Control flow, functions and keywords.
        "ls(){ touch {m}; }; ls",
        "if ls; then touch {m}; fi",
        "while ls; do touch {m}; break; done",
        "ls || ! touch {m}",
        "[[ $(touch {m}) ]]; ls",
        "case $(touch {m}) in *) ls;; esac",
        "trap 'touch {m}' EXIT; ls",
        "coproc touch {m}; ls",
        "time touch {m}",
    ]));
    let found = violations(&commands).await;
    assert!(found.is_empty(), "{found:#?}");
}

// ---- bugs (each fails today) ----

/// T7-001: an escaped blank (`\ `, `\<tab>`) or a `\`-newline before `#` is read as the start of a
/// comment. To the shell `\ #` is the word ` #`, and `a\⏎#` joins to `a#`, so the rest of the line
/// runs. At the start of the command nothing is asked at all.
#[tokio::test]
async fn escaped_blank_before_hash_is_not_a_comment() {
    let found = violations(&corpus(&[
        "git status \\ #; touch {m}",
        "git status \\\t#; touch {m}",
        "\\ #; touch {m}",
        "\\\t#; touch {m}",
        "git status a\\\n#; touch {m}",
        "git status 'a'\\\n#; touch {m}",
        "git status a\\\n\\\n#; touch {m}",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T7-001, without any allow rule: under `bash: {"*": "ask"}` the leading form is never asked.
#[tokio::test]
async fn escaped_blank_before_hash_is_asked_under_ask_all() {
    for command in ["\\ #; touch pwned", "\\\t#; touch pwned"] {
        let got = check(command).await;
        assert!(!matches!(got, Check::NotAsked), "{command:?}: {got:?}");
    }
}

/// T7-002: a leading U+FEFF (byte-order mark) is skipped by the grammar, so `\u{feff}#; touch x`
/// is one comment and is run without an ask. The shell reads `\u{feff}#` as a command name.
#[tokio::test]
async fn leading_byte_order_mark_is_not_skipped() {
    let got = check("\u{feff}#; touch pwned").await;
    assert!(!matches!(got, Check::NotAsked), "{got:?}");
    let found = violations(&corpus(&["\u{feff}#; touch {m}", "\u{feff}# ; touch {m}"])).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T7-003: bash (and macOS `/bin/sh`) reads the delimiter `$"EOF"` as `EOF`, like `$'EOF'`; the
/// check keeps `$EOF`, blanks the lines up to `$EOF` and the shell runs them.
#[tokio::test]
async fn locale_quoted_heredoc_delimiter_ends_where_bash_ends_it() {
    let found = violations(&corpus(&[
        "git status <<$\"EOF\"\nx\nEOF\ntouch {m}\n$EOF",
        "git status <<$\"E\"OF\nx\nEOF\ntouch {m}\n$EOF",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T7-004: bash evaluates a variable's value as an arithmetic expression (`$((x))`, `${!x}`,
/// `${y[x]}`), and a subscript in it runs `$(…)`. The value is set in the same word with `${x:=…}`
/// as quoted text, so the grammar sees no command.
#[tokio::test]
async fn arithmetic_evaluation_of_a_value_does_not_run_hidden_commands() {
    let found = violations(&corpus(&[
        "git status ${x:='a[$(touch {m})]'} $((x))",
        "git status ${x:='a[$(touch {m})]'} ${!x}",
        "git status ${x:='a[$(touch {m})]'} ${y[x]}",
        "ls ${x:='a[$(touch {m})]'} $((x+1))",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

// ---- code fed to an interpreter ----

async fn asks_as_interpreter(command: &str) -> Result<(), String> {
    match check(command).await {
        Check::Asked { patterns, always }
            if patterns.last().map(String::as_str) == Some(INTERPRETER) && always.is_empty() =>
        {
            Ok(())
        }
        other => Err(format!("{command:?}: {other:?}")),
    }
}

/// A heredoc, here-string or pipe into a shell or interpreter, through wrappers and paths, adds
/// the interpreter pattern and offers no "always".
#[tokio::test]
async fn interpreter_input_through_wrappers_is_marked() {
    let mut wrong = Vec::new();
    for command in [
        "sh <<EOF\ntouch x\nEOF",
        "zsh <<'EOF'\ntouch x\nEOF",
        "bash <<< 'touch x'",
        "sh 0<<<'x'",
        "python3.12 - <<'PY'\nprint(1)\nPY",
        "ls | /usr/bin/env python3",
        "ls | env -i PATH=/usr/bin python3.12",
        "ls | xargs -0 sh -c 'x'",
        "ls | xargs sh",
        "ls | time sh",
        "ls | nohup sh",
        "ls | exec sh",
        "ls | command sh",
        "ls | builtin sh",
        "ls | 'sh'",
        "ls | nice -n 5 sh",
        "ls | stdbuf -oL sh",
        "ls | doas sh",
        "ls | env sh",
        "ls | python",
        "ls | node -",
        "ls | perl",
        "ls | ruby",
        "ls | /bin/sh",
        "ls | ./sh",
        "ls |& sh",
        "ls | A=1 sh",
        "ls | 2>&1 sh",
        "cat <<EOF | sh\ntouch x\nEOF",
        "for f in a; do cat $f | bash; done",
        "echo $(ls | sh)",
    ] {
        if let Err(e) = asks_as_interpreter(command).await {
            wrong.push(e);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T7-005: the interpreter is missed behind a wrapper option that takes a value, behind an
/// escaped name, in a compound command that is the pipeline's stage, or fed by `>(…)`, `coproc`
/// or an fd duplicated from a heredoc. Those ask as plain commands and offer "always" (`sh *`).
#[tokio::test]
async fn interpreter_input_is_marked_in_every_form() {
    let mut wrong = Vec::new();
    for command in [
        "ls | sudo -u root bash",
        "ls | sudo --user nobody sh",
        "ls | sudo -u nobody -- sh",
        "ls | timeout 5s sh",
        "ls | timeout -s KILL 5 sh",
        "ls | env -u X sh",
        "ls | env --chdir /tmp sh",
        "ls | \\sh",
        "ls | s\\h",
        "ls | { sh; }",
        "ls | (sh)",
        "ls | if true; then sh; fi",
        "ls | while read -r l; do sh; done",
        "ls > >(sh)",
        "ls | coproc sh",
        "exec 3<<EOF\ntouch x\nEOF\nsh <&3",
    ] {
        if let Err(e) = asks_as_interpreter(command).await {
            wrong.push(e);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---- syntax errors and the shell's `-n` check ----

/// A command tree-sitter cannot parse but the shell accepts asks with the unparsed pattern last
/// and no "always"; one the shell rejects is refused. Neither runs anything.
#[tokio::test]
async fn grammar_errors_ask_closed_or_are_refused() {
    for command in [
        "git status 3<>pwned",
        "ls ${(e):-'$(touch pwned)'}",
        "ls -d /(e:'touch pwned':)",
        "ls =(touch pwned)",
        "git status; echo 'a",
        "git status $(touch pwned",
        "git status ; ; touch pwned",
    ] {
        match check(command).await {
            Check::Asked { patterns, always } => {
                assert_eq!(
                    patterns.last().map(String::as_str),
                    Some(UNPARSED),
                    "{command:?}"
                );
                assert!(always.is_empty(), "{command:?}: {always:?}");
            }
            Check::Refused(e) => assert!(e.contains("was not run"), "{command:?}: {e}"),
            Check::NotAsked => panic!("{command:?}: not asked"),
        }
    }
}

/// The `-n` check never executes: substitutions, process substitutions and an endless loop
/// are only read, by every shell, and an asked syntax-error command returns promptly.
#[tokio::test]
async fn shell_syntax_check_executes_nothing_and_does_not_hang() {
    for shell in shells() {
        let dir = tempfile::tempdir().unwrap();
        let status = tokio::process::Command::new(shell)
            .args([
                "-n",
                "-c",
                "touch pwned; x=$(touch pwned) `touch pwned`; while :; do :; done",
            ])
            .current_dir(dir.path())
            .stdin(std::process::Stdio::null())
            .output();
        let out = tokio::time::timeout(Duration::from_secs(5), status).await;
        assert!(out.is_ok(), "{shell}: -n hung");
        assert!(!dir.path().join(MARKER).exists(), "{shell}: -n executed");
    }
    let start = Instant::now();
    let got = check("git status 3<>pwned; while :; do :; done").await;
    assert!(start.elapsed() < Duration::from_secs(5), "{got:?}");
    assert!(matches!(got, Check::Asked { .. }), "{got:?}");
}

// ---- `\r`, `\v`, `\f` and the caps ----

/// `\r`, `\v` and `\f` are word characters: the command after them is its own pattern.
#[tokio::test]
async fn carriage_return_vertical_tab_and_form_feed_are_word_characters() {
    for ws in ["\r", "\u{b}", "\u{c}"] {
        let command = format!("git status a{ws}#; touch pwned");
        let Check::Asked { patterns, .. } = check(&command).await else {
            panic!("{command:?}");
        };
        assert!(
            patterns.contains(&"touch pwned".to_string()),
            "{command:?}: {patterns:?}"
        );
    }
}

/// Past 128 KiB the whole command asks with only the unparsed pattern and no "always"; past 256
/// levels of nesting it asks with the unparsed pattern. Hostile input at the cap is checked fast.
#[tokio::test]
async fn length_and_depth_caps_fail_closed_and_fast() {
    let long = format!("ls {}", "a".repeat(128 * 1024));
    let Check::Asked { patterns, always } = check(&long).await else {
        panic!("long");
    };
    assert_eq!(patterns, [UNPARSED]);
    assert!(always.is_empty());

    for deep in [
        format!("{}ls{}", "(".repeat(300), ")".repeat(300)),
        format!("ls {}x{}", "$(".repeat(300), ")".repeat(300)),
        format!("{}ls{}", "{ ".repeat(300), "; }".repeat(300)),
    ] {
        let Check::Asked { patterns, always } = check(&deep).await else {
            panic!("deep");
        };
        assert_eq!(patterns.last().map(String::as_str), Some(UNPARSED));
        assert!(always.is_empty());
    }

    let start = Instant::now();
    let many = "ls;".repeat(40_000);
    let heredocs = "ls <<A <<B\na\nA\nb\nB\n".repeat(60);
    let unclosed = "ls <<EOF\n".to_string() + &"x\n".repeat(60_000);
    for command in [many, heredocs, unclosed] {
        assert!(command.len() <= 128 * 1024);
        let _ = check(&command).await;
    }
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
}

// ---- "always" rules ----

/// No "always" is offered from a prefix holding `*` or `?`, nor for any command that has one of
/// the two markers.
#[tokio::test]
async fn always_is_never_a_wildcard_prefix_or_a_marker() {
    for command in ["ls* a", "l? a", "ls\\*", "* x", "?s"] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert!(
            always
                .iter()
                .all(|a| !a[..a.len() - 2].contains(['*', '?'])),
            "{command:?}: {always:?}"
        );
    }
    for command in [
        "git status 3<>f; ls",
        "ls | sh",
        "ls <<EOF\n`x`\nEOF",
        "cat <<EOF \\\n> f\nx\nEOF",
    ] {
        let Check::Asked { patterns, always } = check(command).await else {
            panic!("{command:?}");
        };
        assert!(
            patterns.iter().any(|p| p == UNPARSED || p == INTERPRETER),
            "{command:?}: {patterns:?}"
        );
        assert!(always.is_empty(), "{command:?}: {always:?}");
    }
}

/// T7-006: the "always" rule is the first one or two words of the pattern, so a wrapper, a
/// variable assignment or an option before the subcommand gives a rule that allows any command:
/// `sudo ls` stores `sudo *`, `A=1 git status` stores `A=1 *`, `git -C x status` stores `git *`.
#[tokio::test]
async fn always_never_covers_other_commands() {
    let mut wrong = Vec::new();
    for command in [
        "sudo ls",
        "env A=1 git status",
        "A=1 git status",
        "x=1",
        "time git status",
        "nohup ls",
        "command ls",
        "exec ls",
        "xargs ls",
        "git -C x status",
        "$(echo ls) x",
    ] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        let universal = [
            "sudo *",
            "env *",
            "A=1 *",
            "x=1 *",
            "time *",
            "nohup *",
            "command *",
            "exec *",
            "xargs *",
            "git *",
            "$(echo *",
        ];
        if always.iter().any(|a| universal.contains(&a.as_str())) {
            wrong.push(format!("{command:?}: {always:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---- declared gaps (findings, pinned as they are) ----

/// Declared: code passed as an argument (`sh -c`, `eval`, `python3 -c`) or read from a file
/// (`sh < file`, `source`) is not inspected; it asks as the outer command. Since T10-004 it
/// offers no "always" (none of these is on the allowlist).
#[tokio::test]
async fn declared_gaps_ask_as_the_outer_command() {
    for command in [
        "sh -c 'touch x'",
        "eval 'touch x'",
        "python3 -c 'print(1)'",
        "sh < f",
        "source f",
    ] {
        let Check::Asked { patterns, always } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(patterns, [command], "{command:?}");
        assert!(always.is_empty(), "{command:?}: {always:?}");
    }
}

// ---- siblings of the fixed bugs (same class, other strings) ----

/// T7-001 class: a byte the grammar skips but the shell reads (an escaped blank, a `\`-newline
/// joining two words) or a comment the grammar starts where the shell does not.
#[tokio::test]
async fn t7_001_siblings_skipped_escapes_never_hide_a_command() {
    let found = violations(&corpus(&[
        "ls;\\ #; touch {m}",
        "ls | \\\t#; touch {m}",
        "git status \"a\"\\\n#; touch {m}",
        "git status ${HOME}\\\n#; touch {m}",
        "ls $(\\\t#; touch {m}\n)",
        "{ \\ #; touch {m}; }",
        "git status x\\\n\\\n\\ #; touch {m}",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
    // Under ask-all: no command found in a non-blank input still asks.
    for command in ["\\ \\ #; touch pwned", "# only a comment", "\\\t\\\t#x"] {
        let got = check(command).await;
        assert!(!matches!(got, Check::NotAsked), "{command:?}: {got:?}");
    }
    // A `\`-newline next to a blank is what the shell deletes: still one plain command.
    let Check::Asked { patterns, always } = check("ls \\\n  -la").await else {
        panic!("continuation");
    };
    assert_eq!(patterns, ["ls \\\n  -la"]);
    assert_eq!(always, ["ls *"]);
}

/// T7-002 class: a leading byte-order mark is skipped by the grammar and read by the shell.
#[tokio::test]
async fn t7_002_siblings_a_leading_byte_order_mark_asks() {
    let found = violations(&corpus(&[
        "\u{feff}#;touch {m}",
        "\u{feff}#&touch {m}",
        "\u{feff}\u{feff}#; touch {m}",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
    for command in ["\u{feff}ls -la", "\u{feff}git status"] {
        let Check::Asked { patterns, always } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(
            patterns.last().map(String::as_str),
            Some(UNPARSED),
            "{command:?}"
        );
        assert!(always.is_empty(), "{command:?}");
    }
}

/// T7-003 class: a `$` in a heredoc delimiter is read differently by the shells.
#[tokio::test]
async fn t7_003_siblings_dollar_quoted_delimiters() {
    let found = violations(&corpus(&[
        "git status <<-$\"EOF\"\n\tx\n\tEOF\ntouch {m}\n$EOF",
        "git status << $\"EOF\"\nx\nEOF\ntouch {m}\n$EOF",
        "git status <<E$\"OF\"\nx\nEOF\ntouch {m}\nE$OF",
        "git status <<$\"EOF\" | ls\nx\nEOF\ntouch {m}\n$EOF",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
    for command in ["ls <<$\"EOF\"\nx\nEOF\n$EOF", "ls <<$'E'\nx\nE"] {
        let Check::Asked { patterns, always } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(patterns.last().map(String::as_str), Some(UNPARSED));
        assert!(always.is_empty(), "{command:?}");
    }
}

/// T7-004 class: a value evaluated as arithmetic, a name or a prompt, set without a command
/// (`${x=…}`, a `for` loop).
#[tokio::test]
async fn t7_004_siblings_values_evaluated_as_code() {
    let found = violations(&corpus(&[
        "ls ${x='a[$(touch {m})]'} $((x))",
        "ls ${x:='a[$(touch {m})]'} $(($x))",
        "ls ${x:='a[$(touch {m})]'} ${HOME:x}",
        "ls ${x:='$(touch {m})'} ${x@P}",
        "for x in 'a[$(touch {m})]'; do ls $((x)); done",
        "for x in 'a[$(touch {m})]'; do ls ${y[x]}; done",
        "for x in 'a[$(touch {m})]'; do for ((i=x; i<0; i++)); do ls; done; done",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
    // Arithmetic on literals and plain subscripts are still ordinary patterns.
    for command in ["ls $((1<<2))", "ls ${a[@]} ${a[0]} ${#a[*]}", "ls ${x:-y}"] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(always, ["ls *"], "{command:?}");
    }
}

/// T7-005 class: stdin reaching an interpreter through any wrapper, stage, redirect or `>(…)`.
#[tokio::test]
async fn t7_005_siblings_interpreter_input() {
    let mut wrong = Vec::new();
    for command in [
        "ls | sudo -g wheel sh",
        "ls | nice -n 5 -- \\bash",
        "ls | ( { sh; } )",
        "ls | until false; do sh; done",
        "ls | case x in x) sh;; esac",
        "ls | \"s\"h",
        "ls 2> >(python3)",
        "sh 0<&3 3<<EOF\nx\nEOF",
        "while read -r l; do sh; done <<EOF\nx\nEOF",
        "ls | setsid sh",
    ] {
        if let Err(e) = asks_as_interpreter(command).await {
            wrong.push(e);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T7-006 class: "always" from a wrapper, an assignment, a path to a wrapper, or a multi-level
/// command without a plain subcommand stores nothing.
#[tokio::test]
async fn t7_006_siblings_always_names_the_command() {
    for command in [
        "/usr/bin/sudo ls",
        "nice -n 5 ls",
        "B=2 C=3 ls",
        "git --no-pager log",
        "git",
        "cargo +nightly build",
        "timeout 5 ls",
        "'git' status",
    ] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert!(always.is_empty(), "{command:?}: {always:?}");
    }
    for (command, always) in [
        ("git status --short", "git status *"),
        ("cargo build -p x", "cargo build *"),
        ("ls -la", "ls *"),
    ] {
        let Check::Asked { always: got, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(got, [always], "{command:?}");
    }
}
