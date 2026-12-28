//! `bash` permission patterns from a tree-sitter-bash syntax tree: one pattern per simple command
//! the shell may run, wherever it sits (pipelines, lists, subshells, groups, `$(…)`, backticks,
//! `<(…)`, control-flow bodies, unquoted heredoc bodies).
//!
//! tree-sitter-bash's heredoc scanner does not match the shell, and shells disagree among
//! themselves (T8-001/002/003), so only a heredoc every shell reads the same way is understood: it
//! is rewritten to the plain redirect `< WORD`, its body and delimiter line are blanked (same byte
//! offsets), and the text is parsed again. Any other heredoc asks (see [`prepare`]).

use std::ops::Range;

use tree_sitter::{Node, Parser, Tree};

/// Inputs longer than this are not parsed: the whole command asks.
const MAX_INPUT: usize = 128 * 1024;
/// Syntax tree depth the walker follows; deeper nesting asks.
const MAX_DEPTH: usize = 256;
/// Bytes of lines and line rests parsed alone for a command that asks (extra patterns only).
const MAX_ALONE: usize = 256 * 1024;

/// Pattern for a command, or a part of one, the walker did not fully understand. Only a `*` rule
/// matches it, so an allow rule written for a command never covers it.
pub const UNPARSED: &str = "<command the permission check cannot parse>";
/// Pattern for code fed to an interpreter on stdin (`sh <<EOF`, `… | python3`); only `*` matches it.
pub const INTERPRETER_INPUT: &str = "<code fed to an interpreter>";

#[derive(Debug, PartialEq)]
pub(super) enum Analysis {
    /// Ask with these patterns. `always` is false when the ask must not offer an "always" rule.
    Ask { patterns: Vec<String>, always: bool },
    /// tree-sitter found a syntax error; `patterns` (ending in [`UNPARSED`]) are asked unless the
    /// shell rejects the command too.
    SyntaxError { patterns: Vec<String> },
    /// A heredoc without its delimiter (or without a word): refused like an unclosed quote.
    Unterminated,
}

pub(super) fn analyze(command: &str) -> Analysis {
    if command.len() > MAX_INPUT {
        return Analysis::Ask {
            patterns: vec![UNPARSED.into()],
            always: false,
        };
    }
    let Some(mut prepared) = prepare(command, true) else {
        return Analysis::Unterminated;
    };
    // T10-003: a heredoc placed wrong is found only after blanking (a newline inside a quote on the
    // operator's line is not that line's end); redo the rewrite without understanding any heredoc,
    // so no line is blanked and each is parsed alone.
    if misplaced(&prepared) {
        let Some(again) = prepare(command, false) else {
            return Analysis::Unterminated;
        };
        prepared = again;
    }
    let mut walker = Walker {
        src: command,
        cut: &prepared.cut,
        heredoc_ops: &prepared.ops,
        patterns: Vec::new(),
        unparsed: prepared.unparsed,
        interpreter: false,
        stdin_rebound: false,
    };
    let root = prepared.tree.root_node();
    // T8-008: a bare `exec` with redirects rebinds stdin for every later command.
    visit(root, &mut |node| {
        walker.stdin_rebound |= node.kind() == "redirected_statement"
            && node.child_by_field_name("body").is_some_and(|b| {
                b.kind() == "command"
                    && b.named_child_count() == 1
                    && program(&command[b.byte_range()]) == "exec"
            });
    });
    walker.walk(root, 0);
    walker.unparsed |= !covered(root, &prepared.text);
    // T10-002: a token tree-sitter keeps whole may hold a substitution the shell runs.
    let hidden = hides_code(root, &prepared.text) || continued_inside_a_word(root, &prepared.text);
    walker.unparsed |= hidden;
    // T10-003: what tree-sitter misread may hold commands; they are patterns too.
    let from = prepared
        .lines_from
        .or((hidden || root.has_error()).then_some(0));
    if let Some(from) = from {
        let mut parsed = 0;
        for line in prepared.text[from..].split('\n') {
            // The shell may enter a line inside a quote or substitution and leave it at any quote,
            // backtick or parenthesis, so each rest of the line after one is parsed alone too.
            let starts = std::iter::once(0).chain(
                line.match_indices(['\'', '"', '`', '(', ')'])
                    .map(|(i, _)| i + 1),
            );
            for start in starts {
                let piece = &line[start..];
                parsed += piece.len();
                if parsed > MAX_ALONE {
                    break;
                }
                let Some(tree) = parse(piece) else { continue };
                let mut alone = Walker {
                    src: piece,
                    cut: &[],
                    heredoc_ops: &[],
                    patterns: Vec::new(),
                    unparsed: true,
                    interpreter: false,
                    stdin_rebound: walker.stdin_rebound,
                };
                alone.walk(tree.root_node(), 0);
                walker.patterns.append(&mut alone.patterns);
                walker.interpreter |= alone.interpreter;
            }
        }
    }
    let mut patterns = Vec::new();
    for p in walker.patterns {
        if !patterns.contains(&p) {
            patterns.push(p);
        }
    }
    // No command found in a non-blank input (a comment, or bytes the grammar skipped) asks.
    if patterns.is_empty() && !command.bytes().all(is_blank) {
        walker.unparsed = true;
    }
    if root.has_error() {
        if walker.interpreter {
            patterns.push(INTERPRETER_INPUT.into());
        }
        patterns.push(UNPARSED.into());
        return Analysis::SyntaxError { patterns };
    }
    if walker.unparsed {
        patterns.push(UNPARSED.into());
    }
    if walker.interpreter {
        patterns.push(INTERPRETER_INPUT.into());
    }
    let always = !walker.unparsed && !walker.interpreter;
    Analysis::Ask { patterns, always }
}

fn is_blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n')
}

/// Invariant: a command can only be allowed if every byte of it is in a token of the tree the
/// walker handled, or is a byte the grammar skips exactly as the shell does. tree-sitter also
/// skips bytes the shell reads as words (a leading U+FEFF, `\<blank>`, `\`-newline inside a word),
/// and starts a comment where the shell does not (`\ #`, `a\⏎#`); any such byte is `false`.
fn covered(root: Node<'_>, text: &str) -> bool {
    let bytes = text.as_bytes();
    // A gap between tokens may hold blanks, and `\`-newline next to a blank (the shell deletes
    // it, and the blank still separates the words around it).
    let gap_ok = |gap: Range<usize>| {
        let mut i = gap.start;
        while i < gap.end {
            if is_blank(bytes[i]) {
                i += 1;
            } else if bytes[i] == b'\\'
                && bytes.get(i + 1) == Some(&b'\n')
                && i + 2 <= gap.end
                && ((i > gap.start && is_blank(bytes[i - 1]))
                    || (i + 2 < gap.end && is_blank(bytes[i + 2])))
            {
                i += 2;
            } else {
                return false;
            }
        }
        true
    };
    let mut ok = true;
    let mut at = 0;
    visit(root, &mut |node| {
        if node.child_count() > 0 || node.start_byte() == node.end_byte() {
            return;
        }
        let start = node.start_byte();
        if start > at {
            ok &= gap_ok(at..start);
        }
        // The shell starts a comment only at the start of a word: after a blank the grammar also skipped.
        if node.kind() == "comment" {
            ok &= start == 0 || (start > at && is_blank(bytes[start - 1]));
        }
        at = at.max(node.end_byte());
    });
    ok && gap_ok(at..bytes.len())
}

/// T10-002: whether a leaf token holds code the walker never saw as a node: `$(`, a backtick, `<(`
/// or `>(` in its text (outside single quotes, which only an expansion operand reads again), or,
/// inside a `${…}` operand, anything but plain characters.
fn hides_code(root: Node<'_>, text: &str) -> bool {
    let mut hidden = false;
    visit(root, &mut |node| {
        // Unnamed leaves are the grammar's own tokens (`$((`, `<(`, `:-`).
        if node.child_count() > 0 || !node.is_named() || node.kind() == "comment" {
            return;
        }
        let raw = &text[node.byte_range()];
        let mut operand = false;
        let mut up = node;
        // Deeper than the walker follows already asks; capped so deep nesting stays linear.
        for _ in 0..MAX_DEPTH {
            let Some(parent) = up.parent() else { break };
            match parent.kind() {
                "expansion" => {
                    operand = true;
                    break;
                }
                "command_substitution" | "process_substitution" => break,
                _ => up = parent,
            }
        }
        let quoted = matches!(node.kind(), "raw_string" | "ansi_c_string") && !operand;
        hidden |=
            !quoted && (raw.contains('`') || ["$(", "<(", ">("].iter().any(|s| raw.contains(s)));
        hidden |= operand
            && match node.kind() {
                "variable_name" | "special_variable_name" | "number" => false,
                _ => !raw
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-/:@,+=%*?^~[] ".contains(&b)),
            };
    });
    hidden
}

/// T18-001: the shell deletes `\`-newline before it reads a token, inside double quotes, words and
/// expansions too (`"$\⏎(cmd)"` is `"$(cmd)"` to bash), so a substitution split by one is hidden
/// from the tree. One is understood only between the words of a statement (where [`covered`]
/// checks it) or inside single quotes; anywhere else (a string, word, assignment value, array
/// element, case pattern, redirect target, here-string operand, expansion) the command asks.
fn continued_inside_a_word(root: Node<'_>, text: &str) -> bool {
    text.match_indices("\\\n").any(|(i, _)| {
        root.descendant_for_byte_range(i, i + 2).is_none_or(|n| {
            let kind = n.kind();
            kind != "raw_string"
                && !COMMANDS.contains(&kind)
                && !CONTAINERS.contains(&kind)
                && !matches!(
                    kind,
                    "redirected_statement" | "file_redirect" | "herestring_redirect"
                )
        })
    })
}

fn parse(text: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_bash::LANGUAGE.into())
        .ok()?;
    parser.parse(text, None)
}

/// Shells whose `-c` operand is a script.
const SHELLS: &[&str] = &["sh", "bash", "dash", "zsh", "ksh", "mksh", "ash"];
/// Node kinds that are (parts of) one shell word.
const WORD_PARTS: &[&str] = &[
    "word",
    "number",
    "string",
    "raw_string",
    "ansi_c_string",
    "translated_string",
    "concatenation",
    "simple_expansion",
    "expansion",
];

/// Every word of `script` as the shell passes it on, from the same tree-sitter-bash parse as the
/// permission check (T32-002): quotes removed, `$NAME` and `${NAME}` replaced for the names in
/// `vars`, a leading `~` by `home`, and the script operand of `sh -c` (`bash -c`, …) read the same
/// way, also behind the wrappers of [`UNWRAPPED`] and after `--` (T33-004). With the words, the
/// first reason some file the script uses cannot be known ([`UNCHECKED`]); a word holding such an
/// expansion is left out. `None` when the script, or a `-c` script in it, does not parse.
pub fn shell_words(
    script: &str,
    vars: &[(&str, &str)],
    home: Option<&str>,
) -> Option<(Vec<String>, Option<&'static str>)> {
    let mut unchecked = None;
    let words = words(script, vars, home, 0, &mut unchecked)?;
    Some((words, unchecked))
}

/// Commands beside which nothing is only text: they may take another command's output, or a file it
/// wrote, as names or as code.
const TAKES_TEXT: &[&str] = &[
    "xargs",
    "parallel",
    "read",
    "mapfile",
    "readarray",
    "exec",
    "eval",
    "source",
    ".",
];

/// The only commands beside which text written to a file is still text: none of them runs the file.
const RUNS_NO_FILE: &[&str] = &[
    "echo", "printf", "cat", "git", "cd", "mkdir", "touch", "rm", "ls", "head", "tail", "wc",
    "grep", "diff", "test", "[", "pwd", "date", "true", "false", ":",
];

/// T95-012: `script` with what is only text to its commands blanked out: the arguments of an `echo`
/// or `printf` whose output goes to no pipe and no `$(…)`, a commit message (`-m`, or a heredoc to
/// `-F -`), `git log --grep`, the pattern of a `grep`, a heredoc a `cat` writes to a file and
/// (T108-010) a `sed` or `awk` program that opens no file, what `zip -x` leaves out, the title and
/// body of a `gh pr` or `gh issue`. A substitution in it runs, so it stays. Any doubt leaves the script as it is: a syntax error, a
/// command that may use the text (`xargs`, `read`, `eval`, …), `$_`.
pub fn without_text(script: &str) -> String {
    blanked(script, |_| true)
}

/// T110-002: `script` with only its messages written as a heredoc (`-m "$(cat <<'EOF' … EOF)"`) blanked:
/// lines the `cat` reads from no file.
pub fn without_messages(script: &str) -> String {
    blanked(script, is_plain_heredoc)
}

/// `script` with the ranges of [`told`] whose text `which` takes blanked out.
fn blanked(script: &str, which: impl Fn(&str) -> bool) -> String {
    let mut out = script.as_bytes().to_vec();
    let ranges = told(script).unwrap_or_default();
    for range in ranges.into_iter().filter(|r| which(&script[r.clone()])) {
        for b in &mut out[range] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| script.to_owned())
}

/// The ranges [`without_text`] blanks; `None` when in doubt.
fn told(script: &str) -> Option<Vec<Range<usize>>> {
    if script.len() > MAX_INPUT || script.contains("$_") {
        return None;
    }
    let prepared = prepare(script, true)?;
    let root = prepared.tree.root_node();
    if root.has_error() || misplaced(&prepared) {
        return None;
    }
    let src = prepared.text.as_str();
    let value = |n: Node<'_>| word(n, src, &[], None, true);
    let mut commands = Vec::new();
    visit(root, &mut |node| {
        if node.kind() == "command" {
            let name = node
                .child_by_field_name("name")
                .and_then(|n| n.named_child(0));
            let mut cursor = node.walk();
            // An argument with an expansion has no value here: "" is neither a flag nor a name.
            let args: Vec<_> = (node.children_by_field_name("argument", &mut cursor))
                .map(|n| (n, value(n).unwrap_or_default()))
                .collect();
            commands.push((node, name.and_then(value).map(|n| program(&n)), args));
        }
    });
    let all_known = commands.iter().all(|(_, name, _)| name.is_some());
    let names: Vec<&str> = (commands.iter())
        .filter_map(|(_, name, _)| name.as_deref())
        .collect();
    if !all_known || names.iter().any(|n| TAKES_TEXT.contains(n)) {
        return None;
    }
    let runs_no_file = names.iter().all(|n| RUNS_NO_FILE.contains(n));
    let mut out = Vec::new();
    for (node, name, args) in &commands {
        let values: Vec<&str> = args.iter().map(|(_, v)| v.as_str()).collect();
        let stays = || stays_text(*node, src, runs_no_file);
        let (text, body) = match name.as_deref().unwrap_or_default() {
            // `printf -v NAME` sets a variable.
            "echo" | "printf" if !values.iter().any(|v| v.starts_with("-v")) && stays() => {
                ((0..args.len()).collect(), false)
            }
            "cat" => (Vec::new(), args.is_empty() && stays()),
            grep @ ("grep" | "egrep" | "fgrep" | "rg") => (grep_pattern(grep, &values), false),
            "git" => git_text(&values),
            "sed" if stays() => {
                let empty = |i: usize| ["''", "\"\""].contains(&&src[args[i].0.byte_range()]);
                let in_place = values
                    .iter()
                    .any(|v| v.starts_with(['-']) && v.contains('i'));
                // What it writes into a file may be run by another command.
                let kept = in_place
                    && (names
                        .iter()
                        .any(|n| *n != "sed" && !RUNS_NO_FILE.contains(n))
                        || names.iter().filter(|n| **n == "sed").count() > 1);
                (
                    if kept {
                        Vec::new()
                    } else {
                        sed_program(&values, empty)
                    },
                    false,
                )
            }
            "awk" | "gawk" | "mawk" if stays() => (awk_program(&values), false),
            "zip" => (zip_left_out(&values), false),
            "gh" => (gh_text(&values), false),
            _ => continue,
        };
        out.extend(text.into_iter().flat_map(|at| text_of(args[at].0, src)));
        // One heredoc at most is understood (`prepare`): is it this command's?
        if body
            && let Some(redirected) = node.parent()
            && redirected.kind() == "redirected_statement"
            && (prepared.ops.iter()).any(|op| redirected.byte_range().contains(op))
        {
            out.extend(prepared.cut.iter().cloned());
        }
    }
    Some(out)
}

/// Whether what `command` prints reaches the screen, or a file nothing here runs: no later command
/// of a pipe, no substitution, no function called elsewhere.
fn stays_text(command: Node<'_>, src: &str, runs_no_file: bool) -> bool {
    let mut node = command;
    while let Some(parent) = node.parent() {
        let last = parent.named_child(parent.named_child_count().saturating_sub(1) as _);
        let mut cursor = parent.walk();
        let to_a_file = parent.kind() == "redirected_statement"
            && parent.named_children(&mut cursor).any(|c| {
                c.kind() == "file_redirect"
                    && !(src[c.byte_range()].ends_with("/dev/null")
                        || src[c.byte_range()].contains(">&"))
            });
        if matches!(
            parent.kind(),
            "command_substitution" | "process_substitution" | "function_definition"
        ) || (parent.kind() == "pipeline" && last != Some(node))
            || (to_a_file && !runs_no_file)
        {
            return false;
        }
        node = parent;
    }
    true
}

/// The ranges of `node`, an argument that is text, without the substitutions in it. A substitution
/// the tree does not show (T10-002) keeps the whole argument.
fn text_of(node: Node<'_>, src: &str) -> Vec<Range<usize>> {
    let (mut out, mut messages, mut at) = (Vec::new(), Vec::new(), node.start_byte());
    visit(node, &mut |n| {
        if n.kind() == "command_substitution" && n.start_byte() >= at {
            out.push(at..n.start_byte());
            at = n.end_byte();
            // The message as a heredoc (`-m "$(cat <<'EOF' … EOF)"`) is text whole.
            if is_plain_heredoc(&src[n.byte_range()]) {
                messages.push(n.byte_range());
            }
        }
    });
    out.push(at..node.end_byte());
    let hidden = |r: &Range<usize>| {
        let text = src[r.clone()].replace("\\`", "").replace("\\$", "");
        text.contains('`') || text.contains("$(")
    };
    if node.kind() != "raw_string" && out.iter().any(hidden) {
        return Vec::new();
    }
    out.extend(messages);
    out
}

/// `$(cat <<'NAME'` (or `"NAME"`, or `NAME` when its lines hold no `$`, backtick or `\`), its lines,
/// `NAME`, `)`: nothing in it runs but the `cat`.
fn is_plain_heredoc(substitution: &str) -> bool {
    substitution
        .strip_prefix("$(cat <<")
        .and_then(|rest| rest.split_once('\n'))
        .is_some_and(|(word, body)| {
            let quoted = ['\'', '"']
                .iter()
                .find_map(|q| word.strip_prefix(*q)?.strip_suffix(*q));
            if quoted.is_none() && body.contains(['$', '`', '\\']) {
                return false;
            }
            let name = quoted.unwrap_or(word);
            let end = format!("{name}\n");
            let mut lines = body.split_inclusive('\n');
            is_name(name)
                && lines.by_ref().any(|l| l == end)
                && lines.collect::<String>().trim() == ")"
        })
}

/// The arguments of `git` that are text (a message, a pattern), and whether its stdin is (`-F -`).
fn git_text(args: &[&str]) -> (Vec<usize>, bool) {
    let mut at = 0;
    while args.get(at).is_some_and(|a| a.starts_with('-')) {
        at += 1 + usize::from(matches!(
            args[at],
            "-C" | "-c" | "--git-dir" | "--work-tree"
        ));
    }
    let Some(sub) = args.get(at) else {
        return (Vec::new(), false);
    };
    let from = at + 1;
    let args = args.get(from..).unwrap_or_default();
    let after = |flag: &str| {
        let joined = format!("{flag}=");
        (args.iter().enumerate())
            .filter(|(_, a)| **a == flag || a.starts_with(&joined))
            .map(|(i, a)| i + usize::from(*a == flag))
            .collect::<Vec<_>>()
    };
    let mut text = match *sub {
        "commit" | "tag" | "merge" | "stash" | "notes" => {
            let mut text = after("--message");
            // `-m x`, `-am x`, `-mx`: no letter before the `m` takes a value.
            text.extend(args.iter().enumerate().filter_map(|(i, a)| {
                let (flags, rest) = a.strip_prefix('-')?.split_once('m')?;
                (flags.chars().all(|c| "aeinopqsv".contains(c)))
                    .then_some(i + usize::from(rest.is_empty()))
            }));
            text
        }
        "log" | "shortlog" | "rev-list" => after("--grep"),
        "grep" => grep_pattern("git grep", args),
        _ => Vec::new(),
    };
    text.retain(|i| *i < args.len());
    text.iter_mut().for_each(|i| *i += from);
    let stdin = matches!(*sub, "commit" | "tag")
        && (args.iter().any(|a| matches!(*a, "-F-" | "--file=-"))
            || (args.windows(2)).any(|w| matches!(w, ["-F" | "--file", "-"])));
    (text, stdin)
}

/// Which of `args` is the program of `sed`, when it opens and runs nothing; `empty`: the argument is
/// written `''` (the BSD `-i ''`).
fn sed_program(args: &[&str], empty: impl Fn(usize) -> bool) -> Vec<usize> {
    let (mut at, mut given) = (0, Vec::new());
    while let Some(arg) = args.get(at).filter(|a| a.starts_with('-')) {
        match *arg {
            "-n" | "-E" | "-r" | "-nE" | "-nr" | "-En" => {}
            "-i" => at += usize::from(args.get(at + 1).is_some() && empty(at + 1)),
            "-e" => {
                at += 1;
                given.push(at);
            }
            // `-f` reads its program from a file; any other option may take the next word.
            _ => return Vec::new(),
        }
        at += 1;
    }
    if given.is_empty() {
        given.push(at);
    }
    given.retain(|i| args.get(*i).is_some_and(|p| sed_opens_nothing(p)));
    given
}

/// Whether every command of a `sed` program is `[address[,address]] p|d|q|=` or an `s` whose flags
/// are `g`, `p`, `i` or a number: no `r`, `w` or `e`, which open or run what they name.
fn sed_opens_nothing(program: &str) -> bool {
    /// What follows the `end` that closes a pattern: a backslash keeps the next character.
    fn after(rest: &str, end: char) -> Option<&str> {
        let mut chars = rest.char_indices();
        while let Some((at, c)) = chars.next() {
            if c == '\\' {
                chars.next();
            } else if c == end {
                return Some(&rest[at + end.len_utf8()..]);
            }
        }
        None
    }
    fn command(mut rest: &str) -> Option<&str> {
        loop {
            rest = match rest.chars().next()? {
                '/' => after(&rest[1..], '/')?,
                '0'..='9' | '$' | ',' | ' ' => &rest[1..],
                _ => break,
            };
        }
        let name = rest.chars().next()?;
        rest = rest.get(1..)?;
        match name {
            'p' | 'd' | 'q' | '=' => {}
            's' => {
                let end = rest.chars().next()?;
                if end.is_alphanumeric() || rest.contains('\n') {
                    return None;
                }
                rest = after(after(&rest[end.len_utf8()..], end)?, end)?;
                rest = rest.trim_start_matches(|c: char| "gpiI".contains(c) || c.is_ascii_digit());
            }
            _ => return None,
        }
        let rest = rest.trim_start_matches(' ');
        (rest.is_empty() || rest.starts_with(';')).then(|| rest.trim_start_matches([';', ' ']))
    }
    let mut rest = program.trim();
    while !rest.is_empty() {
        let Some(next) = command(rest) else {
            return false;
        };
        rest = next;
    }
    // The `/` of a `[/]` ends the pattern in some versions of sed only: in doubt.
    !program.is_empty() && !program.contains('[')
}

/// Which of `args` is the program of `awk`, when nothing in it can open a file or run a command.
fn awk_program(args: &[&str]) -> Vec<usize> {
    let mut at = 0;
    while let Some(arg) = args.get(at).filter(|a| a.starts_with('-')) {
        at += match *arg {
            "-F" | "-v" => 2,
            joined if joined.starts_with("-F") => 1,
            // `-f` reads its program from a file; any other option may take the next word.
            _ => return Vec::new(),
        };
    }
    let opens = |p: &&str| {
        p.contains(['>', '|', '@', '<'])
            || ["getline", "system", "ARG"].iter().any(|w| p.contains(w))
    };
    match args.get(at) {
        Some(program) if !program.is_empty() && !opens(program) => vec![at],
        _ => Vec::new(),
    }
}

/// The names after `zip -x`: what the archive leaves out.
fn zip_left_out(args: &[&str]) -> Vec<usize> {
    let (mut out, mut leaving) = (Vec::new(), false);
    for (i, arg) in args.iter().enumerate() {
        match *arg {
            "-x" | "--exclude" => leaving = true,
            // Its value is unknown: it may be the `@` that ends the list.
            "" => return Vec::new(),
            "@" => leaving = false,
            flag if flag.starts_with('-') => {
                // Any other option may take the next word, the `-x` too.
                if flag.len() < 2 || !flag[1..].chars().all(|c| "0123456789qrvyjo".contains(c)) {
                    return Vec::new();
                }
                leaving = false;
            }
            _ if leaving => out.push(i),
            _ => {}
        }
    }
    out
}

/// The title and the body `gh` sends for a pull request or an issue.
fn gh_text(args: &[&str]) -> Vec<usize> {
    if !matches!(args, ["pr" | "issue", "create" | "edit" | "comment", ..]) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, arg) in args.iter().enumerate().skip(2) {
        if matches!(*arg, "-t" | "--title" | "-b" | "--body") {
            out.extend((i + 1 < args.len()).then_some(i + 1));
        } else if arg.starts_with("--title=") || arg.starts_with("--body=") {
            out.push(i);
        }
    }
    out
}

/// Which of `args` is the pattern `grep` looks for; none when an option here could make it a file.
fn grep_pattern(grep: &str, args: &[&str]) -> Vec<usize> {
    const LONG: &[&str] = &[
        "--cached",
        "--color",
        "--count",
        "--extended-regexp",
        "--files-with-matches",
        "--fixed-strings",
        "--hidden",
        "--ignore-case",
        "--invert-match",
        "--line-number",
        "--no-ignore",
        "--perl-regexp",
        "--quiet",
        "--recursive",
        "--untracked",
        "--word-regexp",
    ];
    let plain = |c: char| "acFhHiIlLnPqsuUvwxz".contains(c) || (grep != "rg" && "ErRG".contains(c));
    let mut at = 0;
    let found = loop {
        let Some(arg) = args.get(at) else {
            return Vec::new();
        };
        let Some(flags) = arg.strip_prefix('-').filter(|f| !f.is_empty()) else {
            break at;
        };
        if *arg == "--" {
            break at + 1;
        }
        if flags.starts_with('-') {
            if !LONG.contains(arg)
                && !["--color=", "--include=", "--exclude", "--context="]
                    .iter()
                    .any(|l| arg.starts_with(l) && arg.contains('='))
            {
                return Vec::new();
            }
        } else {
            let rest = flags.trim_start_matches(plain);
            match rest.chars().next() {
                None => {}
                Some('e') => break at + usize::from(rest.len() == 1),
                // `-A 3`, `-A3`
                Some('A' | 'B' | 'C' | 'm') => {
                    let joined = rest.len() > 1;
                    at += usize::from(!joined);
                    let count = if joined {
                        &rest[1..]
                    } else {
                        args.get(at).unwrap_or(&"")
                    };
                    if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
                        return Vec::new();
                    }
                }
                Some(_) => return Vec::new(),
            }
        }
        at += 1;
    };
    // `grep a -e b`: `a` is a file after all.
    let another = (args.iter().skip(found + 1)).any(|a| {
        a.starts_with("--reg") || a.starts_with("--file") || {
            a.starts_with('-') && !a.starts_with("--") && a.contains(['e', 'f'])
        }
    });
    if another || found >= args.len() {
        return Vec::new();
    }
    vec![found]
}

/// Why the files of a script cannot all be known (T33-004), by construct; shown as
/// "files not checked: <reason>".
const UNCHECKED: [&str; 8] = [
    "a here-document or here-string is fed to a shell or interpreter",
    "eval runs a string as code",
    "a shell or interpreter reads code from a pipe",
    "a command substitution",
    "a variable or expansion with an unknown value",
    "a glob or brace word",
    "a shell -c script behind another command",
    "env -S splits a string into the command it runs",
];

/// Wrapper commands read through to the command they run, with their options that take a
/// value (T33-004). Others with a shell `-c` after them are marked (`UNCHECKED[6]`).
const UNWRAPPED: &[(&str, &[&str])] = &[
    ("env", &["-u", "-C"]),
    ("timeout", &["-s", "-k"]),
    ("nice", &["-n"]),
    ("nohup", &[]),
    ("exec", &["-a"]),
    ("command", &[]),
    ("time", &[]),
];

/// `args` after the wrappers of [`UNWRAPPED`] (and `timeout`'s duration, `env`'s assignments)
/// that start `name args`, as `(program, its arguments)`; `split` when `env -S` makes the
/// program a string to split (T35-003), and then no program.
fn unwrapped<'a>(
    name: String,
    args: &'a [Option<String>],
    split: &mut bool,
) -> (Option<String>, &'a [Option<String>]) {
    let (mut name, mut args) = (Some(name), args);
    while let Some((_, valued)) = name
        .as_deref()
        .and_then(|n| UNWRAPPED.iter().find(|(w, _)| *w == program(n)))
    {
        let timeout = name.as_deref().is_some_and(|n| program(n) == "timeout");
        let mut i = 0;
        while let Some(Some(a)) = args.get(i) {
            if a == "--" {
                i += 1;
                break;
            } else if program(name.as_deref().unwrap_or_default()) == "env"
                && (a.starts_with("-S") || a.starts_with("--split-string"))
            {
                *split = true;
                return (None, &[]);
            } else if valued.contains(&a.as_str()) {
                i += 2;
            } else if a.starts_with('-') || (a.contains('=') && !a.starts_with('=')) {
                i += 1;
            } else {
                break;
            }
        }
        i += usize::from(timeout);
        name = args.get(i).cloned().flatten();
        args = args.get(i + 1..).unwrap_or_default();
    }
    (name, args)
}

/// An unquoted word the shell expands to file names: `*`, `?`, `[` or `{a,b}` not escaped.
fn is_glob(text: &str) -> bool {
    let mut chars = text.chars();
    let mut brace = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '*' | '?' | '[' => return text != "[" && text != "[[",
            '{' => brace = true,
            ',' if brace => return true,
            '.' if brace && chars.clone().next() == Some('.') => return true,
            _ => {}
        }
    }
    false
}

fn words(
    script: &str,
    vars: &[(&str, &str)],
    home: Option<&str>,
    depth: usize,
    unchecked: &mut Option<&'static str>,
) -> Option<Vec<String>> {
    if depth > 8 || script.len() > MAX_INPUT {
        return None;
    }
    let tree = parse(script)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let value = |node: Node<'_>| word(node, script, vars, home, true);
    let (mut out, mut inner) = (Vec::new(), Vec::new());
    let mut mark = |reason: usize| {
        unchecked.get_or_insert(UNCHECKED[reason]);
    };
    visit(root, &mut |node| {
        let kind = node.kind();
        if WORD_PARTS.contains(&kind)
            && node
                .parent()
                .is_none_or(|p| !WORD_PARTS.contains(&p.kind()))
        {
            match value(node) {
                Some(v) => out.push(v),
                None => mark(4),
            }
            // The unquoted parts, joined: `{a,b}.sh` parses as four words.
            let mut cursor = node.walk();
            let bare: String = match kind {
                "word" => script[node.byte_range()].to_owned(),
                "concatenation" => node
                    .named_children(&mut cursor)
                    .map(|c| match c.kind() {
                        "word" => &script[c.byte_range()],
                        "brace_expression" => "{,}",
                        _ => "",
                    })
                    .collect(),
                _ => String::new(),
            };
            if in_command(node) && is_glob(&bare) {
                mark(5);
            }
        }
        if matches!(kind, "command_substitution" | "process_substitution") {
            mark(3);
        }
        if kind == "command" {
            let name = node
                .child_by_field_name("name")
                .and_then(|n| n.named_child(0))
                .and_then(value);
            let mut cursor = node.walk();
            let args: Vec<Option<String>> = node
                .children_by_field_name("argument", &mut cursor)
                .map(value)
                .collect();
            let mut split = false;
            let (name, args) = match name {
                Some(name) => unwrapped(name, &args, &mut split),
                None => (None, &args[..]),
            };
            if split {
                mark(7);
            }
            let prog = name.as_deref().map(program).unwrap_or_default();
            let is_c = |a: &Option<String>| {
                a.as_deref().is_some_and(|a| {
                    a.len() > 1
                        && a.starts_with('-')
                        && a[1..].bytes().all(|b| b.is_ascii_alphabetic())
                        && a.contains('c')
                })
            };
            if SHELLS.contains(&prog.as_str()) {
                if let Some(i) = args.iter().position(is_c) {
                    let skip =
                        usize::from(args.get(i + 1).is_some_and(|a| a.as_deref() == Some("--")));
                    if let Some(Some(text)) = args.get(i + 1 + skip) {
                        inner.push(text.clone());
                    }
                }
            } else if args.windows(2).any(|w| {
                w[0].as_deref()
                    .is_some_and(|a| SHELLS.contains(&program(a).as_str()))
                    && is_c(&w[1])
            }) {
                mark(6);
            }
            if prog == "eval" {
                mark(1);
            }
            let interpreter = INTERPRETERS.contains(&prog.as_str())
                || INTERPRETERS
                    .contains(&prog.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'));
            let reads_stdin = interpreter
                && args.iter().all(|a| {
                    a.as_deref()
                        .is_none_or(|a| a.starts_with('-') || STDIN_FILES.contains(&a))
                });
            let mut cursor = node.walk();
            let heredoc = node.parent().is_some_and(|p| {
                p.kind() == "redirected_statement"
                    && p.children(&mut cursor)
                        .any(|c| matches!(c.kind(), "heredoc_redirect" | "herestring_redirect"))
            }) || node
                .children(&mut node.walk())
                .any(|c| c.kind() == "herestring_redirect");
            if heredoc && interpreter {
                mark(0);
            } else if reads_stdin && has_ancestor(node, &["pipeline"]) {
                mark(2);
            }
        }
    });
    for text in inner {
        out.extend(words(&text, vars, home, depth + 1, unchecked)?);
    }
    Some(out)
}

/// The value of one word node; `None` when it holds an expansion hae cannot know.
fn word(
    node: Node<'_>,
    src: &str,
    vars: &[(&str, &str)],
    home: Option<&str>,
    top: bool,
) -> Option<String> {
    let text = &src[node.byte_range()];
    let var = |name: &str| {
        vars.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| (*v).to_owned())
    };
    Some(match node.kind() {
        "word" | "number" => {
            let plain = unescape(text, false);
            match (top, home, plain.strip_prefix('~')) {
                (true, Some(home), Some(rest)) if rest.is_empty() || rest.starts_with('/') => {
                    format!("{home}{rest}")
                }
                _ => plain,
            }
        }
        "raw_string" => text.get(1..text.len() - 1)?.to_owned(),
        "ansi_c_string" => text.get(2..text.len() - 1)?.to_owned(),
        "simple_expansion" => var(text.get(1..)?)?,
        "expansion" => var(text.get(2..text.len() - 1)?)?,
        "string_content" => unescape(text, true),
        kind @ ("string" | "translated_string" | "concatenation") => {
            let quoted = kind != "concatenation";
            let open = usize::from(quoted) + usize::from(kind == "translated_string");
            let (mut at, end) = (
                node.start_byte() + open,
                node.end_byte() - usize::from(quoted),
            );
            let mut value = String::new();
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                value.push_str(&unescape(&src[at..child.start_byte().max(at)], quoted));
                value.push_str(&word(
                    child,
                    src,
                    vars,
                    home,
                    top && !quoted && at == node.start_byte(),
                )?);
                at = child.end_byte();
            }
            value.push_str(&unescape(&src[at.min(end)..end], quoted));
            value
        }
        _ => return None,
    })
}

/// `text` with the shell's backslash escapes applied: outside quotes every `\x` is `x`; inside
/// `"…"` only `\$`, `` \` ``, `\"`, `\\` and a line continuation are escapes.
fn unescape(text: &str, quoted: bool) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some('\n')) => {
                chars.next();
            }
            ('\\', Some(&e)) if !quoted || matches!(e, '$' | '`' | '"' | '\\') => {
                out.push(e);
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// The command with heredocs rewritten, parsed.
struct Prepared {
    tree: Tree,
    /// The text `tree` was parsed from.
    text: String,
    /// Blanked heredoc bodies and delimiter lines; left out of pattern text.
    cut: Vec<Range<usize>>,
    /// Byte offset of each rewritten heredoc operator.
    ops: Vec<usize>,
    /// Newline after each heredoc operator's line.
    line_ends: Vec<usize>,
    /// Start of the line holding a heredoc that is not understood: each line from there on is also
    /// parsed alone, so a line any shell runs is a pattern wherever that shell ends the body.
    lines_from: Option<usize>,
    unparsed: bool,
}

/// `None` for a heredoc without a delimiter word or without its delimiter line.
///
/// A heredoc is understood only when it is the only one in the command, is not inside `$(…)`,
/// backticks or `<(…)`/`>(…)`, has no fd prefix, its delimiter is a name (bare, or all in `'…'` or
/// `"…"`), no body line starts with the delimiter (after blanks) before the line that is exactly it,
/// and an unquoted body holds no `$`, backtick or `\`. Anything else is left unblanked and asks.
fn prepare(command: &str, understand: bool) -> Option<Prepared> {
    // The shell's blanks are space, tab and newline; tree-sitter also skips `\r`, `\v` and `\f`
    // (so `a\r#` would start a comment). They are word characters to the shell, as `_` is.
    let mut text: Vec<u8> = command
        .bytes()
        .map(|b| {
            if matches!(b, b'\r' | 0x0b | 0x0c) {
                b'_'
            } else {
                b
            }
        })
        .collect();
    let mut prepared = Prepared {
        tree: parse(command)?,
        text: String::new(),
        cut: Vec::new(),
        ops: Vec::new(),
        line_ends: Vec::new(),
        lines_from: None,
        unparsed: false,
    };
    loop {
        // Only ASCII bytes were replaced, by ASCII bytes, so the text is still UTF-8.
        prepared.text = String::from_utf8(text.clone()).ok()?;
        prepared.tree = parse(&prepared.text)?;
        let Some((op, nested)) = first_heredoc_operator(prepared.tree.root_node()) else {
            break;
        };
        // One heredoc only, outside any substitution: anything else asks.
        let alone = prepared.ops.is_empty()
            && !nested
            && !error_before(prepared.tree.root_node(), op.start);
        match understood_heredoc(command, op.clone()) {
            Some(Some((nl, after))) if alone && understand => {
                // `<<` → `< `, `<<-` → `<  `: a plain redirect of the same length.
                text[op.start + 1..op.end].fill(b' ');
                for b in &mut text[nl + 1..after] {
                    if *b != b'\n' {
                        *b = b' ';
                    }
                }
                prepared.cut.push(nl + 1..after);
                prepared.ops.push(op.start);
                prepared.line_ends.push(nl);
            }
            None if alone => return None,
            // The rest stays unblanked and asks.
            _ => {
                prepared.unparsed = true;
                prepared.lines_from = Some(command[..op.start].rfind('\n').map_or(0, |i| i + 1));
                break;
            }
        }
    }
    Some(prepared)
}

/// Whether a blanked heredoc's operator line ends at a newline the shell does not end it at: one
/// inside a quote, word, comment or syntax error.
fn misplaced(prepared: &Prepared) -> bool {
    let root = prepared.tree.root_node();
    prepared.line_ends.iter().any(|&nl| {
        let at = root.descendant_for_byte_range(nl, nl + 1).map(|n| n.kind());
        matches!(
            at,
            Some(
                "string"
                    | "string_content"
                    | "raw_string"
                    | "ansi_c_string"
                    | "translated_string"
                    | "word"
                    | "concatenation"
                    | "comment"
                    | "ERROR"
            ) | None
        )
    })
}

/// T10-001: the shell starts a heredoc body after the first newline outside quotes and
/// substitutions, so the operator's line (from the operator on) may open no substitution, and
/// must close every quote and bracket it opens.
fn closes_on_its_line(rest: &str) -> bool {
    let (mut quote, mut depth, mut prev) = (None, 0usize, b' ');
    let mut bytes = rest.bytes();
    while let Some(b) = bytes.next() {
        match (quote, b) {
            (Some(q), _) if b == q => quote = None,
            (None | Some(b'"'), b'`') => return false,
            (None | Some(b'"'), b'(') if b"$<>".contains(&prev) => return false,
            (Some(b'"') | None, b'\\') => {
                bytes.next();
            }
            (Some(_), _) => {}
            (None, b'\'' | b'"') => quote = Some(b),
            (None, b'#') if is_blank(prev) => break,
            (None, b'(' | b'[' | b'{') => depth += 1,
            (None, b')' | b']' | b'}') => depth = depth.saturating_sub(1),
            _ => {}
        }
        prev = b;
    }
    quote.is_none() && depth == 0
}

/// For the heredoc operator at `op`: `None` when it has no delimiter word or no delimiter line,
/// `Some(None)` when it is not a form every shell reads the same way, else `Some(Some((newline
/// before the body, end of the delimiter line)))`.
fn understood_heredoc(command: &str, op: Range<usize>) -> Option<Option<(usize, usize)>> {
    let word_start = op.end + count_blanks(&command[op.end..]);
    let (len, _) = word_value(&command[word_start..])?;
    let raw = &command[word_start..word_start + len];
    let quoted = raw.starts_with(['\'', '"']);
    let delimiter = if quoted && len > 1 && raw.ends_with(&raw[..1]) {
        &raw[1..len - 1]
    } else {
        raw
    };
    let nl = word_start + len + command[word_start + len..].find('\n')?;
    // No fd prefix (`0<<`, `{fd}<<`), a name as the delimiter, not a continued line.
    if command[..op.start].ends_with(|c: char| c.is_ascii_digit() || c == '}')
        || !is_name(delimiter)
        || command[..nl].ends_with('\\')
        || !closes_on_its_line(&command[op.end..nl])
    {
        return Some(None);
    }
    let (end, after) = body_end(command, nl + 1, delimiter, op.end - op.start == 3)?;
    let body = &command[nl + 1..end];
    // No line a shell may end the body at first (`EOF)` in `$(…)` for bash); no escape or
    // expansion whose reading differs by shell.
    let ok = !body
        .lines()
        .any(|l| l.trim_start_matches([' ', '\t']).starts_with(delimiter))
        && (quoted || !body.contains(['$', '`', '\\']));
    Some(ok.then_some((nl, after)))
}

fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The first `<<`/`<<-` token that opens a heredoc (not a `<<` shift in arithmetic), and whether
/// it is inside `$(…)`, backticks or `<(…)`/`>(…)`.
fn first_heredoc_operator(root: Node<'_>) -> Option<(Range<usize>, bool)> {
    let mut found: Option<(Range<usize>, bool)> = None;
    visit(root, &mut |node| {
        // tree-sitter leaves an empty delimiter (`<<''`) as a bare `<<` in an ERROR node.
        let opens = matches!(node.kind(), "<<" | "<<-")
            && !node.is_named()
            && (node
                .next_sibling()
                .is_some_and(|s| s.kind() == "heredoc_start")
                || node.parent().is_some_and(|p| p.is_error()));
        if opens && found.as_ref().is_none_or(|f| node.start_byte() < f.0.start) {
            let nested = has_ancestor(node, &["command_substitution", "process_substitution"]);
            found = Some((node.byte_range(), nested));
        }
    });
    found
}

fn error_before(root: Node<'_>, at: usize) -> bool {
    let mut seen = false;
    visit(root, &mut |node| {
        seen |= (node.is_error() || node.is_missing()) && node.end_byte() <= at;
    });
    seen
}

/// Every node, iteratively (no recursion on hostile nesting).
fn visit<'t>(root: Node<'t>, f: &mut impl FnMut(Node<'t>)) {
    let mut cursor = root.walk();
    loop {
        f(cursor.node());
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

fn count_blanks(s: &str) -> usize {
    s.len() - s.trim_start_matches([' ', '\t']).len()
}

/// `(bytes taken, value)` of a shell word; `$'…'` and `$"…"` are read as quotes (escapes kept as written).
fn word_value(s: &str) -> Option<(usize, String)> {
    let mut value = String::new();
    let mut chars = s.char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        match c {
            ' ' | '\t' | '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' => {
                return (i > 0).then_some((i, value));
            }
            '$' if s[i + 1..].starts_with(['\'', '"']) => {
                chars.next();
            }
            '\'' | '"' => {
                chars.next();
                loop {
                    let (_, next) = chars.next()?;
                    if next == c {
                        break;
                    }
                    // In "…" a backslash escapes only `"`, `\`, `$` and backtick.
                    if c == '"'
                        && next == '\\'
                        && let Some((_, e)) =
                            chars.next_if(|(_, e)| matches!(e, '"' | '\\' | '$' | '`'))
                    {
                        value.push(e);
                        continue;
                    }
                    value.push(next);
                }
            }
            '\\' => {
                chars.next();
                value.push(chars.next()?.1);
            }
            _ => {
                chars.next();
                value.push(c);
            }
        }
    }
    (!s.is_empty()).then_some((s.len(), value))
}

/// `(body end, end of the delimiter line)` for a body starting at `start`: the first line that is
/// exactly `delimiter` (after leading tabs for `<<-`). `None` when no line ends it.
fn body_end(src: &str, start: usize, delimiter: &str, strip_tabs: bool) -> Option<(usize, usize)> {
    let mut pos = start;
    while pos < src.len() {
        let line_end = src[pos..].find('\n').map_or(src.len(), |i| pos + i);
        let line = &src[pos..line_end];
        let next = (line_end + 1).min(src.len());
        let line = if strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line
        };
        if line == delimiter {
            return Some((pos, next));
        }
        pos = next;
    }
    None
}

struct Walker<'a> {
    /// The original command: pattern text is taken from it.
    src: &'a str,
    cut: &'a [Range<usize>],
    heredoc_ops: &'a [usize],
    patterns: Vec<String>,
    unparsed: bool,
    interpreter: bool,
    /// A bare `exec` rebinds stdin (`exec <<EOF`), so any interpreter may read it.
    stdin_rebound: bool,
}

/// Simple commands: each is a pattern, and its words are searched for substitutions.
const COMMANDS: &[&str] = &[
    "command",
    "declaration_command",
    "unset_command",
    "test_command",
    "variable_assignments",
];
/// Statements holding other statements (and words); they are not patterns themselves.
const CONTAINERS: &[&str] = &[
    "program",
    "list",
    "pipeline",
    "subshell",
    "compound_statement",
    "do_group",
    "if_statement",
    "elif_clause",
    "else_clause",
    "while_statement",
    "for_statement",
    "c_style_for_statement",
    "case_statement",
    "case_item",
    "negated_command",
    "function_definition",
    "command_substitution",
    "process_substitution",
];
/// Parts of words and redirects; only the substitutions inside them run commands.
const WORDS: &[&str] = &[
    "word",
    "command_name",
    "string",
    "string_content",
    "raw_string",
    "ansi_c_string",
    "translated_string",
    "concatenation",
    "simple_expansion",
    "expansion",
    "arithmetic_expansion",
    "number",
    "variable_name",
    "special_variable_name",
    "file_redirect",
    "herestring_redirect",
    "file_descriptor",
    "regex",
    "extglob_pattern",
    "brace_expression",
    "binary_expression",
    "unary_expression",
    "ternary_expression",
    "parenthesized_expression",
    "postfix_expression",
    "subscript",
    "array",
    "test_operator",
    "heredoc_content",
];

impl Walker<'_> {
    fn walk(&mut self, node: Node<'_>, depth: usize) {
        if depth > MAX_DEPTH {
            self.unparsed = true;
            return;
        }
        let kind = node.kind();
        self.unparsed |= !evaluates_nothing(node, self.src);
        // T8-004: `$'…\'…'` ends at a different quote for shells without `$'…'` (dash).
        self.unparsed |= kind == "ansi_c_string" && self.src[node.byte_range()].contains("\\'");
        if node.is_error() || node.is_missing() {
            self.unparsed = true;
        } else if kind == "comment" {
            return;
        } else if COMMANDS.contains(&kind)
            || (kind == "variable_assignment" && !in_command(node))
            || (kind == "compound_statement" && first_kind(node) == Some("(("))
        {
            self.command(node, node);
        } else if kind == "redirected_statement" {
            self.redirected(node, depth);
            return;
        } else if !CONTAINERS.contains(&kind)
            && !WORDS.contains(&kind)
            && kind != "variable_assignment"
        {
            // Unknown, or a heredoc tree-sitter saw and the rewrite did not: walked for patterns, but asks.
            self.unparsed = true;
        }
        self.children(node, depth);
    }

    fn children(&mut self, node: Node<'_>, depth: usize) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.walk(child, depth + 1);
        }
    }

    fn redirected(&mut self, node: Node<'_>, depth: usize) {
        let body = node.child_by_field_name("body");
        match body {
            // `cmd > f`: one pattern with its redirects.
            Some(body) if body.kind() == "command" || COMMANDS.contains(&body.kind()) => {
                self.command(node, body);
                self.children(body, depth + 1);
            }
            // `{ …; } > f`: the redirect has its own pattern, so no allow for the inner commands covers it.
            Some(body) => {
                self.pattern(node);
                self.walk(body, depth + 1);
            }
            None => self.pattern(node),
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if Some(child) != body {
                self.walk(child, depth + 1);
            }
        }
    }

    /// `statement` is `command` itself or the redirected statement around it.
    fn command(&mut self, statement: Node<'_>, command: Node<'_>) {
        self.pattern(statement);
        self.unparsed |= evaluates_operands(command, self.src);
        // T10-005: zsh's `=sh` or a glob in the program word.
        self.unparsed |= command
            .child_by_field_name("name")
            .is_some_and(|n| unknown_program(&self.src[n.byte_range()]));
        self.unparsed |= names_a_program(command, self.src);
        // A function body runs wherever the function is called, which may be fed (T8-008).
        let fed = self.stdin_rebound
            || has_ancestor(command, &["function_definition"])
            || fed_on_stdin(command, self.heredoc_ops);
        if fed && runs_an_interpreter(command, self.src) {
            self.interpreter = true;
        }
    }

    fn pattern(&mut self, node: Node<'_>) {
        let mut text = String::new();
        let mut at = node.start_byte();
        let end = node.end_byte();
        for cut in self
            .cut
            .iter()
            .filter(|c| c.start < end && c.end > node.start_byte())
        {
            text.push_str(&self.src[at..cut.start.max(at)]);
            at = cut.end.min(end);
        }
        text.push_str(&self.src[at..end]);
        let text = text.trim();
        if !text.is_empty() {
            self.patterns.push(text.to_string());
        }
    }
}

fn has_ancestor(node: Node<'_>, kinds: &[&str]) -> bool {
    let mut node = node;
    while let Some(parent) = node.parent() {
        if kinds.contains(&parent.kind()) {
            return true;
        }
        node = parent;
    }
    false
}

fn first_kind<'t>(node: Node<'t>) -> Option<&'t str> {
    node.child(0).map(|c| c.kind())
}

/// An assignment that prefixes a command or is an argument (`export A=1`), not a statement.
fn in_command(node: Node<'_>) -> bool {
    node.parent().is_some_and(|p| {
        matches!(
            p.kind(),
            "command" | "declaration_command" | "variable_assignments"
        )
    })
}

/// Whether the command can read stdin from a heredoc, a here-string, a duplicated fd (`<&3`) or a
/// pipe: its own redirects, or those of any statement around it, a later pipeline stage it is in
/// (`ls | { sh; }`), or a `>(…)` it is in.
fn fed_on_stdin(command: Node<'_>, heredoc_ops: &[usize]) -> bool {
    let feeds = |c: Node<'_>| {
        c.kind() == "herestring_redirect"
            || (c.kind() == "file_redirect"
                && (heredoc_ops.contains(&c.start_byte())
                    || (0..c.child_count()).any(|i| c.child(i).is_some_and(|t| t.kind() == "<&"))))
    };
    let mut node = command;
    loop {
        // Only a command and a redirected statement hold redirects (a list's children are not scanned).
        let mut cursor = node.walk();
        if ((node == command || node.kind() == "redirected_statement")
            && node.named_children(&mut cursor).any(feeds))
            || (node.kind() == "process_substitution" && first_kind(node) == Some(">("))
        {
            return true;
        }
        let Some(parent) = node.parent() else {
            return false;
        };
        if parent.kind() == "pipeline" && parent.named_child(0) != Some(node) {
            return true;
        }
        node = parent;
    }
}

/// Shells and interpreters that run code read on stdin.
const INTERPRETERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "mksh",
    "fish",
    "csh",
    "tcsh",
    "python",
    "pypy",
    "node",
    "nodejs",
    "deno",
    "bun",
    "perl",
    "ruby",
    "php",
    "lua",
    "luajit",
    "tclsh",
    "osascript",
    "pwsh",
    "rscript",
    "julia",
    "irb",
    "jshell",
    "groovy",
    "scala",
    "elixir",
    "erl",
    "ghci",
    // T18-003: `source`/`.` (of `/dev/stdin`), and programs whose input holds shell escapes or
    // commands (`.shell`, `!`, `shell`). Names are compared without a version suffix (`sqlite3`).
    "source",
    ".",
    "sqlite",
    "ed",
    "ex",
    "vi",
    "vim",
    "nvim",
    "gdb",
    "lldb",
    "dc",
    "mysql",
    "psql",
];
/// T18-003: an operand naming stdin (or `-f -`) makes any fed program read its code there (`awk
/// -f /dev/stdin`, `source /dev/stdin`).
const STDIN_FILES: &[&str] = &["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"];
/// Commands that run an operand as a command (`env python3`, `sudo sh`, `uv run x`, `ssh h x`): a
/// fed one may run an interpreter, and no "always" rule names one. Lower case; words split on ` `.
const WRAPPERS: &[&str] = &[
    "env",
    "sudo",
    "doas",
    "exec",
    "command",
    "nohup",
    "nice",
    "time",
    "xargs",
    "timeout",
    "stdbuf",
    "builtin",
    "coproc",
    "setsid",
    "chroot",
    "strace",
    "watch",
    "ionice",
    "taskset",
    "flock",
    "unbuffer",
    "caffeinate",
    "arch",
    "rlwrap",
    "script",
    "busybox",
    "xcrun",
    // zsh precommand modifiers (T10-005), and `find -exec`.
    "noglob",
    "nocorrect",
    "-",
    "find",
    // Program runners and remote or container exec (T8-006).
    "npx",
    "bunx",
    "uvx",
    "pipx",
    "ssh",
    "bundle",
    "nix-shell",
    "uv run",
    "uv tool run",
    "poetry run",
    "pdm run",
    "hatch run",
    "conda run",
    "npm exec",
    "pnpm exec",
    "pnpm dlx",
    "yarn exec",
    "yarn dlx",
    "bun x",
    "go run",
    "docker run",
    "docker exec",
    "docker compose run",
    "docker compose exec",
    "podman run",
    "podman exec",
    "kubectl exec",
    "kubectl run",
    "nix run",
    "nix shell",
    "nix develop",
];

/// Whether `words` (lower-case program words) start with one of [`WRAPPERS`].
fn is_wrapper<S: AsRef<str>>(words: &[S]) -> bool {
    WRAPPERS.iter().any(|w| starts_with_words(words, w))
}

/// Whether `words` start with the space-separated words of `prefix`.
fn starts_with_words<S: AsRef<str>>(words: &[S], prefix: &str) -> bool {
    let parts: Vec<&str> = prefix.split(' ').collect();
    words.len() >= parts.len() && words.iter().zip(&parts).all(|(a, b)| a.as_ref() == *b)
}

/// T18-002: options of the programs on the "always" allowlist (`bash.rs::ALWAYS`) that make them
/// run a program the command line names, or load a config file or package index that can. A
/// command carrying one asks like a wrapper (with [`UNPARSED`], so no stored "always" rule for the
/// plain shape covers it). Lower case, `_` written `-`. The other allowlisted programs (`ls`,
/// `cat`, `grep`, …, and git's listed subcommands, where `-c`/`--exec-path` come before the
/// subcommand and so match no stored rule) have no such option.
/// shortcut: a list per program, like `WRAPPERS`; extend it when one of these tools gains an option.
const NAMES_A_PROGRAM: &[(&str, &[&str])] = &[
    // Any config key: `target.<t>.runner`, `build.rustc-wrapper`, `build.rustc`, linkers; `-Z`.
    ("cargo", &["--config", "-z"]),
    // npm and pnpm take any config key as an option: the shell scripts run in, the programs it
    // starts, `NODE_OPTIONS` for scripts, other config files, another registry's packages.
    ("npm", NPM_PROGRAM_OPTIONS),
    ("pnpm", NPM_PROGRAM_OPTIONS),
    ("pnpm", &["--config."]),
    (
        "yarn",
        &[
            "--use-yarnrc",
            "--script-shell",
            "--node-options",
            "registry",
        ],
    ),
    (
        "bun",
        &[
            "--preload",
            "-r",
            "--config",
            "-c",
            "--shell",
            "--eval",
            "-e",
            "--print",
            "-p",
            "registry",
        ],
    ),
    ("pip", PIP_PROGRAM_OPTIONS),
    ("pip3", PIP_PROGRAM_OPTIONS),
    // uv runs the interpreter `--python` names to inspect it.
    (
        "uv",
        &[
            "--python",
            "-p",
            "--index",
            "--default-index",
            "--extra-index-url",
            "--find-links",
            "-f",
            "-i",
            "--config-file",
        ],
    ),
    // A custom BuildKit frontend image, and privileged build steps.
    ("docker build", &["buildkit-syntax", "--allow"]),
    ("docker compose", &["buildkit-syntax", "--allow"]),
];
const NPM_PROGRAM_OPTIONS: &[&str] = &[
    "--script-shell",
    "--shell",
    "--editor",
    "--git",
    "--browser",
    "--viewer",
    "--node-options",
    "--node-gyp",
    "--userconfig",
    "--globalconfig",
    "registry",
];
const PIP_PROGRAM_OPTIONS: &[&str] = &[
    "--index-url",
    "-i",
    "--extra-index-url",
    "--find-links",
    "-f",
    "--python",
    "--config-settings",
    // `-C` (`--config-settings`), and `-c` with it.
    "-c",
    "--global-option",
    "--build-option",
    "--install-option",
];

/// T18-002: whether a command for a program of [`NAMES_A_PROGRAM`] carries one of its options
/// before `--`. A long option matches anywhere in a word (`${x:---config=…}`, `{--config=…,}`),
/// a short one at its start; an argument with `$` or a backtick may expand to one, so it counts.
fn names_a_program(command: Node<'_>, src: &str) -> bool {
    let mut words = Vec::new();
    if let Some(name) = command.child_by_field_name("name") {
        words.push(&src[name.byte_range()]);
    }
    let mut cursor = command.walk();
    words.extend(
        command
            .children_by_field_name("argument", &mut cursor)
            .map(|a| &src[a.byte_range()]),
    );
    let programs: Vec<String> = words.iter().map(|w| program(w)).collect();
    NAMES_A_PROGRAM
        .iter()
        .filter(|(key, _)| starts_with_words(&programs, key))
        .any(|(key, options)| {
            words[key.split(' ').count()..]
                .iter()
                .take_while(|w| **w != "--")
                .any(|raw| {
                    let value = word_value(raw)
                        .map_or(raw.to_string(), |(_, v)| v)
                        .to_lowercase()
                        .replace('_', "-");
                    raw.contains(['$', '`'])
                        || options.iter().any(|o| {
                            if o.len() > 2 || value.contains('{') {
                                value.contains(o)
                            } else {
                                value.starts_with(o)
                            }
                        })
                })
        })
}

/// A command word as the shell runs it: quotes and backslashes removed (`\sh`, `'sh'`), the path
/// dropped, lower case (macOS and Windows file systems ignore case: `SH` runs sh, T8-007).
fn program(word: &str) -> String {
    let word = word_value(word).map_or(word.to_string(), |(_, v)| v);
    word.rsplit('/').next().unwrap_or(&word).to_lowercase()
}

/// T10-005: a glob or zsh's `=cmd` in a program word names a program the tree cannot know (`[` is
/// the test builtin). T18-003: so does a `$'…'` escape, which is not decoded (`$'\x73h'` is sh).
fn unknown_program(word: &str) -> bool {
    word != "["
        && (word.starts_with('=')
            || word.contains(['*', '?', '['])
            || (word.contains("$'") && word.contains('\\')))
}

fn runs_an_interpreter(command: Node<'_>, src: &str) -> bool {
    let mut words = Vec::new();
    if let Some(name) = command.child_by_field_name("name") {
        words.push(&src[name.byte_range()]);
    }
    let mut cursor = command.walk();
    words.extend(
        command
            .children_by_field_name("argument", &mut cursor)
            .map(|a| &src[a.byte_range()]),
    );
    let values: Vec<String> = words
        .iter()
        .map(|w| word_value(w).map_or(w.to_string(), |(_, v)| v))
        .collect();
    if values.iter().any(|v| STDIN_FILES.contains(&v.as_str()))
        || values.windows(2).any(|p| p[0] == "-f" && p[1] == "-")
    {
        return true;
    }
    let programs: Vec<String> = words.iter().map(|w| program(w)).collect();
    // A version suffix is dropped too (`/usr/bin/python3.12`); the raw word is checked for
    // what `program` cannot decode.
    let is_interpreter = |i: usize| {
        let name = &programs[i];
        let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        INTERPRETERS.contains(&name.as_str())
            || INTERPRETERS.contains(&bare)
            || unknown_program(bare)
            || unknown_program(words[i])
    };
    match programs.first() {
        Some(_) if is_interpreter(0) => true,
        // A wrapper's options can take values (`sudo -u root sh`, `timeout -s KILL 5 sh`), so
        // any later word may be the program.
        Some(_) if is_wrapper(&programs) => (1..programs.len()).any(is_interpreter),
        _ => false,
    }
}

/// Builtins that read an operand as a variable name; a subscript in it is evaluated
/// (`read 'a[$(x)]'`).
const NAME_OPERANDS: &[&str] = &[
    "read",
    "mapfile",
    "readarray",
    "printf",
    "getopts",
    "wait",
    "unset",
    "unsetenv",
    "export",
    "declare",
    "typeset",
    "local",
    "readonly",
    // zsh (T10-006): `print -v`, `strftime -s`, and the arrays `zparseopts` and `vared` assign.
    "print",
    "strftime",
    "zparseopts",
    "vared",
];
/// Builtins that evaluate operands as arithmetic (zsh does for `exit`, `return`, `shift`, …).
const ARITHMETIC_OPERANDS: &[&str] = &["let", "exit", "return", "shift", "break", "continue"];
const TESTS: &[&str] = &["[[", "[", "test"];
const ARITHMETIC_TESTS: &[&str] = &["-eq", "-ne", "-lt", "-le", "-gt", "-ge"];

/// T8-005: whether a builtin evaluates an operand that may hold code. A name operand passes only
/// as plain characters (no `$`, quote, subscript or glob), an arithmetic one only as a number.
fn evaluates_operands(command: Node<'_>, src: &str) -> bool {
    let Some(name) = command
        .child_by_field_name("name")
        .or_else(|| command.child(0))
    else {
        return false;
    };
    let mut words: Vec<&str> = std::iter::once(&src[name.byte_range()])
        .chain(src[name.end_byte()..command.end_byte()].split([' ', '\t', '\n']))
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return false;
    }
    let builtin = |w: &&str| {
        let p = program(w);
        [NAME_OPERANDS, ARITHMETIC_OPERANDS, TESTS]
            .iter()
            .any(|l| l.contains(&p.as_str()))
    };
    // `command read …`, `builtin let …`: the builtin after a wrapper.
    if is_wrapper(&[program(words[0])]) {
        let Some(at) = words.iter().position(builtin) else {
            return false;
        };
        words.drain(..at);
    }
    let name = program(words[0]);
    let operands = &words[1..];
    let plain = |w: &&str| {
        w.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_=.,:/%+-@".contains(&b))
    };
    let number = |w: &str| w.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    let has = |list: &[&str]| operands.iter().any(|w| list.contains(w));
    match name.as_str() {
        "printf" if !operands.iter().any(|w| w.starts_with("-v")) => {
            // The format is not evaluated; the arguments may be (zsh `%d`). T110-003: a quoted one is
            // one word, blanks and all, unless it may be an option.
            let format = command.child_by_field_name("argument").filter(|a| {
                matches!(a.kind(), "string" | "raw_string")
                    && !src[a.start_byte() + 1..].starts_with(['-', '$', '`'])
            });
            match format {
                Some(format) => !(src[format.end_byte()..command.end_byte()].split_whitespace())
                    .all(|w| plain(&w)),
                None => !operands
                    .iter()
                    .skip_while(|w| w.starts_with('-'))
                    .skip(1)
                    .all(plain),
            }
        }
        // Only with the option that names the variable.
        "print" | "strftime"
            if !operands.iter().any(|w| {
                w.starts_with('-') && w.contains(if name == "print" { 'v' } else { 's' })
            }) =>
        {
            false
        }
        n if NAME_OPERANDS.contains(&n) => {
            // `declare -i x=y` evaluates y (zsh `-E`/`-F` too).
            let arithmetic = operands
                .iter()
                .any(|w| w.starts_with('-') && w.contains(['i', 'E', 'F']));
            !operands.iter().all(|w| {
                plain(w) && !(arithmetic && w.split_once('=').is_some_and(|(_, v)| !number(v)))
            })
        }
        n if ARITHMETIC_OPERANDS.contains(&n) => !operands.iter().all(|w| number(w)),
        n if TESTS.contains(&n) => {
            if has(ARITHMETIC_TESTS) {
                let operator = |w: &str| {
                    matches!(w, "]" | "]]" | "&&" | "||" | "!" | "(" | ")" | "-a" | "-o")
                        || (w.len() > 1
                            && w.starts_with('-')
                            && w[1..].bytes().all(|b| b.is_ascii_alphabetic()))
                };
                !operands.iter().all(|w| number(w) || operator(w))
            } else {
                has(&["-v", "-R"]) && !operands.iter().all(plain)
            }
        }
        _ => false,
    }
}

/// Bash evaluates a variable's value as arithmetic (`$((x))`, `${a[x]}`, `${s:x}`, `((x))`) and as
/// a name (`${!x}`), and expands `$(…)` in a subscript there; `${x@P}` expands it in the value.
/// That is `eval` of a runtime value, which the tree cannot show, so these pass only when they
/// read no variable.
fn evaluates_nothing(node: Node<'_>, src: &str) -> bool {
    let static_arithmetic = |node: Node<'_>| {
        let mut ok = true;
        visit(node, &mut |n| {
            ok &= n == node
                || !n.is_named()
                || match n.kind() {
                    "number"
                    | "binary_expression"
                    | "unary_expression"
                    | "ternary_expression"
                    | "parenthesized_expression"
                    | "postfix_expression"
                    | "variable_assignment" => true,
                    // `x = …` writes x without reading it.
                    "variable_name" => n.parent().is_some_and(|p| {
                        p.child(0) == Some(n) && p.child(1).is_some_and(|op| op.kind() == "=")
                    }),
                    _ => false,
                };
        });
        ok
    };
    match node.kind() {
        "arithmetic_expansion" => static_arithmetic(node),
        "compound_statement" if first_kind(node) == Some("((") => static_arithmetic(node),
        "c_style_for_statement" => ["initializer", "condition", "update"]
            .iter()
            .filter_map(|f| node.child_by_field_name(f))
            .all(static_arithmetic),
        "subscript" => node
            .child_by_field_name("index")
            .is_none_or(|i| i.kind() == "number" || matches!(&src[i.byte_range()], "@" | "*")),
        "expansion" => {
            let mut offset = false;
            (0..node.child_count())
                .filter_map(|i| node.child(i))
                .all(|c| {
                    offset |= c.kind() == ":";
                    match c.kind() {
                        "!" => c.prev_sibling().is_none_or(|p| p.kind() != "${"),
                        "@" => false,
                        _ => !(offset && c.is_named() && c.kind() != "number"),
                    }
                })
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patterns(command: &str) -> Vec<String> {
        match analyze(command) {
            Analysis::Ask {
                patterns,
                always: true,
            } => patterns,
            other => panic!("{command:?}: {other:?}"),
        }
    }

    fn asks_closed(command: &str) -> Vec<String> {
        match analyze(command) {
            Analysis::Ask {
                patterns,
                always: false,
            } => patterns,
            other => panic!("{command:?}: {other:?}"),
        }
    }

    /// T95-012: what is only text to its command is blanked; what runs, and anything that may be
    /// used as a name or as code, stays.
    #[test]
    fn t95_012_text_is_told_from_names() {
        for text in [
            "git commit --allow-empty -m \"document .env handling\"",
            "git commit -qam '.env: `x` it'",
            "git add a.txt && git commit -m\"the .env\" --message='.env' --message .env",
            "git -C . tag -a v1 -m .env",
            "git commit -F - <<'EOF'\nit's about .env\nEOF",
            "git commit -m \"$(cat <<'EOF'\nabout .env\nEOF\n)\"",
            "git log --grep .env --oneline; git log --grep='\\.env'",
            "echo \"add .env to .gitignore\"",
            "echo .env 2>&1 >/dev/null; ls | head -1",
            "printf \"the .env file\\n\" > doc.md; cat doc.md",
            "cat > doc.md <<'EOF'\nput it in .env\nEOF",
            "grep -n \"\\.env\" .gitignore",
            "grep -rn -A 3 --include='*.md' '.env' docs | head",
            "grep -ne .env .gitignore; git grep -n -e .env; rg -i .env docs",
            // T108-010
            "sed -n '/.env/p' .gitignore",
            "sed 's/.env/x/; s|a|.env|g; 3,/b/d' list; ls | head",
            "sed -i 's/.env/x/' .gitignore; git diff",
            "sed -i '' -e 's/.env/x/' .gitignore",
            "awk '/.env/ {print $1}' .gitignore",
            "awk -F : '$1 == \".env\"' .gitignore",
            "zip -qr out.zip src -x .env '*/.env'",
            "gh pr create --title \"keep .env out\" --body='the .env' -b .env",
        ] {
            let left = without_text(text);
            assert_eq!(left.len(), text.len());
            assert!(!left.contains(".env"), "{text}: {left}");
        }
        for named in [
            "cat .env",
            "git commit -m \"$(cat .env)\"",
            "git commit -m \"`cat .env`\"",
            "git commit -m \"$(cat <<EOF\n$(cat .env)\nEOF\n)\"",
            "git commit -m x .env",
            "git commit -Fm .env",
            "git commit -F .env",
            "git commit -m \"$(cat <<'EOF'\nEOF\ncat .env)\"",
            "git show -m .env",
            "echo .env | xargs cat",
            "echo .env | cat",
            "cat $(echo .env)",
            "cat <(echo .env)",
            "f() { echo .env; }; cat $(f)",
            "for f in 1; do echo .env; done | while read f; do cat $f; done",
            "read f <<< .env; cat $f",
            "printf -v f .env; cat \"$f\"",
            "echo .env; cat $_",
            "echo \"$(cat .env)\"",
            "echo hi > .env",
            "echo 'cat .env' > x.sh; sh x.sh",
            "echo 'cat .env' > x.sh; ./x.sh",
            "cat > x.sh <<'EOF'\ncat .env\nEOF\nbash x.sh",
            "cat <<'EOF' | sh\ncat .env\nEOF",
            "sh -c 'echo; cat .env'",
            "grep KEY .env",
            "grep -e KEY .env",
            "grep .env -e KEY",
            "grep -fx .env",
            "grep -f x .env",
            "grep --include .env -r KEY .",
            "rg -g .env KEY",
            "rg --files .env",
            "rg -r x KEY .env",
            "git grep KEY -- .env",
            "cat $(grep -o .env .gitignore)",
            "grep -o .env .gitignore | xargs cat",
            "echo 'a; cat .env",
            // T108-010
            "sed -n p .env",
            "sed 'r .env' a",
            "sed '1r.env' a",
            "sed 's/a/b/w .env' a",
            "sed 's/a/cat .env/e' a",
            "sed -f .env a",
            "sed -s .env a",
            "sed 's/[/]/.env/;r .env' a",
            "sed '/[/p;s/]/.env/' a",
            "sed 's/a/.env/' list | xargs cat",
            "cat $(sed 's/a/.env/' list)",
            "sed 's/a/.env/' list | cat",
            "sed -i 's/a/cat .env/' x.sh; sh x.sh",
            "sed -i 's/a/r .env/' x.sed; sed -f x.sed b",
            "sed 's/a/cat .env/' a > x.sh; sh x.sh",
            "awk 1 .env",
            "awk 'BEGIN {while ((getline l < \".env\") > 0) print l}'",
            "awk 'BEGIN {system(\"cat .env\")}'",
            "awk 'BEGIN {ARGV[1] = \".env\"; ARGC = 2} 1'",
            "awk '{print > \".env\"}' a",
            "awk -f .env a",
            "awk '{print \".env\"}' a | xargs cat",
            "zip out.zip .env",
            "zip out.zip -x a @ .env",
            "zip out.zip -x a -r .env",
            "zip -b -x .env",
            "zip out.zip -- -x .env",
            "gh pr create --title x --body-file .env",
            "gh pr create --title \"$(cat .env)\"",
            "gh gist create -t .env",
        ] {
            assert!(without_text(named).contains(".env"), "{named}");
        }
    }

    /// T110-002: only a message written as a heredoc is blanked.
    #[test]
    fn t110_002_messages_written_as_a_heredoc_are_blanked() {
        for command in [
            "git commit -m \"$(cat <<'EOF'\nit's \"a\" / (b) `c` $d\n1) e /\nEOF\n)\"",
            "git commit -m \"$(cat <<\"EOF\"\na /\nEOF\n)\" && git log",
            "git commit -m \"$(cat <<EOF\na /\nEOF\n)\"",
        ] {
            assert!(!without_messages(command).contains('/'), "{command}");
        }
        for command in [
            "git commit -m \"$(cat <<EOF\n$(cat /a)\nEOF\n)\"",
            "git commit -m \"$(cat <<'EOF'\nx\nEOF\ncat /a)\"",
            "git commit -m \"$(cat /a)\"",
            "git commit -m 'a / b'",
            "grep -r $X /",
            "sh -c \"$(cat <<'EOF'\ncat /a\nEOF\n)\"",
            "git commit -m \"$(cat <<'EOF'\n/a\nEOF\n)\" | xargs cat",
        ] {
            assert_eq!(without_messages(command), command);
        }
    }

    /// T110-003: a quoted format with blanks is one word; an option, an argument that may be evaluated
    /// and a format only the shell knows still ask.
    #[test]
    fn t110_003_printf_takes_a_quoted_format() {
        for command in [
            "printf \"a b\"",
            "printf 'a b\\n'",
            "printf \"a %s b\\n\" c",
            "printf 'a b' > f",
        ] {
            assert_eq!(patterns(command), [command], "{command:?}");
        }
        for command in [
            "printf '%d b' \"$x\"",
            "printf 'a b' 'c[$(x)]'",
            "printf \"$x b\"",
            "printf '-v a[$(x) ]' y",
            "printf \"-va[ x]\" y",
            "printf -v 'a b' c",
        ] {
            assert_eq!(
                asks_closed(command).last().map(String::as_str),
                Some(UNPARSED),
                "{command:?}"
            );
        }
    }

    #[test]
    fn single_quotes_have_no_escapes() {
        assert_eq!(
            patterns(r"git status 'a\' ; touch x"),
            [r"git status 'a\'", "touch x"]
        );
        assert_eq!(patterns(r"echo '\' & touch x"), [r"echo '\'", "touch x"]);
        assert_eq!(patterns(r#"echo 'a"b' ; x"#), [r#"echo 'a"b'"#, "x"]);
    }

    #[test]
    fn double_and_ansi_c_quotes() {
        assert_eq!(patterns(r#"echo "a\"b" ; x"#), [r#"echo "a\"b""#, "x"]);
        assert_eq!(patterns(r#"echo "\$x;" ; y"#), [r#"echo "\$x;""#, "y"]);
        // T8-004: `\'` in `$'…'` ends the word elsewhere for dash, so it asks.
        assert_eq!(
            asks_closed(r"echo $'a\'; x' ; y"),
            [r"echo $'a\'; x'", "y", UNPARSED]
        );
        assert_eq!(patterns("echo a\\ b; c"), ["echo a\\ b", "c"]);
    }

    #[test]
    fn comments_end_at_the_line() {
        assert_eq!(patterns("ls # don't ; rm x"), ["ls"]);
        assert_eq!(patterns("ls; # it's\nrm x"), ["ls", "rm x"]);
        assert_eq!(patterns("ls a#b; x"), ["ls a#b", "x"]);
        // No command in a non-blank input asks (T7-001).
        assert_eq!(asks_closed("# only a comment"), [UNPARSED]);
    }

    /// T5-002: `\r` is a word character to the shell, so `a\r#` does not start a comment.
    #[test]
    fn carriage_return_does_not_start_a_comment() {
        assert_eq!(
            patterns("git status a\r#; touch pwned"),
            ["git status a\r#", "touch pwned"]
        );
    }

    #[test]
    fn splits_lists_pipelines_and_background_jobs() {
        assert_eq!(
            patterns("git status && rm -rf x | cat"),
            ["git status", "rm -rf x", "cat"]
        );
        // `cd` is a command like any other (T5-006).
        assert_eq!(
            patterns("cd a; echo 'x && y' 2>&1 || true"),
            ["cd a", "echo 'x && y' 2>&1", "true"]
        );
        assert_eq!(patterns("a 2>&1 & b"), ["a 2>&1", "b"]);
        assert_eq!(patterns("a &> f |& b"), ["a &> f", "b"]);
        // T5-003: an escaped `>` is an argument, so the `&` after it separates.
        assert_eq!(
            patterns("git status \\> & touch x"),
            ["git status \\>", "touch x"]
        );
    }

    /// T5-005: nested commands are patterns of their own, as well as part of the outer one.
    #[test]
    fn substitutions_are_their_own_patterns() {
        assert_eq!(
            patterns("git status $(rm -rf x)"),
            ["git status $(rm -rf x)", "rm -rf x"]
        );
        assert_eq!(
            patterns("echo \"`touch x`\""),
            ["echo \"`touch x`\"", "touch x"]
        );
        assert_eq!(patterns("cat <(a) >(b)"), ["cat <(a) >(b)", "a", "b"]);
        assert_eq!(patterns("x=$(a) y=2"), ["x=$(a) y=2", "a"]);
        assert_eq!(patterns("[[ -f $(a) ]]"), ["[[ -f $(a) ]]", "a"]);
        assert_eq!(patterns("(a; { b; }) && ! c"), ["a", "b", "c"]);
        assert_eq!(patterns("for f in $(ls); do rm $f; done"), ["ls", "rm $f"]);
        assert_eq!(
            patterns("cd \"$(touch x)\""),
            ["cd \"$(touch x)\"", "touch x"]
        );
    }

    #[test]
    fn a_redirect_on_a_group_is_its_own_pattern() {
        assert_eq!(
            patterns("{ git status; } > f"),
            ["{ git status; } > f", "git status"]
        );
        assert_eq!(patterns("cd . > f"), ["cd . > f"]);
    }

    /// T5-001: `<<` in arithmetic is a shift.
    #[test]
    fn arithmetic_shift_is_not_a_heredoc() {
        assert_eq!(patterns("echo $((1<<4))"), ["echo $((1<<4))"]);
        // `EOF` here is a variable read as arithmetic, so it asks (T7-004).
        assert_eq!(
            asks_closed("git status $((1<<EOF))\nrm -rf x\nEOF"),
            ["git status $((1<<EOF))", "rm -rf x", "EOF", UNPARSED]
        );
        assert_eq!(patterns("((x = 1<<4))"), ["((x = 1<<4))"]);
    }

    /// T4-001: a heredoc body is data; the lines after its delimiter are commands.
    #[test]
    fn heredoc_body_is_data_not_commands() {
        assert_eq!(
            patterns("cat > notes.txt <<EOF\nit is Bob's file\nEOF"),
            ["cat > notes.txt <<EOF"]
        );
        assert_eq!(patterns("cat <<EOF\na \"b; rm x\nEOF"), ["cat <<EOF"]);
        assert_eq!(
            patterns("cat <<EOF\nx'\nEOF\nrm -rf x"),
            ["cat <<EOF", "rm -rf x"]
        );
        assert_eq!(
            patterns("cat <<EOF | grep x\nit's\nEOF"),
            ["cat <<EOF", "grep x"]
        );
        assert_eq!(
            patterns("cat <<EOF; rm x\nbody'\nEOF"),
            ["cat <<EOF", "rm x"]
        );
        assert_eq!(
            patterns("cat - <<'PY' > out\nprint('a')\nPY\nrm x"),
            ["cat - <<'PY' > out", "rm x"]
        );
        assert_eq!(
            patterns("cat <<-EOF\n\tit's\n\tEOF\nrm x"),
            ["cat <<-EOF", "rm x"]
        );
        // T8-002: a second heredoc, or a delimiter that is not a name, asks.
        for command in [
            "cat <<A <<'B'\na'\nA\nb\"\nB\nrm x",
            "cat <<A; cat <<B\na'\nA\nb'\nB\nrm x",
            "cat <<''\nx'\n\nrm x",
        ] {
            let got = asks_or_syntax(command);
            assert_eq!(
                got.last().map(String::as_str),
                Some(UNPARSED),
                "{command:?}"
            );
        }
        assert_eq!(
            patterns("cat <<< \"it's\" ; rm x"),
            ["cat <<< \"it's\"", "rm x"]
        );
    }

    /// T5-005: the shell expands `$(…)` in an unquoted heredoc body, not in a quoted one. T8-003:
    /// any `$`, backtick or `\` in an unquoted body asks; its substitutions are still patterns.
    #[test]
    fn unquoted_heredoc_body_substitutions_are_patterns() {
        let got = asks_closed("cat <<EOF\n$(touch x) ${a:-$(b)}\nEOF");
        assert_eq!(
            got[..3],
            ["cat <<EOF\n$(touch x) ${a:-$(b)}\nEOF", "touch x", "b"]
        );
        assert_eq!(got.last().map(String::as_str), Some(UNPARSED));
        for command in [
            "cat <<EOF\n$HOME\nEOF",
            "cat <<EOF\n\\\\$(touch x)\nEOF",
            "cat <<EOF\n$\\\n(touch x)\nEOF",
            "cat <<EOF\na \\\\ b\nEOF",
        ] {
            assert_eq!(
                asks_closed(command).last().map(String::as_str),
                Some(UNPARSED),
                "{command:?}"
            );
        }
        assert_eq!(patterns("cat <<'EOF'\n\\$x `y`\nEOF"), ["cat <<'EOF'"]);
        assert_eq!(patterns("cat <<'EOF'\n$(touch x)\nEOF"), ["cat <<'EOF'"]);
        let got = asks_closed("cat <<EOF\n`touch x`\nEOF");
        assert!(got.contains(&"touch x".to_string()), "{got:?}");
        assert_eq!(got.last().map(String::as_str), Some(UNPARSED));
    }

    /// T5-004, T8-001/002: a body ends at the line that is exactly its delimiter; a heredoc where a
    /// shell could end it elsewhere asks (`$'EOF'`, `\`-joined lines, `EOF)` in a substitution, a
    /// line starting with the delimiter, an fd prefix).
    #[test]
    fn heredoc_ends_where_the_shell_ends_it() {
        assert_eq!(
            patterns("cat <<EOF\nx\nEOF\ntouch m"),
            ["cat <<EOF", "touch m"]
        );
        assert_eq!(
            patterns("cat <<-\"EOF\"\n\tx\n\t\tEOF\ntouch m"),
            ["cat <<-\"EOF\"", "touch m"]
        );
        for command in [
            "cat <<$'EOF'\nx\nEOF\ntouch m\n$EOF",
            "cat <<EOF\nEO\\\nF\ntouch m\nEOF",
            "cat <<EOF\nEOF \n EOF\nEOF;\nEOF2\n'\nEOF\ntouch m",
            "cat <<'EOF'\nEOF)\nEOF\ntouch m",
            "cat <<E\\OF\nx\nEOF\ntouch m",
            "cat <<'E'OF\nx\nEOF\ntouch m",
            "cat <<EOF-1\nx\nEOF-1\ntouch m",
            "echo $(cat <<EOF\nx\nEOF\n)\ntouch m",
            "echo `cat <<EOF\nx\nEOF\n`",
            "diff <(cat <<EOF\nx\nEOF\n) f",
            "cat 0<<EOF\nx\nEOF",
            "cat {fd}<<EOF\nx\nEOF",
        ] {
            let got = asks_or_syntax(command);
            assert_eq!(
                got.last().map(String::as_str),
                Some(UNPARSED),
                "{command:?}"
            );
        }
    }

    fn asks_or_syntax(command: &str) -> Vec<String> {
        match analyze(command) {
            Analysis::Ask { patterns, .. } | Analysis::SyntaxError { patterns } => patterns,
            Analysis::Unterminated => panic!("{command:?}: unterminated"),
        }
    }

    #[test]
    fn unterminated_heredocs_are_refused() {
        for command in [
            "cat <<EOF\nbody",
            "cat <<EOF",
            "cat <<EOF\nx\nEOF2",
            "cat <<EOF\nx\nEOF; rm y",
            "cat <<'EOF\nx\nEOF",
            "cat <<",
            "cat << \nx",
            "touch pwned; cat <<EOF\nbody'",
        ] {
            assert_eq!(analyze(command), Analysis::Unterminated, "{command:?}");
        }
    }

    /// Fail closed: an ERROR node is a syntax error, asked with [`UNPARSED`] unless the shell rejects it.
    #[test]
    fn syntax_errors_fail_closed() {
        for command in [
            "touch pwned; echo 'a",
            "echo \"a ; b",
            "echo $(a",
            "a ; ; b",
        ] {
            let Analysis::SyntaxError { patterns } = analyze(command) else {
                panic!("{command:?}");
            };
            assert_eq!(
                patterns.last().map(String::as_str),
                Some(UNPARSED),
                "{command:?}"
            );
        }
    }

    /// Fail closed: a heredoc tree-sitter sees but the rewrite cannot place (a continued line)
    /// asks with [`UNPARSED`], and no "always".
    #[test]
    fn unhandled_heredoc_line_fails_closed() {
        let got = asks_closed("cat <<EOF \\\n> f\nx\nEOF");
        assert_eq!(got.last().map(String::as_str), Some(UNPARSED), "{got:?}");
    }

    /// Fail closed: a node kind the walker does not handle asks, but its commands are still patterns.
    #[test]
    fn unhandled_node_kind_fails_closed() {
        let tree = parse("cat <<EOF\n$(touch x)\nEOF").unwrap();
        let mut walker = Walker {
            src: "cat <<EOF\n$(touch x)\nEOF",
            cut: &[],
            heredoc_ops: &[],
            patterns: Vec::new(),
            unparsed: false,
            interpreter: false,
            stdin_rebound: false,
        };
        // The raw tree still has its heredoc_redirect, which the walker only sees if the rewrite missed it.
        walker.walk(tree.root_node(), 0);
        assert!(walker.unparsed);
        assert!(
            walker.patterns.contains(&"touch x".to_string()),
            "{:?}",
            walker.patterns
        );
    }

    #[test]
    fn depth_and_length_caps_fail_closed() {
        let deep = format!("echo {}x{}", "$(".repeat(30_000), ")".repeat(30_000));
        let got = asks_or_syntax(&deep);
        assert_eq!(got.last().map(String::as_str), Some(UNPARSED));
        let long = format!("echo {}", "a".repeat(MAX_INPUT));
        assert_eq!(asks_closed(&long), [UNPARSED]);
    }

    /// T8-005: a builtin that evaluates a name or arithmetic operand asks unless the operand is a
    /// plain name or a number.
    #[test]
    fn builtins_that_evaluate_operands_ask() {
        for command in [
            "read -r line",
            "export RUST_LOG=info",
            "declare -i n=0",
            "printf '%s\\n' a b",
            "[[ 1 -eq 1 ]]",
            "[ -f x ]",
            "exit 1",
        ] {
            assert_eq!(patterns(command), [command], "{command:?}");
        }
        for command in [
            "read 'a[$(x)]'",
            "builtin read 'a[x]'",
            "let i++",
            "declare -i n=x",
            "printf -v 'a[x]' y",
            "printf %d \"$x\"",
            "[[ $x -eq 0 ]]",
            "[ x -lt 1 ]",
            "test -v 'a[x]'",
            "return x",
            "unset 'a[$(x)]'",
        ] {
            assert_eq!(asks_closed(command), [command, UNPARSED], "{command:?}");
        }
    }

    /// A heredoc, here-string or pipe into a shell or interpreter always asks, without "always".
    #[test]
    fn interpreter_input_always_asks() {
        for (command, first) in [
            ("sh <<EOF\ntouch x\nEOF", "sh <<EOF"),
            ("python3 - <<'PY'\nprint(1)\nPY", "python3 - <<'PY'"),
            ("bash <<< 'touch x'", "bash <<< 'touch x'"),
            ("cat <<EOF | sh\ntouch x\nEOF", "cat <<EOF"),
            ("echo touch x | bash", "echo touch x"),
            ("curl -s x | sudo -E env A=1 /bin/bash -s", "curl -s x"),
            ("cat f | node", "cat f"),
        ] {
            let got = asks_closed(command);
            assert_eq!(got[0], first, "{command:?}");
            assert_eq!(
                got.last().map(String::as_str),
                Some(INTERPRETER_INPUT),
                "{command:?}"
            );
        }
        // Not fed on stdin, or not an interpreter: the normal patterns and "always".
        assert_eq!(patterns("python3 -c 'print(1)'"), ["python3 -c 'print(1)'"]);
        assert_eq!(patterns("cat > f <<EOF\nx\nEOF"), ["cat > f <<EOF"]);
        assert_eq!(patterns("ls | grep sh"), ["ls", "grep sh"]);
    }

    /// T10-001: a heredoc is understood only when its operator's line opens no substitution and
    /// closes what it opens.
    #[test]
    fn operator_line_must_close_on_itself() {
        for rest in [
            "EOF",
            "EOF | grep x",
            "EOF > 'a b' && { ls; }",
            "EOF # it's `x`",
        ] {
            assert!(closes_on_its_line(rest), "{rest:?}");
        }
        for rest in [
            "EOF `", "EOF $(", "EOF <(x)", "EOF >(x)", "EOF '", "EOF \"a", "EOF {", "EOF (",
        ] {
            assert!(!closes_on_its_line(rest), "{rest:?}");
        }
    }

    /// T10-002: tokens tree-sitter keeps whole are checked on their text.
    #[test]
    fn tokens_hiding_a_substitution_ask() {
        for command in [
            "ls ${HOME#$(touch x)}",
            "ls ${HOME:+`touch x`}",
            "ls ${HOME/a/<(touch x)}",
            "ls ${HOME#'a'}",
        ] {
            let got = asks_closed(command);
            assert_eq!(
                got.last().map(String::as_str),
                Some(UNPARSED),
                "{command:?}"
            );
        }
        assert!(asks_closed("ls ${HOME#$(touch x)}").contains(&"touch x".to_string()));
        for command in [
            "ls ${f%.rs}",
            "ls ${x:-$HOME/.config}",
            "echo '$(x)' \"${a[0]}\"",
        ] {
            assert_eq!(patterns(command), [command], "{command:?}");
        }
    }

    /// T32-002: words as the shell passes them on, behind punctuation and quotes, inside `sh -c`
    /// scripts, with hae's own variables and `~` expanded; unknown expansions are left out.
    #[test]
    fn shell_words_unquote_expand_and_recurse() {
        let vars = [("HAE_PLUGIN_DIR", "/p d")];
        let words = |s: &str| shell_words(s, &vars, Some("/home/u")).unwrap().0;
        for (script, word) in [
            ("sh fmt.sh;true", "fmt.sh"),
            ("sh fmt.sh&&true", "fmt.sh"),
            ("sh fmt.sh>/dev/null", "fmt.sh"),
            ("sh fmt.sh|cat", "fmt.sh"),
            ("sh 'my fmt.sh'", "my fmt.sh"),
            ("sh \"my fmt.sh\"", "my fmt.sh"),
            ("sh my\\ fmt.sh", "my fmt.sh"),
            ("sh -c \"sh 'x y.sh'; true\"", "x y.sh"),
            ("bash -ec 'sh -c \"sh z.sh\"'", "z.sh"),
            ("\"$HAE_PLUGIN_DIR/hooks/c.sh\"", "/p d/hooks/c.sh"),
            ("${HAE_PLUGIN_DIR}/c.sh", "/p d/c.sh"),
            ("sh ~/x.sh", "/home/u/x.sh"),
            ("sh a\"b c\"d.sh", "ab cd.sh"),
        ] {
            assert!(
                words(script).contains(&word.to_owned()),
                "{script}: {:?}",
                words(script)
            );
        }
        assert!(!words("sh $OTHER/x.sh").iter().any(|w| w.contains("x.sh")));
        assert!(!words("sh $(pwd)/x.sh").iter().any(|w| w.contains("x.sh")));
        assert_eq!(shell_words("sh 'open", &vars, None), None);
        assert_eq!(shell_words("sh -c 'sh \"open'", &vars, None), None);
    }

    /// T33-004: wrappers and `--` before a shell's `-c` are read through; each construct whose
    /// files cannot be known gives its reason; plain commands give none.
    #[test]
    fn t33_shell_words_unwrap_wrappers_and_say_what_is_not_checked() {
        let vars = [("HAE_PROJECT_DIR", "/p")];
        let read = |s: &str| shell_words(s, &vars, None).unwrap();
        for script in [
            "env X=1 sh -c 'sh fmt.sh'",
            "env -u A -i X=1 sh -c 'sh fmt.sh'",
            "timeout 60 sh -c 'sh fmt.sh'",
            "timeout -s KILL 60 sh -c 'sh fmt.sh'",
            "nice -n 5 sh -c 'sh fmt.sh'",
            "exec sh -c 'sh fmt.sh'",
            "command sh -c 'sh fmt.sh'",
            "nohup time sh -c 'sh fmt.sh'",
            "sh -c -- 'sh fmt.sh'",
        ] {
            let (words, unchecked) = read(script);
            assert!(words.contains(&"fmt.sh".to_owned()), "{script}: {words:?}");
            assert_eq!(unchecked, None, "{script}");
        }
        for (script, reason) in [
            ("sh <<'EOF'\nsh fmt.sh\nEOF\n", 0),
            ("python3 <<EOF\nprint(1)\nEOF\n", 0),
            ("eval 'sh fmt.sh'", 1),
            ("echo 'sh fmt.sh' | sh", 2),
            ("cat x | python3 -", 2),
            ("cat x | source /dev/stdin", 2),
            ("sh $(echo fmt.sh)", 3),
            ("sh <(cat fmt.sh)", 3),
            ("sh $OTHER/fmt.sh", 4),
            ("sh ${X:-fmt.sh}", 4),
            ("sh fm*.sh", 5),
            ("sh fmt.s?", 5),
            ("sh {fmt,x}.sh", 5),
            ("sudo sh -c 'sh fmt.sh'", 6),
            ("xargs sh -c 'sh fmt.sh'", 6),
            // T35-003
            ("sh <<< 'sh fmt.sh'", 0),
            ("bash -s <<< 'sh fmt.sh'", 0),
            ("python3 <<< 'import os'", 0),
            ("env -S 'sh fmt.sh'", 7),
            ("env --split-string='sh fmt.sh'", 7),
            ("timeout 5 env -S'sh fmt.sh'", 7),
        ] {
            assert_eq!(read(script).1, Some(UNCHECKED[reason]), "{script}");
        }
        for script in [
            "sh fmt.sh",
            "cat <<EOF > notes.txt\nhello\nEOF\n",
            "sh fmt.sh | cat",
            "cat x | sh fmt.sh",
            "sh \"$HAE_PROJECT_DIR/fmt.sh\"",
            "[ -f fmt.sh ] && sh 'fm*.sh'",
            "sh fm\\*.sh",
            "source fmt.sh",
            "cat <<< 'sh fmt.sh'",
            "env -i sh fmt.sh",
        ] {
            assert_eq!(read(script).1, None, "{script}");
        }
    }
}
