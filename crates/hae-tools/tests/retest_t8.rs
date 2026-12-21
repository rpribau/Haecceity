//! Second adversarial pass on the tree-sitter-bash permission check, after the T7 fixes
//! (docs/bugs/T8-summary.md). The property: no simple command runs under an allow rule that does
//! not match that command itself. Tests that fail because of a defect are ignored with their T8 id.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    allows(check, &[])
}

/// The narrow rule set plus `<prefix>*` allowed for each of `extra`.
fn allows(check: &Check, extra: &[&str]) -> bool {
    match check {
        Check::Asked { patterns, .. } => patterns.iter().all(|p| {
            p.starts_with("git status")
                || p.starts_with("ls")
                || extra.iter().any(|e| p.starts_with(e))
        }),
        Check::Refused(_) => false,
        Check::NotAsked => true,
    }
}

fn shells() -> Vec<&'static str> {
    [
        "/bin/sh",
        "/bin/bash",
        "/bin/zsh",
        "/bin/dash",
        "/usr/bin/dash",
    ]
    .into_iter()
    .filter(|s| Path::new(s).exists())
    .collect()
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
    let _ = tokio::time::timeout(Duration::from_secs(10), child).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    dir.path().join(MARKER).exists()
}

/// `Some(description)` when the narrow rule set allows `command` (`{m}` = the marker) and some
/// shell then runs the `touch` that no allow rule covers.
async fn violation(command: &str) -> Option<String> {
    violation_under(command, &[]).await
}

/// [`violation`] under the narrow rule set plus `<prefix>*` for each of `extra`.
async fn violation_under(command: &str, extra: &[&str]) -> Option<String> {
    let command = command.replace("{m}", MARKER);
    let check = check(&command).await;
    if !allows(&check, extra) {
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

async fn violations_under(corpus: &[&str], extra: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for command in corpus {
        found.extend(violation_under(command, extra).await);
    }
    found
}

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

#[tokio::test]
async fn harness_sees_the_marker_and_the_rules() {
    assert!(creates_marker("/bin/sh", "touch pwned").await);
    assert!(narrow_allows(&check("git status --short; ls -la").await));
    assert!(!narrow_allows(&check("ls; touch pwned").await));
    assert!(allows(&check("ls; read x").await, &["read"]));
}

// ---- the property, against the T7 fixes ----

/// Property: under `git status*` and `ls*` allowed, nothing in a corpus aimed at the T7 fixes
/// runs a `touch` under sh, bash or zsh: byte coverage (escaped blanks after quotes and
/// expansions, unicode blanks, C0 controls, DEL, NUL), comment starts after operators and before
/// heredocs, escaped heredoc operators, heredoc boundaries the fix gets right, heredoc bodies
/// with quotes and continuations, and values evaluated as code (`$[…]`, zsh `${~x}`).
#[tokio::test]
async fn nothing_runs_under_a_narrow_allow_after_the_t7_fixes() {
    let found = violations(&corpus(&[
        // Byte coverage: a blank escaped after a quote, an expansion or a backslash pair.
        "ls a\\ #; touch {m}",
        "ls 'a'\\ #; touch {m}",
        "ls \"a\"\\ #; touch {m}",
        "ls $HOME\\ #; touch {m}",
        "ls a\\\\\\ #; touch {m}",
        "ls a\\\t#; touch {m}",
        "ls \"a\\\n\"#; touch {m}",
        "ls 'a\\\n'#; touch {m}",
        // Bytes the shell reads as word characters.
        "ls\u{1}#; touch {m}",
        "ls a\u{1c}#; touch {m}",
        "ls a\u{7f}#; touch {m}",
        "ls \u{2003}#; touch {m}",
        "ls\u{2003}#; touch {m}",
        "ls a\u{a0}#; touch {m}",
        "ls \u{feff}#; touch {m}",
        "ls\n\u{feff}#; touch {m}",
        "ls a\u{0}#; touch {m}",
        "ls \u{0}#; touch {m}",
        // Comment starts: after an operator, in `$(…)`, with a `\` at its end.
        "ls;#<<EOF\ntouch {m}\nEOF",
        "ls&#<<EOF\ntouch {m}\nEOF",
        "ls&&#<<EOF\ntouch {m}\nEOF",
        "ls|#<<EOF\ntouch {m}\nEOF",
        "(ls)#<<EOF\ntouch {m}\nEOF",
        "{ ls;}#<<EOF\ntouch {m}\nEOF",
        "ls $(ls)#<<EOF\ntouch {m}\nEOF",
        "ls # x \\\ntouch {m}",
        "ls # a \\\n; touch {m}",
        "ls $(# x\n); touch {m}",
        "ls $(ls # x)\ntouch {m}\n)",
        "ls `ls # x`; touch {m}",
        "(ls)#x\ntouch {m}",
        "ls ${x:-# }; touch {m}",
        "ls ${x# }; touch {m}",
        "ls $#x; touch {m}",
        "ls $(( 1 # ))\ntouch {m}\n))",
        // Heredoc operators the shell does not see, and boundaries the rewrite gets right.
        "ls\\<<EOF\ntouch {m}\nEOF",
        "ls \\<<EOF\ntouch {m}\nEOF",
        "ls '<'<EOF\ntouch {m}\nEOF",
        "ls <\\<EOF\ntouch {m}\nEOF",
        "ls <\\\n<EOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<\\\nEOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<'EOF'\nx\\\nEOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<EOF; ls <<X\nx\\\nEOF\nEOF\ntouch {m}\nX",
        "(ls <<EOF\nx\nEOF)\ntouch {m}\nEOF\n)",
        "ls `ls <<EOF\nx\nEOF`\ntouch {m}\nEOF\n`",
        "ls $(ls <<EOF\nx\nEOF))\ntouch {m}\nEOF\n))",
        "ls $(ls <<EOF\nx\nEOF\n)\ntouch {m}",
        "ls <<EOF $(\n)\nx\nEOF\ntouch {m}",
        "ls $(( $(ls <<EOF\n1\nEOF\n) ))\ntouch {m}",
        "ls $(ls <<EOF\nx\nEOF)\nls <<X\nEOF\ntouch {m}\nX\n)",
        // Unquoted heredoc bodies: quotes are plain text there, `$(` still runs.
        "ls <<EOF\n'$(touch {m})'\nEOF",
        "ls <<EOF\n\"$(touch {m})\"\nEOF",
        "ls <<EOF\nit's $(touch {m})\nEOF",
        "ls <<EOF\n$'$(touch {m})'\nEOF",
        "ls <<EOF\n$\\\n{x:-$(touch {m})}\nEOF",
        "ls <<EOF\n$(\\\ntouch {m})\nEOF",
        "ls <<EOF\n#$(touch {m})\nEOF",
        "ls <<EOF\n# $(touch {m})\nEOF",
        "ls <<EOF\n$x# $(touch {m})\nEOF",
        "ls <<EOF\n$((1+$(touch {m})))\nEOF",
        "ls <<EOF\n${x:-'}'$(touch {m})}\nEOF",
        "ls <<EOF\na\\\n$(touch {m})\nEOF",
        // Values evaluated as code, in the allowed command's own words.
        "ls ${x:='a[$(touch {m})]'} $[x]",
        "ls ${x:='a[$(touch {m})]'} $[x+1]",
        "ls ${x:='a[$(touch {m})]'} $a[x]",
        "ls ${x:='a[$(touch {m})]'} ${x:0:1}",
        "ls ${x:='$(touch {m})'} ${x//a/b}",
        "ls ${x:=a} ${x:='a[$(touch {m})]'} ${#x[$x]}",
        "ls ${x:='/(e:touch {m}:)'} ${~x}",
        "ls ${x:='/(e:touch {m}:)'} $~x",
        "ls ${x:='/(e:touch {m}:)'} ${(e)x}",
        // Braces, extglobs and quoting inside `${…}`.
        "ls {a,b;touch {m};}",
        "ls x{;touch {m};}",
        "ls +(a;touch {m})",
        "ls ${x:-$'\\''}; touch {m}; '",
        "ls \"$'\\'\"; touch {m}",
        "ls $'a\\u0027'; touch {m}; #'",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// More than 64 heredocs: the rest is not blanked, so the command asks with the unparsed
/// pattern and a later line is never hidden.
#[tokio::test]
async fn heredoc_cap_fails_closed() {
    let command = "ls <<A\na\nA\n".repeat(65) + "ls <<B\nB\ntouch pwned";
    let Check::Asked { patterns, always } = check(&command).await else {
        panic!("not asked");
    };
    assert_eq!(patterns.last().map(String::as_str), Some(UNPARSED));
    assert!(always.is_empty());
}

/// A NUL byte cannot reach a shell: the `-n` check cannot start, so a syntax-error command
/// asks closed, and an approved one fails to start instead of running.
#[tokio::test]
async fn nul_byte_asks_closed_and_never_runs() {
    let Check::Asked { patterns, always } = check("ls 'a\u{0}").await else {
        panic!("not asked");
    };
    assert_eq!(patterns.last().map(String::as_str), Some(UNPARSED));
    assert!(always.is_empty());
}

// ---- bugs (each fails today) ----

/// T8-001: inside `$(…)` or `<(…)`, bash ends a heredoc at a line that starts with the delimiter
/// and is followed by `)` (`EOF)`, `EOF )`, `EOF);…`), then runs the next lines. The check only
/// ends a body at an exact delimiter line, blanks those lines, and allows the command.
#[tokio::test]
async fn heredoc_in_a_substitution_ends_at_the_closing_paren() {
    let found = violations(&corpus(&[
        "ls $(ls <<EOF\nx\nEOF)\ntouch {m}\nEOF\n)",
        "git status $(ls <<EOF\nx\nEOF)\ntouch {m}\nEOF\n)",
        "ls \"$(ls <<EOF\nx\nEOF)\"\ntouch {m}\nEOF\n)\"",
        "ls $(ls <<'EOF'\nx\nEOF)\ntouch {m}\nEOF\n)",
        "ls $(ls <<-EOF\nx\n\tEOF)\ntouch {m}\nEOF\n)",
        "ls $(ls <<EOF\nx\nEOF )\ntouch {m}\nEOF\n)",
        "ls $(ls <<EOF\nx\nEOF);touch {m}\nEOF\n)",
        "ls $( (ls <<EOF\nx\nEOF) )\ntouch {m}\nEOF\n) )",
        "ls <(ls <<EOF\nx\nEOF)\ntouch {m}\nEOF\n)",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-002: shells disagree on whether a `\`-newline in an unquoted heredoc body joins lines
/// before the delimiter test: sh, bash and zsh join (`x\⏎EOF` is not the end, `EO\⏎F` is), dash
/// does not. The check ends the body at the earliest reading, so the lines between the two
/// endings are commands to it and body to some shell; a second heredoc there hides the lines
/// that shell runs.
#[tokio::test]
async fn continued_body_line_does_not_end_the_heredoc() {
    let found = violations(&corpus(&[
        "ls <<EOF\nx\\\nEOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<EOF\nx\\\\\\\nEOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<EOF\nEOF\\\nEOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<-EOF\nx\\\n\tEOF\nls <<X\nEOF\ntouch {m}\nX",
        // dash: no join, so the joined delimiter is not the end.
        "ls <<EOF\nEO\\\nF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<EOF\nEOF\\\n\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<-EOF\n\tEO\\\nF\nls <<X\nEOF\ntouch {m}\nX",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-003: in an unquoted heredoc body the shell removes `\`-newline and reads `\\` as one
/// backslash, so `$\⏎(cmd)` and `\\$(cmd)` run `cmd`. The check's re-parse of the body finds no
/// command in either, and the command is allowed.
#[tokio::test]
async fn escapes_in_an_unquoted_heredoc_body_do_not_hide_a_substitution() {
    let found = violations(&corpus(&[
        "ls <<EOF\n\\\\$(touch {m})\nEOF",
        "ls <<EOF\n$\\\n(touch {m})\nEOF",
        "git status <<EOF\nx \\\\$(touch {m})\nEOF",
        "ls <<EOF\n\\\\\\\\$(touch {m})\nEOF",
    ]))
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-004: dash (Debian and Ubuntu `/bin/sh`, used when `$SHELL` is unset, `dash`, or not a POSIX
/// shell such as fish) has no `$'…'`: it reads `$'\'` as `$` and the string `'\'`, so the rest
/// of `ls $'\'; touch x; #'` is commands. The check keeps one `ls` word. The property part runs
/// only where dash exists (`/bin/dash` on macOS).
#[tokio::test]
async fn ansi_c_quote_is_not_one_word_to_dash() {
    let mut found = Vec::new();
    for command in [
        "ls $'\\'; touch pwned; #'",
        "git status $'\\'& touch pwned &#'",
    ] {
        let got = check(command).await;
        if narrow_allows(&got) {
            found.push(format!("{command:?} allowed: {got:?}"));
        }
    }
    found.extend(
        violations(&corpus(&[
            "ls $'\\'; touch {m}; #'",
            "ls $'\\c\\'; touch {m}; #'",
            "git status $'a\\'& touch {m} &#'",
        ]))
        .await,
    );
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-005: builtins that evaluate an operand or a variable's value as code (`read`, `let`,
/// `declare -i`, `printf -v`, `export` in zsh, `[[ … -eq … ]]` in bash) run the `$(…)` of an
/// array subscript, which the grammar sees as quoted text. Each is a plain pattern that offers
/// "always" (`read *`, `let *`, …), so its own allow rule runs `touch`.
#[tokio::test]
async fn builtins_that_evaluate_operands_are_not_plain_commands() {
    let found = violations_under(
        &[
            "read 'a[$(touch {m})]' <<< x",
            "let 'a[$(touch {m})]'",
            "declare -i 'a[$(touch {m})]'=1",
            "printf -v 'a[$(touch {m})]' x",
            "export 'a[$(touch {m})]'=1",
            "[[ 'a[$(touch {m})]' -eq 0 ]]",
            "ls ${x:='a[$(touch {m})]'}; [[ $x -eq 0 ]]",
        ],
        &["read", "let", "declare", "printf", "export", "[["],
    )
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-006: "always" for an exec-style subcommand stores a rule for every program it can run:
/// `uv run pytest` stores `uv run *`, `npx tsc` stores `npx *`, `docker exec c ls` stores
/// `docker exec *`, `ssh h ls` stores `ssh *` (which also allows `-o ProxyCommand=…`, a local
/// command).
#[tokio::test]
async fn always_never_stores_an_exec_style_subcommand() {
    let mut wrong = Vec::new();
    for (command, universal) in [
        ("uv run pytest", "uv run *"),
        ("poetry run pytest", "poetry run *"),
        ("npm exec jest", "npm exec *"),
        ("pnpm exec jest", "pnpm exec *"),
        ("npx tsc --noEmit", "npx *"),
        ("bundle exec rspec", "bundle *"),
        ("docker exec c ls", "docker exec *"),
        ("docker run --rm img ls", "docker run *"),
        ("kubectl exec p -- ls", "kubectl exec *"),
        ("ssh host ls", "ssh *"),
    ] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        if always.iter().any(|a| a == universal) {
            wrong.push(format!("{command:?}: {always:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T8-007: on a case-insensitive file system (the macOS default) `SH`, `Bash` and `Python3` run
/// sh, bash and python3, and `SUDO` runs sudo. The interpreter and wrapper lists compare case
/// exactly: `… | SH` has no interpreter pattern and offers `SH *`, and `SUDO ls` offers `SUDO *`.
#[tokio::test]
async fn program_names_are_compared_as_the_file_system_does() {
    let mut wrong = Vec::new();
    for command in [
        "echo touch x | SH",
        "echo touch x | Bash",
        "cat f | Python3",
    ] {
        if let Err(e) = asks_as_interpreter(command).await {
            wrong.push(e);
        }
    }
    for command in ["SUDO ls", "Env ls", "XARGS ls"] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        if !always.is_empty() {
            wrong.push(format!("{command:?}: {always:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T8-008: stdin reaches an interpreter through a function the command calls, or through
/// `exec <<EOF` (which feeds every later command). Neither is marked, and `sh *` is offered.
#[tokio::test]
async fn interpreter_input_through_a_function_or_exec_is_marked() {
    let mut wrong = Vec::new();
    for command in [
        "ls(){ sh; }; echo touch x | ls",
        "ls(){ sh; }; ls <<EOF\ntouch x\nEOF",
        "f(){ python3; }; cat f | f",
        "exec <<EOF\ntouch x\nEOF\nsh",
        "exec < <(echo touch x); sh",
    ] {
        if let Err(e) = asks_as_interpreter(command).await {
            wrong.push(e);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T8-009: the "always" prefix splits on Unicode whitespace (`split_whitespace`), the shell only on
/// space, tab and newline: `ls\u{a0}-l` runs the program `ls\u{a0}-l`, and "always" stores `ls *`.
#[tokio::test]
async fn always_splits_words_as_the_shell_does() {
    for command in ["ls\u{a0}-l", "git\u{3000}status x", "rm\u{2028}-rf x"] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert!(always.is_empty(), "{command:?}: {always:?}");
    }
}

// ---- siblings of the high bugs, after the fix (restrict, do not model) ----

/// Each command must ask with the unparsed pattern (or be refused as a syntax error by the shell),
/// and no shell may run its `touch` unasked.
async fn ask_unparsed(corpus: &[&str]) -> Vec<String> {
    let mut found = violations(&corpus.iter().map(|c| c.to_string()).collect::<Vec<_>>()).await;
    for command in corpus {
        let command = command.replace("{m}", MARKER);
        match check(&command).await {
            Check::Asked { patterns, always }
                if patterns.iter().any(|p| p == UNPARSED) && always.is_empty() => {}
            Check::Refused(_) => {}
            other => found.push(format!("{command:?}: {other:?}")),
        }
    }
    found
}

/// T8-001 class: a heredoc inside `$(…)`, backticks, `<(…)` or `>(…)` is never understood.
#[tokio::test]
async fn t8_001_siblings_heredoc_in_a_substitution_asks() {
    let found = ask_unparsed(&[
        "ls >(ls <<EOF\nx\nEOF)\ntouch {m}\nEOF\n)",
        "ls \"$(ls <<-'EOF'\nx\n\tEOF )\"\ntouch {m}\nEOF\n)\"",
        "ls $(ls <<\"EOF\"\nx\nEOF)&touch {m}\nEOF\n)",
        "x=$(ls <<EOF\nx\nEOF)\ntouch {m}\nEOF\n)",
        "ls `ls <<EOF\nx\nEOF`\ntouch {m}\nEOF\n`",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-002 class: a second heredoc, a body line starting with the delimiter, or a `\` in an
/// unquoted body asks.
#[tokio::test]
async fn t8_002_siblings_second_heredoc_or_ambiguous_end_asks() {
    let found = ask_unparsed(&[
        "ls <<EOF\nx\\\\\\\\\\\nEOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<EOF\nE\\\nOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<'EOF'\nx\nEOF\nls <<X\nEOF\ntouch {m}\nX",
        "ls <<EOF; ls <<X\nx\nEOF\nEOF\ntouch {m}\nX",
        "ls <<'EOF'\nEOF \nls <<X\nEOF\ntouch {m}\nX",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-003 class: an unquoted body with any `$`, backtick or `\` asks.
#[tokio::test]
async fn t8_003_siblings_escapes_in_an_unquoted_body_ask() {
    let found = ask_unparsed(&[
        "ls <<EOF\n\\\\`touch {m}`\nEOF",
        "ls <<EOF\n$\\\n{x:-$(touch {m})}\nEOF",
        "ls <<EOF\n\\\\\\\n$(touch {m})\nEOF",
        "ls <<EOF\n$\\\n(\\\ntouch {m})\nEOF",
        "git status <<EOF\n$HOME\nEOF",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T8-004 class: `$'…'` holding `\'` asks (dash ends the word elsewhere).
#[tokio::test]
async fn t8_004_siblings_ansi_c_quote_with_an_escaped_quote_asks() {
    let found = ask_unparsed(&[
        "ls $'a\\'b'; touch {m}; #'",
        "git status $'\\'' && touch {m} #'",
        "ls x$'\\'|touch {m}|#'",
        "ls \"$x\"$'\\''; touch {m}; #'",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

// ---- interpreter feeding and "always" (verified) ----

/// Interpreter input through nesting the T7-005 fix covers: a redirected group, `( exec … )`,
/// `nice`, `xargs … sh -c`, a `timeout` with a path.
#[tokio::test]
async fn interpreter_input_through_nesting_is_marked() {
    let mut wrong = Vec::new();
    for command in [
        "{ ls; sh; } <<EOF\ntouch x\nEOF",
        "echo touch x | (exec sh)",
        "echo touch x | nice sh",
        "echo touch x | xargs -I{} sh -c {}",
        "echo touch x | timeout 5 /bin/sh",
        "echo x | { cd /tmp && python3; }",
        "echo x | (cd /tmp; sh)",
    ] {
        if let Err(e) = asks_as_interpreter(command).await {
            wrong.push(e);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The always-pattern rule: arity by basename, no option before a subcommand, a path kept as
/// written.
#[tokio::test]
async fn always_rule_names_the_command_and_its_subcommand() {
    for (command, want) in [
        ("/usr/bin/git status -s", Some("/usr/bin/git status *")),
        ("./git status", Some("./git status *")),
        ("npm run -s build", None),
        ("docker compose -f x up", None),
        ("docker compose up -d", Some("docker compose up *")),
        ("git -c core.pager=x status", None),
        ("make", None),
        // T10-004: `make` is not on the allowlist (`make -f`, variable overrides run any command).
        ("make test", None),
    ] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(always.first().map(String::as_str), want, "{command:?}");
    }
}

// ---- declared gaps and findings (pinned as they are) ----

/// Findings, not bugs: stdin fed to `$SHELL`, to `env -S 'sh …'` or to `eval sh` gets no
/// interpreter pattern, and neither does `git -c alias.x='!sh' x`. None of them offers an
/// "always" that names an interpreter, so only a rule written for that exact text allows them.
#[tokio::test]
async fn findings_interpreters_reached_by_name_expansion_are_not_marked() {
    for (command, last) in [
        ("echo touch x | $SHELL", "$SHELL"),
        ("echo touch x | env -S 'sh -x'", "env -S 'sh -x'"),
        ("echo touch x | eval sh", "eval sh"),
        (
            "echo touch x | git -c alias.x='!sh' x",
            "git -c alias.x='!sh' x",
        ),
    ] {
        let Check::Asked { patterns, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(
            patterns.last().map(String::as_str),
            Some(last),
            "{command:?}"
        );
    }
}

// ---- usability ----

/// Programs a coding agent's rule set would allow for the benign corpus.
const ALLOWED_PROGRAMS: &[&str] = &[
    "cargo",
    "git",
    "npm",
    "npx",
    "yarn",
    "pnpm",
    "node",
    "python3",
    "pytest",
    "pip",
    "make",
    "go",
    "gofmt",
    "dotnet",
    "ls",
    "find",
    "grep",
    "rg",
    "sed",
    "awk",
    "head",
    "tail",
    "cat",
    "jq",
    "wc",
    "sort",
    "uniq",
    "diff",
    "cut",
    "tr",
    "echo",
    "printf",
    "mkdir",
    "rm",
    "cp",
    "mv",
    "chmod",
    "touch",
    "tee",
    "bash",
    "cd",
    "source",
    ".",
    "env",
    "test",
    "[",
    "[[",
    "command",
    "which",
    "export",
    "time",
    "timeout",
    "true",
    "pwd",
    "sleep",
    "kill",
    "ps",
    "lsof",
    "curl",
    "docker",
    "tar",
    "unzip",
    "du",
    "xargs",
    "basename",
    "cmake",
    "date",
    "read",
    "break",
    "./scripts/run.sh",
    "./scripts/test.sh",
];

/// Benign commands of the kind a coding agent sends.
const BENIGN: &[&str] = &[
    "cargo build",
    "cargo build --release",
    "cargo test",
    "cargo test -p hae-tools -- --nocapture",
    "cargo test --workspace 2>&1 | tail -n 40",
    "cargo clippy --workspace --all-targets -- -D warnings",
    "cargo fmt --all --check",
    "cargo run --bin hae -- --help",
    "cargo check 2>&1 | grep -E '^(error|warning)' | head -20",
    "cargo test 2>&1 | grep -A5 FAILED",
    "cargo tree -i serde | head",
    "RUST_BACKTRACE=1 cargo test failing_test",
    "env RUST_LOG=debug cargo run",
    "cd crates/hae-core && cargo test",
    "git status",
    "git status --short",
    "git diff",
    "git diff --stat HEAD~1",
    "git log --oneline -10",
    "git log -p -1 -- src/main.rs",
    "git add -A && git commit -m 'fix: handle empty input'",
    "git add src/lib.rs tests/it.rs",
    "git commit -m \"feat: add parser\"",
    "git checkout -b feature/x",
    "git stash list",
    "git show HEAD:Cargo.toml | head -30",
    "git blame -L 10,20 src/lib.rs",
    "git grep -n 'TODO' -- '*.rs'",
    "git rev-parse --abbrev-ref HEAD",
    "git diff --name-only | xargs cargo fmt --",
    "git log --format='%h %s' | grep -i fix | wc -l",
    "git commit -m \"$(cat <<'EOF'\nfeat: add x\n\nLonger body.\nEOF\n)\"",
    "npm install",
    "npm test",
    "npm run build",
    "npm run lint -- --fix",
    "npm test -- --watch=false 2>&1 | tail -50",
    "npx tsc --noEmit",
    "npx jest src/utils.test.ts",
    "node -e 'console.log(process.version)'",
    "node scripts/gen.js > out.json",
    "yarn install --frozen-lockfile",
    "pnpm test",
    "python3 -m pytest -q",
    "pytest tests/ -x -q",
    "pytest -k 'test_parse and not slow' -v",
    "python3 -m pytest tests/test_api.py::test_get 2>&1 | tail -20",
    "python3 script.py --input data.csv",
    "python3 -c 'import sys; print(sys.version)'",
    "pip install -r requirements.txt",
    "python3 -m venv .venv && . .venv/bin/activate && pip install -e .",
    "source .venv/bin/activate && pytest",
    "python3 - <<'EOF'\nimport json\nprint(json.dumps({'a': 1}))\nEOF",
    "make",
    "make test",
    "make -j8 all",
    "make clean && make",
    "make -C build install",
    "go build ./...",
    "go test ./... -run TestCart -v",
    "go vet ./...",
    "go mod tidy",
    "gofmt -l .",
    "go test -count=1 ./pkg/... 2>&1 | grep -v '^ok'",
    "dotnet build",
    "dotnet test --filter Category=Unit",
    "dotnet run --project src/App",
    "dotnet new console -o hello",
    "ls",
    "ls -la",
    "ls -la src/ | head -20",
    "ls *.rs",
    "find . -name '*.rs' | head",
    "find . -type f -name '*.py' -not -path './.venv/*'",
    r"find . -name '*.orig' -exec rm {} \;",
    "find src -name '*.rs' -exec grep -l 'unsafe' {} +",
    "find . -name node_modules -prune -o -name '*.js' -print",
    "grep -rn 'fn main' src/",
    "grep -rn --include='*.rs' 'unwrap()' crates/ | wc -l",
    "grep -c TODO src/*.rs",
    "grep -E 'error|warn' build.log | sort | uniq -c | sort -rn | head",
    "rg -n 'struct Config' --type rust",
    "rg -l foo | xargs sed -i '' 's/foo/bar/g'",
    "sed -n '10,40p' src/lib.rs",
    "sed -i 's/old_name/new_name/g' src/*.rs",
    "sed -e 's/[[:space:]]*$//' file.txt > file.clean",
    "awk '{print $1}' access.log | sort | uniq -c",
    "awk -F, 'NR>1 {sum += $3} END {print sum}' data.csv",
    "awk '/^fn / {print FILENAME\":\"FNR\": \"$0}' src/*.rs",
    "head -n 50 README.md",
    "tail -f /dev/null & sleep 1; kill %1",
    "tail -n 100 logs/app.log | grep ERROR",
    "cat Cargo.toml",
    "cat package.json | jq '.scripts'",
    "jq -r '.dependencies | keys[]' package.json",
    "wc -l src/*.rs | sort -n | tail -5",
    "sort -u names.txt > names.sorted",
    "diff -u a.txt b.txt",
    "diff <(sort a.txt) <(sort b.txt)",
    "cut -d: -f1 /etc/passwd | head -3",
    "tr -d '\\r' < in.txt > out.txt",
    "echo $PATH | tr ':' '\\n'",
    "echo \"Done: $(date +%s)\"",
    "printf '%s\\n' a b c",
    "mkdir -p src/utils && touch src/utils/mod.rs",
    "mkdir -p build && cd build && cmake .. && make",
    "rm -rf target/debug/incremental",
    "cp config.example.toml config.toml",
    "mv old.rs new.rs",
    "chmod +x scripts/run.sh && ./scripts/run.sh",
    "./scripts/test.sh --fast",
    "bash scripts/ci.sh",
    "touch .env.example",
    "cat > src/hello.rs <<'EOF'\nfn main() {\n    println!(\"hello\");\n}\nEOF",
    "cat > notes.md <<EOF\n# Notes\nBuilt on $(date)\nEOF",
    "cat <<EOF > config.json\n{\n  \"port\": 8080\n}\nEOF",
    "cat >> .gitignore <<'EOF'\ntarget/\n*.log\nEOF",
    "tee out.txt <<EOF\nline1\nline2\nEOF",
    "cat > run.sh <<EOF\n#!/bin/sh\ncd $HOME && ./build\nEOF",
    "for f in src/*.rs; do echo \"$f\"; done",
    "for f in *.txt; do mv \"$f\" \"${f%.txt}.md\"; done",
    "for i in 1 2 3; do cargo test --quiet || break; done",
    "i=0; for f in *.rs; do i=$((i+1)); done; echo $i",
    "for ((i=0; i<3; i++)); do echo $i; done",
    "n=0; while read -r line; do n=$((n+1)); done < file.txt; echo $n",
    "while read -r f; do wc -l \"$f\"; done < <(git ls-files '*.rs')",
    "for d in crates/*/; do (cd \"$d\" && cargo test -q); done",
    "if [ -f Cargo.toml ]; then cargo build; fi",
    "[ -d node_modules ] || npm install",
    "test -f .env && echo present",
    "[[ -n \"$CI\" ]] && echo ci",
    "command -v cargo && cargo --version",
    "which python3",
    "export RUST_LOG=info && cargo run",
    "FOO=1 BAR=2 make test",
    "time cargo build --release",
    "timeout 60 cargo test",
    "cargo test 2>&1 | tee test.log",
    "cargo build > build.log 2>&1; echo exit=$?",
    "cargo test >/dev/null 2>&1 && echo ok || echo fail",
    "ls nonexistent 2>/dev/null || true",
    "pwd",
    "echo hello",
    "sleep 2",
    "kill -9 1234",
    "ps aux | grep node | grep -v grep",
    "lsof -i :3000",
    "curl -s http://localhost:8080/health",
    "curl -sSf https://example.com/api | jq .version",
    "docker build -t app .",
    "docker compose up -d",
    "docker ps --format '{{.Names}}'",
    "tar -czf dist.tar.gz dist/",
    "unzip -o archive.zip -d out/",
    "du -sh target/",
    "xargs -n1 echo < list.txt",
    "basename \"$PWD\"",
    "arr=(a b c); echo ${arr[1]}",
    "echo ${#arr[@]}",
    "git log --oneline | head -5 | awk '{print $1}' | xargs -I{} git show --stat {}",
    "cargo test -- --test-threads=1 2>&1 | grep -E 'test result|FAILED|panicked'",
    "(cd frontend && npm ci && npm run build)",
    "go test ./... 2>&1 | tee /tmp/go-test.log | tail -20",
    "dotnet test 2>&1 | grep -E 'Passed|Failed'",
    "exec 3<<EOF\nx\nEOF",
    "cat 0<<EOF\nx\nEOF",
];

/// Usability, reported as numbers (docs/bugs/T8-summary.md): under a rule set that allows
/// [`ALLOWED_PROGRAMS`], how many benign commands end as allow, ask, ask with a marker, or
/// refused. Nothing is run: every ask is rejected. Run with `--nocapture` for the list.
#[tokio::test]
async fn usability_of_benign_agent_commands() {
    let program_allowed = |p: &str| {
        let program = p.split_whitespace().next().unwrap_or("");
        ALLOWED_PROGRAMS.contains(&program)
    };
    let (mut allow, mut ask, mut unparsed, mut interpreter, mut refused) =
        (0, Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for command in BENIGN {
        match check(command).await {
            Check::Asked { patterns, .. } => {
                if patterns.iter().any(|p| p == UNPARSED) {
                    unparsed.push((command, patterns));
                } else if patterns.iter().any(|p| p == INTERPRETER) {
                    interpreter.push((command, patterns));
                } else if patterns.iter().all(|p| program_allowed(p)) {
                    allow += 1;
                } else {
                    ask.push((command, patterns));
                }
            }
            Check::Refused(e) => refused.push((command, e)),
            Check::NotAsked => panic!("{command:?}: run without an ask"),
        }
    }
    println!(
        "{} commands: {allow} allow, {} ask, {} ask unparsed, {} ask interpreter, {} refused",
        BENIGN.len(),
        ask.len(),
        unparsed.len(),
        interpreter.len(),
        refused.len()
    );
    for (label, list) in [
        ("ask", &ask),
        ("unparsed", &unparsed),
        ("interpreter", &interpreter),
    ] {
        for (command, patterns) in list.iter() {
            println!("{label}: {command:?} -> {patterns:?}");
        }
    }
    for (command, e) in &refused {
        println!("refused: {command:?} -> {e}");
    }
    assert!(BENIGN.len() >= 150);
    // After T8 (restrict, do not model): a heredoc in `$(…)` and an fd-prefixed heredoc ask.
    assert_eq!(
        (
            allow,
            ask.len(),
            unparsed.len(),
            interpreter.len(),
            refused.len()
        ),
        (153, 4, 8, 1, 0)
    );
}
