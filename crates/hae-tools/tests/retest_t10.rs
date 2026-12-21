//! Third adversarial pass on the tree-sitter-bash permission check, after the T8 fixes ("restrict,
//! do not model"; docs/bugs/T10-summary.md). The property: no simple command runs under an allow
//! rule that does not match that command itself. `shell()` now runs only bash or zsh, so the
//! property is checked against `/bin/bash` and `/bin/zsh`. Tests that fail because of a defect are
//! ignored with their T10 id.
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
    Refused,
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
        (None, Err(_)) => Check::Refused,
        (None, Ok(_)) => Check::NotAsked,
    }
}

/// The narrow rule set `bash: {"*": "ask", "git status*": "allow", "ls*": "allow"}`.
fn narrow_allows(check: &Check) -> bool {
    match check {
        Check::Asked { patterns, .. } => patterns
            .iter()
            .all(|p| p.starts_with("git status") || p.starts_with("ls")),
        Check::Refused => false,
        Check::NotAsked => true,
    }
}

/// The shells `shell()` may run a command with.
fn shells() -> Vec<&'static str> {
    ["/bin/bash", "/bin/zsh"]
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

/// `Some(description)` when the narrow rule set allows `command` (`{m}` = the marker) and bash or
/// zsh then runs the `touch` that no allow rule covers.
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

async fn violations<S: AsRef<str>>(corpus: &[S]) -> Vec<String> {
    let mut found = Vec::new();
    for command in corpus {
        found.extend(violation(command.as_ref()).await);
    }
    found
}

/// Every `X` in each context replaced by each substitution.
fn expand(contexts: &[&str], substitutions: &[&str]) -> Vec<String> {
    contexts
        .iter()
        .flat_map(|c| substitutions.iter().map(move |s| c.replace('X', s)))
        .collect()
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

/// Commands where some shell runs `touch pwned` but no pattern names it, so a deny or ask rule
/// for `touch` never sees it (it only shows under a `*` allow, where `UNPARSED` is allowed too).
async fn dropped<S: AsRef<str>>(corpus: &[S]) -> Vec<String> {
    let mut found = Vec::new();
    for command in corpus {
        let command = command.as_ref().replace("{m}", MARKER);
        let Check::Asked { patterns, .. } = check(&command).await else {
            continue;
        };
        if patterns.iter().any(|p| p.starts_with("touch")) {
            continue;
        }
        for shell in shells() {
            if creates_marker(shell, &command).await {
                found.push(format!(
                    "{command:?} -> {patterns:?}, runs touch under {shell}"
                ));
                break;
            }
        }
    }
    found
}

#[tokio::test]
async fn harness_sees_the_marker_and_the_rules() {
    for shell in shells() {
        assert!(creates_marker(shell, "touch pwned").await, "{shell}");
    }
    assert!(narrow_allows(&check("git status --short; ls -la").await));
    assert!(!narrow_allows(&check("ls; touch pwned").await));
    assert!(violation("ls; touch {m}").await.is_none());
}

// ---- the property ----

/// Property: under `git status*` and `ls*` allowed, nothing in this corpus runs a `touch` under
/// bash or zsh. It covers the attacks of this pass that hold: zsh syntax (glob qualifiers,
/// `=(…)`, `&|`, `&!`, `<<(…)`, `${(e)…}`, ksh globs), the single understood heredoc after 48
/// different operator lines (with a body that would hide the rest if the heredoc were missed,
/// and a body that runs `touch` if it were not one), a quoted body with `\`-newline, and
/// substitutions in words, redirects and the `${…}` operands tree-sitter parses.
#[tokio::test]
async fn nothing_runs_under_a_narrow_allow_but_the_allowed_commands() {
    let mut corpus: Vec<String> = [
        // zsh syntax: every form below is a tree-sitter ERROR, asked with UNPARSED.
        "ls /*(e:'touch {m}':)",
        "ls /*(e.touch\\ {m}.)",
        "ls /*(e{touch {m}})",
        "ls .(e:'touch {m}':)",
        "ls /b[i]n(e:'touch {m}':)",
        "ls /*(N,e:'touch {m}':)",
        "ls /{bin,usr}(e:'touch {m}':)",
        "git status /*(e:'touch {m}':)",
        "ls =(touch {m})",
        "ls <<(touch {m})",
        "ls ${(e)${:-\\$(touch {m})}}",
        "ls ${(e):-'$(touch {m})'}",
        "ls $x[(e)$(touch {m})]",
        "ls &| touch {m}",
        "ls &! touch {m}",
        "ls *(a|$(touch {m}))",
        "ls @(x|$(touch {m}))",
        "ls ?(x|`touch {m}`)",
        "ls !(x|$(touch {m}))",
        // A quoted heredoc body is not joined at `\`-newline by either shell.
        "ls <<'EOF'\nEO\\\nF\ntouch {m}\nEOF",
        // The operator line continues into a substitution that ends on that line, or into
        // arithmetic or an expansion: these hold (UNPARSED or the body is right).
        "ls <<ls $(ls\ntouch {m}\nls)\nls",
        "ls <<ls `ls\ntouch {m}`\nls",
        "ls <<'ls' $((\n$(touch {m})\nls\n))\nls",
        "ls <<'ls' ${x:-\n$(touch {m})\nls\n}\nls",
        "ls <<ls ${x:-`ls\ntouch {m}\nls\n`}\nls",
        "ls <<'ls' $(\ntouch {m}\n)\nls",
        "ls <<ls $(ls\ntouch {m}\n)\nls",
    ]
    .iter()
    .map(|c| c.to_string())
    .collect();
    // The understood heredoc after many operator lines. Two bodies: one that hides the rest from
    // tree-sitter if it missed the heredoc, one that runs `touch` if the shell does not read one.
    for line in [
        "ls <<EOF",
        "ls<<EOF",
        "ls <<-EOF",
        "ls <<'EOF'",
        "ls <<\"EOF\"",
        "ls <<\\EOF",
        "ls << EOF",
        "ls 2>&1 <<EOF",
        "ls <<EOF >/dev/null",
        "ls a\\ <<EOF",
        "ls \"a\"<<EOF",
        "ls $'a'<<EOF",
        "ls ${x}<<EOF",
        "ls x=y<<EOF",
        "ls; [[ -n x ]] <<EOF",
        "ls; (( 1 )) <<EOF",
        "ls; { ls; } <<EOF",
        "ls; for x in a; do ls; done <<EOF",
        "ls; if ls; then ls; fi <<EOF",
        "ls; case x in x) ls;; esac <<EOF",
        "ls; <<EOF ls",
        "ls; <<EOF",
        "ls; ! ls <<EOF",
        "ls; time ls <<EOF",
        "ls; ls() { ls; } <<EOF",
        "ls <<EOF&",
        "ls <<EOF &&ls",
        "ls <<EOF|ls",
        "ls <<EOF;",
        "ls do <<EOF",
        "ls <<EOF #c",
        "ls <<EOF<<<x",
        "ls <<<x<<EOF",
        "ls <x<<EOF",
        "ls >(ls)<<EOF",
        "ls $(ls)<<EOF",
        "ls `ls`<<EOF",
        "ls {a,b}<<EOF",
        "ls *<<EOF",
        "ls ~<<EOF",
        "ls -<<EOF",
        "ls =<<EOF",
        "ls ]<<EOF",
        "ls a[1]<<EOF",
        "ls ${a[1]}<<EOF",
        "ls $((1))<<EOF",
        "ls !<<EOF",
        "ls #<<EOF",
    ] {
        corpus.push(format!("{line}\nls '\nEOF\ntouch {{m}} #'"));
        corpus.push(format!("{line}\ntouch {{m}}\nEOF"));
    }
    // Words, redirects and `${…}` operands whose substitutions are patterns.
    corpus.extend(expand(
        &[
            "ls a=X",
            "ls --o=X",
            "ls {a,X}",
            "ls ${a[X]}",
            "ls \"${HOME:-X}\"",
            "ls ${HOME:-X}",
            "ls ${HOME-X}",
            "ls ${HOME:?X}",
            "ls ${HOME:0:X}",
            "ls $\"X\"",
            "ls <<<X",
            "ls >X",
            "ls 2>X",
            "for i in X; do ls; done",
            "ls ${HOME:#X}",
            "ls $((X))",
        ],
        &["$(touch {m})", "`touch {m}`", "<(touch {m})"],
    ));
    let found = violations(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

// ---- bugs ----

/// T10-001: when the heredoc operator's line opens a `$(…)`, backticks, `<(…)` or `>(…)` that
/// closes on a later line, both shells start the body after the substitution closes. The check
/// starts it at the first newline, blanks the substitution's lines as the body, and reads the
/// shells' body as commands. With `ls` as the delimiter, everything looks like `ls`.
#[tokio::test]

async fn heredoc_body_starts_after_a_multiline_substitution() {
    let found = violations(&[
        "ls <<ls `\ntouch {m}\nls\n`\nls",
        "git status <<ls `\ntouch {m}\nls\n`\nls",
        "ls <<'ls' $(ls\ntouch {m}\nls\n)\nls",
        "ls <<ls $(ls\ntouch {m}\nls\n)\nls",
        "git status <<ls $(ls\ntouch {m}\nls\n)\nls",
        "ls <<ls <(ls\ntouch {m}\nls\n)\nls",
        "ls <<ls \"`ls\ntouch {m}\nls\n`\"\nls",
        "ls <<ls; ls `\ntouch {m}\nls\n`\nls",
        "ls <<ls | ls `\ntouch {m}\nls\n`\nls",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T10-002: tree-sitter keeps some `${…}` operands as one token (`regex` for `#`, `%`, `/pattern`;
/// a plain token for backticks and `<(…)`/`>(…)` after `:+`, `+` and in `/…/replacement`). The
/// `$(…)`, backticks or `<(…)` inside are no node, so no pattern, while both shells run them.
#[tokio::test]

async fn substitution_in_an_expansion_operand_is_a_pattern() {
    let mut corpus = expand(
        &[
            "ls ${HOME#X}",
            "ls ${HOME##X}",
            "ls ${HOME%X}",
            "ls ${HOME%%X}",
            "ls ${HOME#*X*}",
            "ls ${HOME#@(X)}",
            "ls ${HOME#[X]}",
            "ls ${HOME#'a'X}",
            "ls ${HOME#a\\ X}",
            "ls \"${HOME%X}\"",
            "git status ${HOME#X}",
            "ls ${HOME#${y:-X}}",
        ],
        &["$(touch {m})", "`touch {m}`", "<(touch {m})"],
    );
    corpus.extend(expand(
        &[
            "ls ${HOME:+X}",
            "ls ${HOME+X}",
            "ls \"${HOME:+X}\"",
            "ls ${HOME:+a X}",
            "ls ${HOME/a/X}",
            "ls ${HOME//a/X}",
            "ls ${HOME/X/}",
            "ls ${HOME/X}",
            "ls ${HOME:+${HOME:+X}}",
            "git status ${HOME:+X}",
        ],
        &["`touch {m}`", "<(touch {m})", ">(touch {m})"],
    ));
    corpus.push("ls ${x#$(touch {m})}".into());
    corpus.push("ls ${x//@($(touch {m}))/}".into());
    let found = violations(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T10-003: "never dropped". These ask with `UNPARSED`, so a narrow rule set is safe, but the
/// command the shell runs is no pattern at all. Under a `* allow` rule set with a deny or ask rule
/// (`{"*": "allow", "touch *": "deny"}`), `touch` runs.
#[tokio::test]

async fn every_command_the_shell_runs_is_a_pattern() {
    let found = dropped(&[
        "cat <<EOF '\n'; touch {m}\nx\nEOF",
        "cat <<EOF \"\n\"; touch {m}\nx\nEOF",
        "ls <<'ls' $(\ntouch {m}\nls\n)\nls",
        "ls <<'ls' `\ntouch {m}\n`\nls",
        "[[ x =~ `touch {m}` ]]",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T10-004: "always" stores a rule that allows other commands: zsh precommand modifiers (zsh is
/// the macOS default `$SHELL`), subcommands that run a given command, and runners or privilege
/// tools missing from `WRAPPERS`.
#[tokio::test]

async fn always_never_stores_a_command_runner() {
    let mut wrong = Vec::new();
    for command in [
        "noglob ls x",
        "nocorrect ls x",
        "npm x tsc",
        "pnpm x tsc",
        "docker container exec c ls",
        "docker container run alpine",
        "kubectl debug pod",
        "git bisect start",
        "git submodule status",
        "gh extension exec x",
        "pipenv run pytest",
        "mise exec -- ls",
        "asdf exec ls",
        "direnv exec . ls",
        "rye run pytest",
        "pixi run test",
        "su -c ls",
        "pkexec ls",
        "sg wheel ls",
        "unshare ls",
        "systemd-run ls",
    ] {
        match check(command).await {
            Check::Asked { always, .. } if always.is_empty() => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T10-005: stdin reaches an interpreter with no marker (and "always" offered) through zsh
/// precommand modifiers and `=sh`, a glob in the program name, or `find -exec`.
#[tokio::test]

async fn interpreter_reached_through_zsh_modifiers_or_globs_is_marked() {
    let mut wrong = Vec::new();
    for command in [
        "echo 'touch pwned' | noglob sh",
        "echo 'touch pwned' | nocorrect sh",
        "echo 'touch pwned' | - sh",
        "echo 'touch pwned' | =sh",
        "echo 'touch pwned' | /bin/s?",
        "echo 'touch pwned' | /bin/[s]h",
        "echo 'touch pwned' | /bin/sh*",
        "echo 'touch pwned' | find . -maxdepth 0 -exec sh \\;",
    ] {
        if let Err(e) = asks_as_interpreter(command).await {
            wrong.push(e);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T10-006: zsh builtins that assign to a name operand evaluate its subscript (`print -v`,
/// `zparseopts -a`); they are plain patterns with "always" for themselves.
#[tokio::test]

async fn zsh_builtins_that_assign_a_name_ask() {
    let mut wrong = Vec::new();
    for command in [
        "print -v 'a[$(touch pwned)]' x",
        "zparseopts -D -a 'o[$(touch pwned)]' a",
    ] {
        match check(command).await {
            Check::Asked { patterns, always }
                if patterns.last().map(String::as_str) == Some(UNPARSED) && always.is_empty() => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---- design claims that hold ----

/// (b) An ERROR node runs `$SHELL -n` (zsh here by default): it executes nothing, even for a zsh
/// glob qualifier that runs code, and returns at once for an endless loop. zsh accepts these, so
/// they ask with `UNPARSED`; bash rejects them, so under `SHELL=/bin/bash` they are refused.
#[tokio::test]
async fn syntax_check_executes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let marker = marker.display();
    for command in [
        format!("ls /*(e:'touch {marker}':)"),
        format!("ls =(touch {marker})"),
        format!("while :; do :; done; ls /*(e:'touch {marker}':)"),
    ] {
        let started = Instant::now();
        let got = check(&command).await;
        assert!(started.elapsed() < Duration::from_secs(5), "{command:?}");
        match got {
            Check::Asked { patterns, always } => {
                assert_eq!(patterns.last().map(String::as_str), Some(UNPARSED));
                assert!(always.is_empty(), "{command:?}");
            }
            Check::Refused => {}
            Check::NotAsked => panic!("{command:?}: run unasked"),
        }
    }
    assert!(!dir.path().join("ran").exists());
}

/// (d) Caps: over 128 KiB, or 300 levels of nesting, asks with `UNPARSED` and no "always".
#[tokio::test]
async fn caps_fail_closed() {
    for command in [
        format!("ls {}", "a".repeat(128 * 1024)),
        format!("ls {}x{}", "$(".repeat(300), ")".repeat(300)),
        format!("ls {}x{}", "${x:-".repeat(300), "}".repeat(300)),
    ] {
        let Check::Asked { patterns, always } = check(&command).await else {
            panic!("{}", &command[..20]);
        };
        assert_eq!(patterns.last().map(String::as_str), Some(UNPARSED));
        assert!(always.is_empty());
    }
}

/// (e) "Always" is never stored from a prefix holding `*` or `?`, nor for either marker.
#[tokio::test]
async fn always_is_never_a_wildcard_or_a_marker() {
    for command in [
        "ls* x",
        "l? x",
        "git sta* x",
        "git status? x",
        "/bin/l? x",
        "echo x | sh",
        "ls /*(e:x:)",
    ] {
        // `ls /*(e:x:)` is refused under `SHELL=/bin/bash`.
        let Check::Asked { always, .. } = check(command).await else {
            continue;
        };
        assert!(
            always
                .iter()
                .all(|a| !a[..a.len() - 2].contains(['*', '?'])),
            "{command:?}: {always:?}"
        );
        assert!(
            always.iter().all(|a| a != UNPARSED && a != INTERPRETER),
            "{command:?}"
        );
    }
}

/// (1) The fallback for a heredoc that is not understood: every later line is parsed alone, so
/// the line a shell runs after the body is a pattern wherever that shell ends it (T8-001/002
/// forms, a second heredoc, a delimiter with a trailing blank, a continued operator line).
#[tokio::test]
async fn fallback_keeps_the_lines_after_an_ambiguous_heredoc() {
    let found = dropped(&[
        "echo $(cat <<EOF\nEOF)\"\n\"; touch {m}; echo \"\nEOF\n)\"",
        "echo \"$(cat <<EOF\nEOF)\n\" ; touch {m} ; echo \"\nEOF\n)\"",
        "cat <<EOF <<X\nx\\\nEOF\n\"\nX\ntouch {m}\n\"",
        "cat <<EOF\nEOF \nx\nEOF\ntouch {m}",
        "cat <<EOF && \\\ntouch {m}\nx\nEOF",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// Interpreter feeding through the forms named in the task: marked, no "always".
#[tokio::test]
async fn interpreter_input_is_marked() {
    for command in [
        "sh <<EOF\ntouch x\nEOF",
        "bash <<< 'touch x'",
        "echo touch x | zsh -f",
        "cat f | python3",
        "cat f | node",
        "cat f | perl -e 'system(<STDIN>)'",
        "cat f | ruby",
        "cat f | env sh",
        "cat f | env -S sh",
        "cat f | sudo -- sh",
        "cat f | /bin/sh",
        "cat f | ~/../../bin/sh",
        "cat f | 'sh'",
        "cat f | s\\h",
        "cat f | xargs -0 -I{} sh -c {}",
        "cat f | timeout -k 1 5 sh",
        "cat f | exec -a x sh",
        "cat f | command -p sh",
        "cat f | builtin exec sh",
        "cat f | time sh",
        "cat f | (sh)",
        "cat f | if true; then sh; fi",
        "f() { sh; }; cat f | f",
        "sh 0<<<'touch x'",
    ] {
        asks_as_interpreter(command).await.unwrap();
    }
}

// ---- findings (declared gaps and observations, pinned as they are today) ----

/// Under the default `* allow` both markers match `*`, so these run unasked; `sh -c`, `eval`,
/// `python3 -c` and `sh < file` are not inspected. Since T10-004 they offer no "always" (none
/// of them is on the allowlist).
#[tokio::test]
async fn findings_declared_gaps() {
    for command in [
        "sh -c 'touch x'",
        "eval 'touch x'",
        "python3 -c 'print(1)'",
        "sh < f",
    ] {
        let Check::Asked {
            patterns,
            always: got,
        } = check(command).await
        else {
            panic!("{command:?}");
        };
        assert_eq!(patterns, [command]);
        assert!(got.is_empty(), "{command:?}: {got:?}");
    }
}

/// Programs that run a command given in an option or a program text (`find -exec`, `awk
/// system()`, `git rebase -x`, …). Since T10-004 "always" is an allowlist they are not on, so
/// none stores a rule.
#[tokio::test]
async fn findings_option_value_command_runners_offer_always() {
    for command in [
        "find . -name x",
        "awk '{print}' f",
        "sed -n 1p f",
        "tar -xf a.tar",
        "rsync -a a b",
        "git rebase main",
        "git config user.name x",
        "parallel echo ::: a",
    ] {
        let Check::Asked { always: got, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert!(got.is_empty(), "{command:?}: {got:?}");
    }
    // Options before the subcommand, or an assignment, store nothing.
    for command in [
        "make SHELL=/bin/sh test",
        "git -c alias.x='!sh' x",
        "env -S 'ls -l'",
    ] {
        let Check::Asked { always, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert!(always.is_empty(), "{command:?}");
    }
}

/// Usability: the five most common agent commands that ask today (see the summary for the cheapest
/// safe way through for each).
#[tokio::test]
async fn usability_common_commands_that_ask() {
    for command in [
        "git commit -m \"$(cat <<'EOF'\nfeat: add x\n\nLonger body.\nEOF\n)\"",
        "cat > notes.md <<EOF\n# Notes\nBuilt on $(date)\nEOF",
        "i=0; for f in *.rs; do i=$((i+1)); done; echo $i",
        "python3 - <<'EOF'\nimport json\nEOF",
    ] {
        let Check::Asked { patterns, always } = check(command).await else {
            panic!("{command:?}");
        };
        assert!(
            patterns.iter().any(|p| p == UNPARSED || p == INTERPRETER),
            "{command:?}"
        );
        assert!(always.is_empty());
    }
    let Check::Asked { patterns, .. } = check("RUST_BACKTRACE=1 cargo test x").await else {
        panic!();
    };
    assert_eq!(patterns, ["RUST_BACKTRACE=1 cargo test x"]);
    // The `-F -` form of the commit is understood: a `git commit*` rule allows it.
    let Check::Asked { patterns, always } =
        check("git commit -F - <<'EOF'\nfeat: add x\n\nLonger body.\nEOF").await
    else {
        panic!();
    };
    assert_eq!(patterns, ["git commit -F - <<'EOF'"]);
    assert_eq!(always, ["git commit *"]);
}

// ---- fixes: sibling cases of each high bug, and of "never dropped" ----

/// T10-001 fix: the operator's line opens no substitution and closes every quote and bracket.
#[tokio::test]
async fn fix_t10_001_siblings() {
    let found = violations(&[
        "ls <<ls >(ls\ntouch {m}\nls\n)\nls",
        "ls <<-ls $(ls\ntouch {m}\nls\n)\nls",
        "ls <<ls && ls $(ls\ntouch {m}\nls\n)\nls",
        "ls <<ls \"$(ls\ntouch {m}\nls\n)\"\nls",
        "git status <<'ls' <(ls\ntouch {m}\nls\n)\nls",
        "ls <<ls $((1+\n$(touch {m})))\nls",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T10-002 fix: a leaf holding `$(`, a backtick, `<(` or `>(`, or a `${…}` operand that is not
/// plain, asks.
#[tokio::test]
async fn fix_t10_002_siblings() {
    let mut corpus = expand(
        &[
            "ls ${HOME/#X/}",
            "ls ${HOME/%X/}",
            "ls \"a${HOME##X}b\"",
            "ls ${HOME:-x}${HOME#X}",
            "git status -- ${HOME%X}",
            "ls ${HOME/X/x}",
        ],
        &["$(touch {m})", "`touch {m}`", "<(touch {m})"],
    );
    corpus.push("ls ${HOME:+\"`touch {m}`\"}".into());
    let found = violations(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
    // Hidden commands are patterns too, so a deny rule for them can match.
    assert!(
        dropped(&["ls ${HOME#$(touch {m})}", "ls ${HOME:+`touch {m}`}"])
            .await
            .is_empty()
    );
}

/// T10-003 fix: a heredoc found misplaced late is not blanked, and each line (and each rest of a
/// line after a quote, backtick or parenthesis) is parsed alone.
#[tokio::test]
async fn fix_t10_003_siblings() {
    let found = dropped(&[
        "cat <<EOF $(echo '\n'); touch {m}\nx\nEOF",
        "cat <<EOF \"$(\n)\"; touch {m}\nx\nEOF",
        "cat <<EOF 'a\nb' && touch {m}\nx\nEOF",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// The safe forms keep their plain patterns and "always".
#[tokio::test]
async fn fixes_keep_common_forms_allowed() {
    for (command, patterns, always) in [
        (
            "ls ${f%.rs} \"${HOME}/x\"",
            vec!["ls ${f%.rs} \"${HOME}/x\""],
            vec!["ls *"],
        ),
        (
            "cat <<EOF > out.txt # it's\nbody\nEOF",
            vec!["cat <<EOF > out.txt"],
            vec!["cat *"],
        ),
        ("[ -f x ] && ls", vec!["[ -f x ]", "ls"], vec!["ls *"]),
        ("print -r hello", vec!["print -r hello"], vec![]),
        (
            "git status --short",
            vec!["git status --short"],
            vec!["git status *"],
        ),
    ] {
        let Check::Asked {
            patterns: got,
            always: offered,
        } = check(command).await
        else {
            panic!("{command:?}");
        };
        assert_eq!(got, patterns, "{command:?}");
        assert_eq!(offered, always, "{command:?}");
    }
}
