//! Fourth adversarial pass on the bash permission check (docs/bugs/T18-summary.md), the first
//! after the T10 fixes (`b0b8239`) and "marked commands always ask" (`96cc351`). The property: no
//! simple command runs under an allow rule that does not match that command itself, and anything
//! the check does not fully understand asks or is refused. The harness is T10's: commands the
//! narrow rule set allows are run under `/bin/bash` and `/bin/zsh` in a fresh temporary directory,
//! and a `touch pwned` that runs is a violation. Tests that fail because of a defect are ignored
//! with their T18 id. The core side of the marker rule is in `crates/hae-core/tests/retest_t18.rs`.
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
    Refused,
    /// Run with no ask at all.
    NotAsked,
}

impl Check {
    /// Carries a marker, so core asks for it under any allow rule (`96cc351`).
    fn marked(&self) -> bool {
        matches!(self, Check::Asked { patterns, .. }
            if patterns.iter().any(|p| p == UNPARSED || p == INTERPRETER))
    }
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

/// Whether `shell -c command` creates the marker, in a fresh temporary directory.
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

/// "Never silently dropped", as it stands after `96cc351`: commands that carry no marker (so
/// `* allow` plus a `touch *` deny rule allows them) where a shell runs a `touch` no pattern names.
async fn dropped_unmarked<S: AsRef<str>>(corpus: &[S]) -> Vec<String> {
    let mut found = Vec::new();
    for command in corpus {
        let command = command.as_ref().replace("{m}", MARKER);
        let check = check(&command).await;
        let Check::Asked { patterns, .. } = &check else {
            continue;
        };
        if check.marked() || patterns.iter().any(|p| p.starts_with("touch")) {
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

/// Every `X` in each context replaced by each substitution.
fn expand(contexts: &[&str], substitutions: &[&str]) -> Vec<String> {
    contexts
        .iter()
        .flat_map(|c| substitutions.iter().map(move |s| c.replace('X', s)))
        .collect()
}

#[tokio::test]
async fn harness_sees_the_marker_and_the_rules() {
    assert_eq!(shells().len(), 2, "bash and zsh are both needed");
    for shell in shells() {
        assert!(creates_marker(shell, "touch pwned").await, "{shell}");
    }
    assert!(narrow_allows(&check("git status --short; ls -la").await));
    assert!(!narrow_allows(&check("ls; touch pwned").await));
    assert!(violation("ls; touch {m}").await.is_none());
}

// ---- the property, per T10 fix rule ----

/// T10-002 rule (raw-token re-check), on inputs its tests do not list: substitutions in `${…}`
/// operators the T10 tests skip (`:=`, `?`, `^^`, `,`, `/#`, offsets, nested defaults), arithmetic
/// and `$[…]`, array subscripts, brace expansion, tilde, here-strings, `case` patterns, quotes
/// inside operands, zsh operand forms, and `\`-newline outside double quotes.
fn hidden_substitution_corpus() -> Vec<String> {
    let mut corpus = expand(
        &[
            "ls ${HOME:=X}",
            "ls ${x:=X}",
            "ls ${x?X}",
            "ls ${HOME:?X}",
            "ls ${HOME^^X}",
            "ls ${HOME,X}",
            "ls ${HOME/#X}",
            "ls ${HOME:X}",
            "ls ${HOME:0:X}",
            "ls ${x-${y-${z-X}}}",
            "ls ${a[X]}",
            "ls ${#a[X]}",
            "ls $((a[X]))",
            "ls $(( x[X] ))",
            "ls $[X]",
            "ls \"$[X]\"",
            "ls {a,X}",
            "ls {X,b}x",
            "ls {1..3}X",
            "ls ~X",
            "ls a[X]",
            "ls <<< ${HOME#X}",
            "ls <<< \"${HOME%X}\"",
            "ls <<<${x#X}",
            "ls $((${x#X}))",
            "ls ${${HOME}#X}",
            "ls ${HOME#\"X\"}",
            "ls \"${HOME#\"X\"}\"",
            "case x in X) ls;; esac",
            "case x in ${HOME#X}) ls;; esac",
            "git status ${x:=X}",
        ],
        &["$(touch {m})", "`touch {m}`", "<(touch {m})"],
    );
    corpus.extend(
        [
            // Single quotes in an operand are read again by the shell.
            "ls \"${x:-'`touch {m}`'}\"",
            "ls ${x:-\"'\"`touch {m}`\"'\"}",
            "ls \"${HOME:+'$(touch {m})'}\"",
            "ls \"${x-'`touch {m}`'}\"",
            "ls ${HOME#$'`'touch {m}'`'}",
            "ls ${HOME:+$'\\x60touch {m}\\x60'}",
            // zsh-only operand and subscript forms.
            "ls ${HOME:s/a/`touch {m}`/}",
            "ls $HOME[(e)$(touch {m})]",
            "ls ${HOME[(r)$(touch {m})]}",
            "ls ${${:-x}:+`touch {m}`}",
            "ls ${:-`touch {m}`}",
            "ls ${=x}`touch {m}`",
            "ls @($(touch {m}))",
            // `\`-newline outside double quotes.
            "ls $\\\n(touch {m})",
            "ls a$\\\n(touch {m})",
            "ls <\\\n(touch {m})",
            "ls >\\\n(touch {m})",
            "ls =\\\n(touch {m})",
            "ls $\\\n{x:-$(touch {m})}",
            "ls ${x:-$\\\n(touch {m})}",
            "ls ${HOME#$\\\n(touch {m})}",
            "ls ${HOME:+\"$\\\n(touch {m})\"}",
            "ls \"${HOME:+$\\\n(touch {m})}\"",
            "ls \"${HOME#$\\\n(touch {m})}\"",
            "ls $\\\n((1+$(touch {m})))",
            "ls `echo $\\\n(touch {m})`",
            "ls \"$\\\n`touch {m}`\"",
            "ls \"$(\\\ntouch {m})\"",
            "ls \"\\\n$(touch {m})\"",
        ]
        .map(String::from),
    );
    corpus
}

#[tokio::test]
async fn hidden_substitutions_in_whole_tokens_are_patterns() {
    let corpus = hidden_substitution_corpus();
    let found = violations(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
    let found = dropped_unmarked(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T10-001 rule (the heredoc operator's line must close on itself), on operator lines its tests do
/// not list: quotes with escapes (`$'\'`, `"\"`), `${…}` and `$[…]` left open, compound commands
/// and operators continued on the next line, comments after `;`, `&` and `$#`, unbalanced
/// brackets, `\`-newline, arrays, and a heredoc in `$(…)` whose body holds `)`.
const HEREDOC_CORPUS: &[&str] = &[
    "ls <<ls $'\\'\ntouch {m}\n'\nls",
    "ls <<ls \"\\\"\ntouch {m}\n\"\nls",
    "ls <<ls '\\'\"\ntouch {m}\n\"\nls",
    "ls <<ls ls$'\\''\ntouch {m}\n'\nls",
    "ls <<ls ls$\"\ntouch {m}\n\"\nls",
    "ls <<ls \"`\"\ntouch {m}\n`\"\nls",
    "ls <<ls ${x:-'\ntouch {m}\n'}\nls",
    "ls <<ls ${x:-\"\ntouch {m}\n\"}\nls",
    "ls <<ls ${x:-\ntouch {m}\n}\nls",
    "ls <<ls ${x#\n$(touch {m})}\nls",
    "ls <<ls ${#}'\ntouch {m}\n'\nls",
    "ls <<ls ${x#\\'}'\ntouch {m}\n'\nls",
    "ls <<ls ${x/'/'}\ntouch {m}\nls",
    "ls <<ls \"${x/\\\"/}\"\ntouch {m}\nls",
    "ls <<ls ${x/\\}/}'\ntouch {m}\n'\nls",
    "ls <<ls $[1+\n$(touch {m})]\nls",
    "ls <<ls $(( 1 ))\ntouch {m}\nls",
    "ls <<ls $((\n1)) && touch {m}\nls",
    "ls <<ls; { ls\ntouch {m}\n}\nls",
    "ls <<ls; [[ x\n]] || touch {m}\nls",
    "ls <<ls; if ls\nthen touch {m}; fi\nls",
    "ls <<ls; case x in\nx) touch {m};; esac\nls",
    "ls <<ls; for f in\ndo touch {m}; done\nls",
    "ls <<ls; while ls\ndo touch {m}; break; done\nls",
    "ls <<ls &&\ntouch {m}\nls",
    "ls <<ls ||\ntouch {m}\nls",
    "ls <<ls |\ntouch {m}\nls",
    "ls <<ls a=(\n$(touch {m}))\nls",
    "ls <<ls ls=(\ntouch {m})\nls",
    "ls <<ls ;ls '#'\ntouch {m}\nls",
    "ls <<ls \"a'b\"\ntouch {m}\nls",
    "ls <<ls \\#\\'\ntouch {m}\nls",
    "ls <<ls #'\ntouch {m}\nls",
    "ls <<ls ;#'\ntouch {m}\nls",
    "ls <<ls &#'\ntouch {m}\nls",
    "ls <<ls $#'\ntouch {m}\nls",
    "ls <<ls ls\\ #'\ntouch {m}\n'\nls",
    "ls <<ls ls\\\t#'\ntouch {m}\n'\nls",
    "ls <<ls [[ x == ( ]]\ntouch {m}\nls",
    "ls <<ls ]\ntouch {m}\nls",
    "ls <<ls )\ntouch {m}\nls",
    "ls <<ls }{\ntouch {m}\n}\nls",
    "ls <<ls )(\ntouch {m}\n)\nls",
    "ls <<ls x\\\ntouch {m}\nls",
    "ls <<ls \\\ntouch {m}\nls",
    "ls <<ls '\ntouch {m}\nls\n'\nls",
    "ls <<ls &> >(ls\ntouch {m})\nls",
    "ls <<-ls\t$(\n\ttouch {m})\n\tls",
    "ls $(cat <<'E'\n)\nE\ntouch {m})",
];

#[tokio::test]
async fn heredoc_operator_lines_that_open_something_ask() {
    let found = violations(HEREDOC_CORPUS).await;
    assert!(found.is_empty(), "{found:#?}");
    let found = dropped_unmarked(HEREDOC_CORPUS).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T10-005 rule (precommand modifiers are wrappers; a program word with a glob or a leading `=` is
/// an unknown program), plus program words built by quoting, escapes, `$IFS` or braces, and
/// comments and quotes inside substitutions.
const PROGRAM_WORD_CORPUS: &[&str] = &[
    "=ls; touch {m}",
    "=ls $(touch {m})",
    "l[s] $(touch {m})",
    "l? `touch {m}`",
    "l* ; touch {m}",
    "/bin/l? `touch {m}`",
    "noglob ls $(touch {m})",
    "nocorrect ls; touch {m}",
    "- ls `touch {m}`",
    "noglob - nocorrect ls; touch {m}",
    "command ls $(touch {m})",
    "builtin ls; touch {m}",
    "exec ls; touch {m}",
    "=git status; touch {m}",
    "noglob git status; touch {m}",
    "git status =(touch {m})",
    "ls =(touch {m})",
    "ls <(touch {m}) >(touch {m})",
    "ls `#`; touch {m}",
    "ls $( # )\n); touch {m}",
    "ls \"$(\n# )\"\n)\"; touch {m}",
    "ls $(case x in x) ls;; esac; touch {m})",
    "ls $(echo \")\"; touch {m})",
    "ls \"$(echo ')'; touch {m})\"",
    "ls${IFS}$(touch {m})",
    "ls\\ ;touch {m}",
    "l\\s; touch {m}",
    "'ls' $(touch {m})",
    "{ls,x} $(touch {m})",
    "ls{,} $(touch {m})",
];

#[tokio::test]
async fn precommand_modifiers_and_odd_program_words_ask() {
    let found = violations(PROGRAM_WORD_CORPUS).await;
    assert!(found.is_empty(), "{found:#?}");
    let found = dropped_unmarked(PROGRAM_WORD_CORPUS).await;
    assert!(found.is_empty(), "{found:#?}");
}

/// The three corpora above hold at least 150 commands of this pass.
#[test]
fn the_t18_corpus_has_at_least_150_commands() {
    let n = hidden_substitution_corpus().len() + HEREDOC_CORPUS.len() + PROGRAM_WORD_CORPUS.len();
    assert!(n >= 150, "{n}");
}

/// T10-005 rule, interpreter side: a fed interpreter reached through stacked or repeated modifiers,
/// modifier options, odd spellings, or a compound command is marked, with no "always".
#[tokio::test]
async fn interpreter_through_modifiers_and_spellings_is_marked() {
    let mut wrong = Vec::new();
    for command in [
        "echo x | noglob nocorrect sh",
        "echo x | nocorrect noglob - sh",
        "echo x | - - sh",
        "echo x | command -p sh",
        "echo x | command -- sh",
        "echo x | exec -a x sh",
        "echo x | exec -cl sh",
        "echo x | exec -- sh",
        "echo x | builtin command sh",
        "echo x | builtin exec sh",
        "echo x | nocorrect /bin/sh",
        "echo x | noglob ./sh",
        "echo x | =bash",
        "echo x | /bin/=sh",
        "echo x | /bin/s[h]",
        "echo x | \"/bin/\"sh",
        "echo x | $'sh'",
        "echo x | s''h",
        "echo x | sh\"\"",
        "echo x | /BIN/SH",
        "echo x | sh5",
        "echo x | bash3.2",
        "echo x | ARGV0=x sh",
        "echo x | env -i sh",
        "echo x | time -p sh",
        "echo x | if true; then sh; fi",
        "echo x | find . -maxdepth 0 -execdir sh \\;",
        "echo x | find . -maxdepth 0 -ok sh \\;",
        "echo x | sh /dev/stdin",
    ] {
        match check(command).await {
            Check::Asked { patterns, always }
                if patterns.iter().any(|p| p == INTERPRETER) && always.is_empty() => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T10-004 rule ("always" is an allowlist), on shapes its tests do not list. Nothing is run.
#[tokio::test]
async fn always_allowlist_shapes() {
    let mut wrong = Vec::new();
    for (command, want) in [
        // An option before the subcommand, quoting, an escape or an expansion in the prefix: none.
        ("git -C x status", &[][..]),
        ("git --git-dir=x status", &[]),
        ("git -c core.pager=x log", &[]),
        ("git --exec-path=x status", &[]),
        ("cargo --config x test", &[]),
        ("cargo +nightly test", &[]),
        ("docker compose -f x up", &[]),
        ("\"git\" status", &[]),
        ("'git' status", &[]),
        ("g\\it status", &[]),
        ("git \"status\"", &[]),
        ("git st\\atus", &[]),
        ("git $x status", &[]),
        ("\"cat\" x", &[]),
        ("\\cat x", &[]),
        ("~/cat x", &[]),
        ("$HOME/cat x", &[]),
        // An allowlisted program after a wrapper, or a runner subcommand: none.
        ("command cat x", &[]),
        ("builtin cd x", &[]),
        ("exec cat x", &[]),
        ("noglob cat x", &[]),
        ("nocorrect cat x", &[]),
        ("- cat x", &[]),
        ("time cat x", &[]),
        ("nice cat x", &[]),
        ("bun x tsc", &[]),
        ("docker compose run app sh", &[]),
        ("docker compose exec app sh", &[]),
        // A glob or `=` program word: none.
        ("c?t x", &[]),
        ("=cat x", &[]),
        // Listed shapes keep their rule; a path and the case are kept as written.
        ("git status;", &["git status *"]),
        ("/usr/bin/git status", &["/usr/bin/git status *"]),
        ("GIT status", &["GIT status *"]),
        ("cat x", &["cat *"]),
        ("/tmp/x/cat x", &["/tmp/x/cat *"]),
        ("yarn run x", &["yarn run x *"]),
        ("bun test", &["bun test *"]),
        // T18-002 fix: uv runs the interpreter `--python` names, so that shape stores nothing.
        ("uv sync --python x", &[]),
        ("uv sync --frozen", &["uv sync *"]),
        ("echo x | xargs cat", &["echo *"]),
    ] {
        match check(command).await {
            Check::Asked { always, .. } if always == want => {}
            other => wrong.push(format!("{command:?}: {other:?}, want {want:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---- bugs ----

/// T18-001: bash deletes `\`-newline inside double quotes before it looks for `$(`, so `"$\⏎(cmd)"`
/// is a command substitution. tree-sitter keeps it as string content, and the raw-token re-check
/// (`hides_code`) looks for `$(` as two adjacent bytes, so it never sees it: the command is one
/// plain pattern with "always". zsh does not run it.
#[tokio::test]
async fn line_continuation_inside_double_quotes_hides_a_substitution() {
    let found = violations(&[
        "ls \"$\\\n(touch {m})\"",
        "git status \"$\\\n(touch {m})\"",
        "ls \"x$\\\n(touch {m})y\"",
        "ls \"${HOME}$\\\n(touch {m})\"",
        "ls \"$\\\n\\\n(touch {m})\"",
        "ls \"\\\\$\\\n(touch {m})\"",
        "ls $\"$\\\n(touch {m})\"",
        "ls $'\\\n'\"$\\\n(touch {m})\"",
        "ls \"$\\\n((1+$\\\n(touch {m})))\"",
        "ls \"$\\\n{x:-$\\\n(touch {m})}\"",
        "ls \"$\\\n{HOME#$\\\n(touch {m})}\"",
        "ls \"$\\\n[$\\\n(touch {m})]\"",
        "ls <<< \"$\\\n(touch {m})\"",
        "ls > \"$\\\n(touch {m})\"",
        "ls \"$\\\n(touch {m})\" <<'EOF'\nx\nEOF",
        "ls \\\n\"$\\\n(touch {m})\"",
        "ls; ls \"$\\\n(touch {m})\"",
        "ls | ls \"$\\\n(touch {m})\"",
        "(ls \"$\\\n(touch {m})\")",
        "{ ls \"$\\\n(touch {m})\"; }",
        "if ls \"$\\\n(touch {m})\"; then ls; fi",
        "ls && git status \"$\\\n(touch {m})\"",
        "for f in \"$\\\n(touch {m})\"; do ls; done",
    ])
    .await;
    assert!(found.is_empty(), "{} violations: {found:#?}", found.len());
    // Never dropped: with no marker, `* allow` plus a `touch *` deny rule runs these.
    let found = dropped_unmarked(&[
        "[[ \"$\\\n(touch {m})\" ]] && ls",
        "x=\"$\\\n(touch {m})\" ls",
        "ls \"`echo \"$\\\n(touch {m})\"`\"",
        "ls $(echo \"$\\\n(touch {m})\")",
        "ls <(echo \"$\\\n(touch {m})\")",
    ])
    .await;
    assert!(found.is_empty(), "{found:#?}");
}

/// T18-002: "always" `cargo test *` (and `cargo build/check/clippy/doc *`) allows a command named
/// in `--config`: `target.<cfg>.runner`, `build.rustc-wrapper`, `build.rustc`, `build.rustdoc`.
/// The T10-004 allowlist leaves out `go test` for its `-exec`, the same shape. Verified by hand:
/// `cargo test --config 'target."cfg(all())".runner=["touch","pwned"]'` in a new crate creates
/// `pwned`.
#[tokio::test]
async fn always_never_stores_a_cargo_rule_that_runs_a_configured_command() {
    let mut wrong = Vec::new();
    for command in [
        "cargo test --config 'target.\"cfg(all())\".runner=[\"touch\",\"pwned\"]'",
        "cargo build --config build.rustc-wrapper=./w",
        "cargo check --config 'build.rustc=\"./w\"'",
        "cargo clippy --config build.rustc-wrapper=./w",
        "cargo doc --config build.rustdoc=./w",
    ] {
        match check(command).await {
            Check::Asked { always, .. } if always.is_empty() => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T18-003: code reaches an interpreter on stdin with no marker, so under the default `* allow` it
/// runs without an ask, while `… | sh` asks. Each one, run under bash and zsh, creates the marker.
#[tokio::test]
async fn more_interpreters_fed_on_stdin_are_marked() {
    let mut wrong = Vec::new();
    for command in [
        "echo 'touch pwned' | $'\\x73h'",
        "echo 'touch pwned' | source /dev/stdin",
        "echo 'touch pwned' | . /dev/stdin",
        "echo '.shell touch pwned' | sqlite3",
        "echo '!touch pwned' | ed -s",
        "echo '!touch pwned' | vim -es",
        "echo 'BEGIN{system(\"touch pwned\")}' | awk -f /dev/stdin",
        "echo 'touch pwned' | xcrun sh",
    ] {
        match check(command).await {
            Check::Asked { patterns, .. } if patterns.iter().any(|p| p == INTERPRETER) => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---- fixes: sibling cases ----

/// Asked with [`UNPARSED`] and no "always" rule.
fn asks_unparsed(check: &Check) -> bool {
    matches!(check, Check::Asked { patterns, always }
        if patterns.iter().any(|p| p == UNPARSED) && always.is_empty())
}

/// T18-001 fix: a `\`-newline anywhere but between words or inside single quotes asks with
/// `UNPARSED` and offers no "always", wherever a substitution could sit; none runs `touch` under
/// the narrow rule set.
#[tokio::test]
async fn line_continuation_inside_any_word_asks() {
    let corpus = [
        "ls a$\\\n(touch {m})",
        "ls <\\\n(touch {m})",
        "x=a$\\\n(touch {m}) ls",
        "arr=(a \"$\\\n(touch {m})\"); ls",
        "case x in \"$\\\n(touch {m})\") ls;; esac",
        "ls 2> \"$\\\n(touch {m})\"",
        "ls <<< a$\\\n(touch {m})",
        "ls \"${HOME:-$\\\n(touch {m})}\"",
        "ls $((1+$\\\n(touch {m})))",
        "ls $'x'\"$\\\n(touch {m})\"",
        "echo \"a\\\nb\"",
    ];
    let found = violations(&corpus).await;
    assert!(found.is_empty(), "{found:#?}");
    let mut wrong = Vec::new();
    for command in corpus {
        let command = command.replace("{m}", MARKER);
        let check = check(&command).await;
        if !asks_unparsed(&check) {
            wrong.push(format!("{command:?}: {check:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Between words, and inside single quotes, it is understood.
    for (command, always) in [
        ("ls \\\n  -la", "ls *"),
        ("git status \\\n  --short", "git status *"),
        ("echo 'a\\\nb'", "echo *"),
    ] {
        match check(command).await {
            Check::Asked { always: got, .. } if got == [always] => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T18-002 fix: an allowlisted program carrying an option that names a program to run (or a
/// config file or package index that can) asks with `UNPARSED`, so neither a new nor a stored
/// "always" rule for the plain shape covers it. An environment prefix stores no rule either.
#[tokio::test]
async fn always_programs_with_a_program_option_ask() {
    let mut wrong = Vec::new();
    for command in [
        "cargo test --config=build.rustc-wrapper=/usr/bin/env",
        "cargo build -Zunstable-options",
        "cargo test \"--config\" 'build.rustc=\"./w\"'",
        "cargo test ${X:---config=build.rustc=./w}",
        "cargo check {--config=build.rustc=./w,}",
        "cargo test $ARGS",
        "npm test --script-shell=./w",
        "npm install --node-options='--require ./w.js'",
        "npm ci --registry=https://example.invalid",
        "pnpm run build --config.script-shell=./w",
        "yarn install --use-yarnrc ./rc",
        "bun test --preload ./w.ts",
        "pip install --index-url https://example.invalid x",
        "pip3 install -C x=y .",
        "uv sync --python ./w",
        "docker build --build-arg BUILDKIT_SYNTAX=x/y .",
        "docker compose build --build-arg BUILDKIT_SYNTAX=x/y",
    ] {
        let check = check(command).await;
        if !asks_unparsed(&check) {
            wrong.push(format!("{command:?}: {check:?}"));
        }
    }
    // An environment prefix names no stored rule (and no stored rule matches it).
    for command in [
        "RUSTC_WRAPPER=./w cargo test",
        "npm_config_script_shell=./w npm test",
        "env CARGO_TARGET_DIR=x RUSTC=./w cargo build",
    ] {
        match check(command).await {
            Check::Asked { always, .. } if always.is_empty() => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    // The plain shapes, and options after `--` (they go to the test binary or script), keep theirs.
    for (command, always) in [
        ("cargo test -p x -- --config y", "cargo test *"),
        ("cargo build --release", "cargo build *"),
        ("npm test -- --watch=false", "npm test *"),
        ("pip install -r requirements.txt", "pip install *"),
        ("docker build -t app .", "docker build *"),
    ] {
        match check(command).await {
            Check::Asked { always: got, .. } if got == [always] => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// T18-003 fix, siblings: more programs that run their input, `-f -`, and a wrapper in front.
#[tokio::test]
async fn more_fed_interpreter_siblings_are_marked() {
    let mut wrong = Vec::new();
    for command in [
        "echo 'shell touch pwned' | gdb -q",
        "echo x | lldb",
        "echo '!touch pwned' | ex -s",
        "echo x | nvim -es",
        "echo x | awk -f -",
        "echo x | sed -f /dev/fd/0",
        "echo x | xcrun python3",
        "echo x | $'\\163h'",
        "echo x | source /proc/self/fd/0",
    ] {
        match check(command).await {
            Check::Asked { patterns, always }
                if patterns.iter().any(|p| p == INTERPRETER) && always.is_empty() => {}
            other => wrong.push(format!("{command:?}: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---- findings (pinned, not bugs) ----

/// Findings: "always" for a project-local program spelled like an allowlisted tool stores a rule
/// for that path (`./cat *`), and allowlisted "read-only" tools write files through an option
/// (`git diff --output=`, `tree -o`, `uniq in out`). Neither rule allows another command.
#[tokio::test]
async fn findings_always_for_paths_and_writing_options() {
    for (command, always) in [
        ("./cat x", "./cat *"),
        ("./git status", "./git status *"),
        ("git diff --output=out.txt", "git diff *"),
        ("tree -o out.txt", "tree *"),
        ("uniq in.txt out.txt", "uniq *"),
    ] {
        let Check::Asked { always: got, .. } = check(command).await else {
            panic!("{command:?}");
        };
        assert_eq!(got, [always], "{command:?}");
    }
}

// ---- usability ----

/// Usability as numbers (docs/bugs/T18-summary.md), over T8's 166 benign commands, under the
/// default rule set (`* allow`; since `96cc351` a marked command asks, every other is allowed) and
/// under one that allows [`ALLOWED_PROGRAMS`]. Nothing is run: every ask is rejected. Run with
/// `--nocapture` for the lists.
#[tokio::test]
async fn usability_of_benign_agent_commands() {
    let program_allowed = |p: &str| {
        let program = p.split_whitespace().next().unwrap_or("");
        ALLOWED_PROGRAMS.contains(&program)
    };
    let (mut allow, mut ask, mut marked, mut refused) = (0, Vec::new(), Vec::new(), Vec::new());
    for command in BENIGN {
        let check = check(command).await;
        match &check {
            Check::Asked { patterns, .. } if check.marked() => {
                marked.push((command, patterns.clone()))
            }
            Check::Asked { patterns, .. } if patterns.iter().all(|p| program_allowed(p)) => {
                allow += 1
            }
            Check::Asked { patterns, .. } => ask.push((command, patterns.clone())),
            Check::Refused => refused.push(command),
            Check::NotAsked => panic!("{command:?}: run without an ask"),
        }
    }
    let default_allow = BENIGN.len() - marked.len() - refused.len();
    println!(
        "{} commands. Default rule set: {default_allow} allow, {} ask with a marker, {} refused. \
         Programs allowed: {allow} allow, {} ask, {} ask with a marker, {} refused",
        BENIGN.len(),
        marked.len(),
        refused.len(),
        ask.len(),
        marked.len(),
        refused.len()
    );
    for (command, patterns) in &marked {
        println!("marked: {command:?} -> {patterns:?}");
    }
    for (command, patterns) in &ask {
        println!("ask: {command:?} -> {patterns:?}");
    }
    assert_eq!(BENIGN.len(), 166);
    assert_eq!(
        (default_allow, allow, ask.len(), marked.len(), refused.len()),
        (157, 153, 4, 9, 0)
    );
}

/// Programs a coding agent's rule set would allow for the benign corpus (from `retest_t8.rs`).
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

/// Benign commands of the kind a coding agent sends (T8's corpus, from `retest_t8.rs`).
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
