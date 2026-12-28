//! T54-015: the words of a `bash` command as the shell will see them, for the credential gate: quotes
//! and backslashes removed, `~`, `$HOME`, `${HOME}` and the XDG variables replaced by what the shell
//! will put there, and a flag for a word whose expansion the gate cannot know (another variable, a
//! command substitution, arithmetic, a brace or extglob form). One place, so the glob match and the
//! cd tracking read the same words.

use std::collections::BTreeMap;

/// One word of a command.
pub(crate) struct Word {
    /// The text after quote removal and the known expansions.
    pub text: String,
    /// Part of it is something the gate cannot expand (`$X`, `` `…` ``, `$(…)`, `{a,b}`, `@(a|b)`).
    pub unknown: bool,
    /// The expansion changed the word (it began as `~…` or held `$HOME`…).
    pub expanded: bool,
}

/// Variables whose value the shell gets from the engine's own environment; an unset one is empty.
const KNOWN: [&str; 5] = [
    "HOME",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];

/// The words of `script`, each also as the pieces after `=`, `:` and `,` (an assignment, a list).
/// T54-019: a quoted string given to a shell (`sh -c '…'`, `eval "…"`, `alias c='…'`) is read once
/// more as words of its own, one level deep.
pub(crate) fn words(script: &str) -> Vec<Word> {
    let mut out = Vec::new();
    // The inside of a `$(…)` or a backtick pair is read as words of its own as well.
    let inner = script.replace("$(", " ").replace('`', " ");
    let mut raws = Vec::new();
    for command in commands_of(script) {
        let shell = command.iter().any(|w| SHELLS.contains(&base_name(&w.0)));
        for (text, wild) in command {
            if shell && text.contains(char::is_whitespace) {
                raws.extend(split(&text));
            }
            raws.push((text, wild));
        }
    }
    for raw in raws.into_iter().chain(split(&inner)) {
        let (text, wild) = raw;
        let brace = text.contains('{') && (text.contains(',') || text.contains(".."));
        for piece in std::iter::once(text.as_str()).chain(text.split(['=', ':'])) {
            if piece.is_empty() {
                continue;
            }
            // T54-023: `{a,b}` and `@(a|b)` are alternatives the shell lists exactly: each is a
            // word of its own, known when nothing else in it is unknown.
            let variants = alternatives(piece);
            let listed = variants.len() > 1 || variants.first().is_some_and(|v| v != piece);
            for variant in variants {
                let mut word = expand(&variant);
                word.unknown |= !listed && (wild || brace);
                out.push(word);
            }
        }
    }
    out
}

/// `piece` with each `{a,b}` and `@(a|b)` group replaced by each of its alternatives, up to 64
/// words; a group with a `$`, a backtick, a nested group or a range (`{1..3}`) is left as written.
fn alternatives(piece: &str) -> Vec<String> {
    let mut words = vec![piece.to_owned()];
    for _ in 0..4 {
        let mut next = Vec::new();
        let mut changed = false;
        for word in &words {
            let group = word.char_indices().find_map(|(at, c)| {
                let (open, close, sep, skip) = match c {
                    '{' => ('{', '}', ',', 0),
                    '@' if word[at + 1..].starts_with('(') => ('(', ')', '|', 1),
                    _ => return None,
                };
                let inner_at = at + skip + 1;
                let end = word[inner_at..].find(close)? + inner_at;
                let inner = &word[inner_at..end];
                (inner.contains(sep) || open == '(')
                    .then_some(())
                    .filter(|()| !inner.contains(['$', '`', '{', '(', '}', ')']))
                    .map(|()| (at, end, inner.split(sep).collect::<Vec<_>>()))
            });
            match group {
                Some((at, end, parts)) if next.len() + parts.len() <= 64 => {
                    changed = true;
                    next.extend(
                        parts
                            .iter()
                            .map(|p| format!("{}{p}{}", &word[..at], &word[end + 1..])),
                    );
                }
                _ => next.push(word.clone()),
            }
        }
        words = next;
        if !changed {
            break;
        }
    }
    words
}

/// Programs that read a string as a command.
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "dash", "ksh", "eval", "alias"];

fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The simple commands of `script` (split at `;&|()` and newlines), each as its words with the
/// quotes dropped and the known expansions made.
pub(crate) fn commands(script: &str) -> Vec<Vec<String>> {
    commands_of(script)
        .into_iter()
        .filter(|c| !c.is_empty())
        .map(|c| c.into_iter().map(|(w, _)| expand(&w).text).collect())
        .collect()
}

fn commands_of(script: &str) -> Vec<Vec<(String, bool)>> {
    let mut out = vec![Vec::new()];
    for word in split_with(script, true) {
        if word.0 == REDIRECT {
        } else if word.0.starts_with(SEP) {
            out.push(Vec::new());
        } else if let Some(last) = out.last_mut() {
            last.push(word);
        }
    }
    out
}

/// The words of `script` in order (quotes and backslashes dropped, nothing expanded), each with `true` when it is only text to the
/// command it stands in (T103-006): an argument of `echo` or `printf` whose output goes to no pipe
/// and no file, an assignment (but one of git's own variables), or what a `$(…)` gives git as a
/// revision or a message ([`given_to_git`]). What a `$(…)` in it runs is not part of that:
/// [`substitutions`].
pub(crate) fn told(script: &str) -> Vec<(String, bool)> {
    let tokens = split_with(script, true);
    let computed = computed(script);
    let mut out = Vec::new();
    let mut start = 0;
    while start < tokens.len() {
        let len = (tokens[start..].iter())
            .position(|(w, _)| w.starts_with(SEP) && w != REDIRECT)
            .unwrap_or(tokens.len() - start);
        let end = start + len;
        let sep = |at: usize| tokens.get(at).map(|(w, _)| w.as_str());
        let piped = sep(end) == Some("\u{0}|") && sep(end + 1) != Some("\u{0}|");
        let command: Vec<&String> = (tokens[start..end].iter()).map(|(w, _)| w).collect();
        let redirected = command.iter().any(|w| *w == REDIRECT);
        let at = (command.iter())
            .position(|w| !KEYWORDS.contains(&w.as_str()) && assignment(w).is_none())
            .unwrap_or(command.len());
        let says = (command.get(at)).is_some_and(|w| ["echo", "printf"].contains(&w.as_str()));
        // `for NAME in $(…)` sets a variable, as an assignment does.
        let sets = command.get(at).is_some_and(|w| *w == "for");
        for (i, word) in command.iter().copied().enumerate() {
            let text = match assignment(word) {
                Some((name, _)) if i < at => !name.starts_with("GIT_"),
                _ if says => i > at && !piped && !redirected,
                _ if sets => !substitutions(word).is_empty(),
                _ => i > at && given_to_git(&command[at..], i - at, &computed),
            };
            if word != REDIRECT {
                // a backtick pair is cut at its blanks, so its pieces are never just text
                out.push((word.clone(), text && !word.contains('`')));
            }
        }
        start = end + 1;
    }
    out
}

/// Words a simple command may stand behind.
const KEYWORDS: [&str; 10] = [
    "do", "then", "else", "if", "while", "until", "elif", "{", "!", "time",
];

/// `NAME=value` as `(NAME, value)`.
fn assignment(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let mut chars = name.chars();
    let first = chars.next()?;
    ((first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
    .then_some((name, value))
}

/// The commands inside the `$(…)` of `word`, outermost ones only.
pub(crate) fn substitutions(word: &str) -> Vec<String> {
    let (mut out, mut rest) = (Vec::new(), word);
    while let Some((_, body)) = rest.split_once("$(") {
        let mut depth = 1;
        let end = (body.find(|c: char| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        }))
        .unwrap_or(body.len());
        out.push(body[..end].to_owned());
        rest = &body[end..];
    }
    out
}

/// The subcommands of git that read a word as a revision, a path below the work tree or a name.
const GIT_REVISIONS: &[&str] = &[
    "add",
    "branch",
    "checkout",
    "cherry-pick",
    "commit",
    "diff",
    "grep",
    "log",
    "merge",
    "merge-base",
    "push",
    "rebase",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "revert",
    "show",
    "stash",
    "switch",
    "tag",
    "whatchanged",
];

/// T110-002: whether the word at `i` of `command` is what a `$(…)` gives git where git takes a
/// revision, a path of its repository or a message: it opens no folder outside. Not where git takes
/// a file or a folder (`-C`, `-F`, `--no-index`). Two paths outside the repository make `git diff`
/// compare them, so there the `$(…)` must print commits.
fn given_to_git(command: &[&String], i: usize, computed: &BTreeMap<String, String>) -> bool {
    let word = inline(command[i], computed);
    let runs = substitutions(&word);
    if runs.is_empty() || word.starts_with('-') || base_name(command[0]) != "git" {
        return false;
    }
    let mut at = 1;
    while command.get(at).is_some_and(|w| w.starts_with('-')) {
        let valued = ["-C", "-c", "--git-dir", "--work-tree", "--attr-source"];
        at += 1 + usize::from(valued.contains(&command[at].as_str()));
    }
    if at >= i || !GIT_REVISIONS.contains(&command[at].as_str()) {
        return false;
    }
    let before = command[i - 1].as_str();
    let takes_a_file = before == REDIRECT
        || (before.starts_with("--")
            && (before.contains("file") || ["--template", "--output"].contains(&before)))
        || (before.starts_with('-')
            && !before.starts_with("--")
            && before.ends_with(['F', 'f', 'o', 'O', 'S', 't']));
    if takes_a_file || command.iter().any(|w| w.starts_with("--no-i")) {
        return false;
    }
    let rest = (runs.iter()).fold(word, |word, run| word.replace(&format!("$({run})"), ""));
    command[at] != "diff"
        || (!rest.contains(['$', '`']) && runs.iter().all(|r| prints_revisions(r)))
}

/// Whether all that `run` prints is commits, or names of branches and tags: a few forms of git, and
/// `head` or `tail` of them.
pub(crate) fn prints_revisions(run: &str) -> bool {
    /// The options of `git log` and `git rev-list` that print nothing but the commit.
    const LISTS: &[&str] = &[
        "-n",
        "--after",
        "--all",
        "--author",
        "--before",
        "--diff-filter",
        "--first-parent",
        "--follow",
        "--format=%H",
        "--format=%h",
        "--grep",
        "--max-count",
        "--max-parents",
        "--merges",
        "--no-merges",
        "--pretty=%H",
        "--pretty=%h",
        "--pretty=format:%H",
        "--pretty=format:%h",
        "--reverse",
        "--since",
        "--skip",
        "--until",
    ];
    let number = |w: &str| w.bytes().all(|b| b.is_ascii_digit());
    let mut commands = commands_of(run);
    commands.retain(|c| !c.is_empty());
    !commands.is_empty()
        && commands.iter().all(|c| {
            let words: Vec<&str> = c.iter().map(|(w, _)| w.as_str()).collect();
            let args = words.get(2..).unwrap_or_default();
            match words[..words.len().min(2)] {
                ["git", "merge-base" | "describe" | "symbolic-ref"] => true,
                ["git", "branch" | "tag"] => !args.iter().any(|a| a.starts_with("--fo")),
                // It repeats an option it does not know, and `HEAD:<file>` is a file's content.
                ["git", "rev-parse"] => args.iter().all(|a| {
                    let known = ["--short", "--verify", "--abbrev-ref", "-q", "--quiet"];
                    !a.contains([':', '$', '`'])
                        && (!a.starts_with('-') || known.iter().any(|k| a.starts_with(k)))
                }),
                ["git", "log"] if !args.iter().any(|a| a.contains("=%") || a.contains(":%")) => {
                    false
                }
                ["git", "log" | "rev-list"] => args.iter().all(|a| {
                    !a.starts_with('-')
                        || *a == "--"
                        || number(&a[1..])
                        || (LISTS.iter()).any(|known| match known.ends_with(['H', 'h']) {
                            true => a == known,
                            false => a.starts_with(known),
                        })
                }),
                ["head" | "tail", ..] => words[1..].iter().all(|a| a.starts_with('-') || number(a)),
                _ => false,
            }
        })
}

/// T110-002: the variables of `script` whose every value is one `$(…)` (`b=$(git merge-base …)`,
/// `for c in $(git rev-list …)`), with the command in it. Set in any other way, it is left out, as
/// in [`literals`].
pub(crate) fn computed(script: &str) -> BTreeMap<String, String> {
    let (mut known, mut lost) = (BTreeMap::new(), Vec::new());
    for command in commands_of(script) {
        let mut words = command.iter().map(|(w, _)| w.as_str()).peekable();
        while words.next_if(|w| KEYWORDS.contains(w)).is_some() {}
        if ["eval", "source", "."].contains(words.peek().unwrap_or(&"")) {
            return BTreeMap::new();
        }
        let mut set = |name: &str, value: &str| {
            let run = (value.strip_prefix("$(")).and_then(|v| v.strip_suffix(')'));
            let run = run.filter(|run| substitutions(value) == [*run]);
            let before = known.get(name).map(String::as_str);
            match run {
                Some(run) if before.is_none_or(|b| b == run) => {
                    known.insert(name.to_owned(), run.to_owned());
                }
                _ => lost.push(name.to_owned()),
            }
        };
        if words.next_if_eq(&"for").is_some() {
            let name = words.next().unwrap_or_default();
            match (words.next(), words.next(), words.next()) {
                (Some("in"), Some(value), None) => set(name, value),
                _ => set(name, ""),
            }
            continue;
        }
        for word in words {
            match assignment(word) {
                Some((name, value)) => set(name, value),
                // `read NAME`, `NAME+=…`: no value the script writes.
                None => set(word.split('+').next().unwrap_or(word), ""),
            }
        }
    }
    known.retain(|name, _| {
        !lost.contains(name)
            && !script.contains(&format!("{{{name}:="))
            && !script.contains(&format!("{{{name}="))
    });
    known
}

/// `word` with each variable of [`computed`] written as its `$(…)`.
pub(crate) fn inline(word: &str, computed: &BTreeMap<String, String>) -> String {
    let (mut out, mut rest) = (String::new(), word);
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let (name, after) = match tail.strip_prefix('{').and_then(|t| t.split_once('}')) {
            Some(braced) => braced,
            None => tail.split_at(
                tail.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(tail.len()),
            ),
        };
        match computed.get(name) {
            Some(run) => {
                out.push_str(&format!("$({run})"));
                rest = after;
            }
            None => {
                out.push('$');
                rest = tail;
            }
        }
    }
    out + rest
}

/// The variables of `script` whose every value is written in it (`C=/a/b`, `for r in a b`), with
/// those values (T103-006). Any other way to set one (`read C`, `C+=`, `${C:=…}`, a glob, a
/// substitution, `eval`, a sourced file) leaves it out. `$PWD` is `.` (T95-013), read from each
/// folder a `cd` leads to, unless one leads to a folder the script does not say.
pub(crate) fn literals(script: &str) -> BTreeMap<String, Vec<String>> {
    let commands = commands_of(script);
    let lost = commands.iter().any(|c| {
        let to = c
            .iter()
            .position(|(w, _)| ["cd", "pushd", "popd"].contains(&w.as_str()));
        to.is_some_and(|at| {
            let mut to = c[at + 1..].iter();
            c[at].0 == "popd" || to.any(|(w, _)| w.starts_with('-') || expand(w).unknown)
        })
    });
    let here = if lost {
        vec![]
    } else {
        vec![("PWD".to_owned(), vec![".".to_owned()])]
    };
    let mut known: BTreeMap<String, Vec<String>> = here.into_iter().collect();
    let pwd = known.clone();
    let (mut unknown, mut bare) = (Vec::new(), Vec::new());
    for command in commands {
        let mut words = command.iter().map(|(w, _)| w.as_str()).peekable();
        while words.next_if(|w| KEYWORDS.contains(w)).is_some() {}
        if ["eval", "source", "."].contains(words.peek().unwrap_or(&"")) {
            return BTreeMap::new();
        }
        let mut set = |name: &str, value: &str| {
            let value = match with_literals(value, &pwd).as_deref() {
                Some([value]) => expand(value),
                _ => expand(value),
            };
            if value.unknown || value.text.contains(['*', '?', '[', '{']) {
                unknown.push(name.to_owned());
            } else {
                known.entry(name.to_owned()).or_default().push(value.text);
            }
        };
        if words.next_if_eq(&"for").is_some() {
            let name = words.next().unwrap_or_default();
            if words.next() == Some("in") {
                words.for_each(|w| set(name, w));
            } else {
                unknown.push(name.to_owned());
            }
            continue;
        }
        for word in words {
            match assignment(word) {
                Some((name, value)) => set(name, value),
                None => bare.push(word.split('+').next().unwrap_or(word).to_owned()),
            }
        }
    }
    known.retain(|name, _| {
        !unknown.contains(name)
            && !bare.contains(name)
            && !script.contains(&format!("{{{name}:="))
            && !script.contains(&format!("{{{name}="))
    });
    known
}

/// `word` with its variables replaced, one word for each combination of their values (whole, and
/// cut at blanks as an unquoted one is); `None` when one is not in `known`, or there are too many.
pub(crate) fn with_literals(
    word: &str,
    known: &BTreeMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    let mut out = vec![String::new()];
    let (mut rest, mut blanks) = (word, false);
    while let Some(at) = rest.find(['$', '`']) {
        out.iter_mut().for_each(|w| w.push_str(&rest[..at]));
        let tail = rest[at..].strip_prefix('$')?;
        // `$?`, `$#`, `$$`, `$!`: a number
        if let Some(after) = tail.strip_prefix(['?', '#', '$', '!']) {
            out.iter_mut().for_each(|w| w.push('0'));
            rest = after;
            continue;
        }
        let (name, after) = match tail.strip_prefix('{') {
            Some(inner) => inner.split_once('}')?,
            None => tail.split_at(
                tail.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(tail.len()),
            ),
        };
        let values = known.get(name)?;
        blanks |= values.iter().any(|v| v.contains(char::is_whitespace));
        out = (out.iter())
            .flat_map(|w| values.iter().map(move |v| format!("{w}{v}")))
            .collect();
        if out.len() > 64 {
            return None;
        }
        rest = after;
    }
    out.iter_mut().for_each(|w| w.push_str(rest));
    let pieces: Vec<String> = (out.iter())
        .filter(|_| blanks)
        .flat_map(|w| w.split_whitespace().map(str::to_owned))
        .collect();
    out.extend(pieces);
    Some(out)
}

/// The words in order, quotes dropped and the known expansions made (no `=`/`:` pieces).
pub(crate) fn plain(script: &str) -> Vec<String> {
    split(script)
        .into_iter()
        .map(|(w, _)| expand(&w).text)
        .collect()
}

/// Words split on unquoted blanks and `;&|<>()`, quotes and backslashes dropped; the flag is an
/// extglob group (`@(a|b)`, `*(x)`, …) or a `$(…)` kept whole in its word.
fn split(script: &str) -> Vec<(String, bool)> {
    split_with(script, false)
}

/// What the word [`split_with`] puts between two commands, when asked to, starts with: the
/// separator follows.
const SEP: char = '\u{0}';
/// The word it puts for a `<` or `>`, inside a command.
const REDIRECT: &str = "\u{0}>";

/// [`split`]; with `seps`, a [`SEP`] word where a command ends (`;&|()` or a newline) and a
/// [`REDIRECT`] one at a redirection.
fn split_with(script: &str, seps: bool) -> Vec<(String, bool)> {
    let (mut out, mut cur, mut wild) = (Vec::new(), String::new(), false);
    let (mut quote, mut depth) = (None::<char>, 0usize);
    let mut chars = script.chars().peekable();
    let flush = |cur: &mut String, wild: &mut bool, out: &mut Vec<(String, bool)>| {
        if !cur.is_empty() {
            out.push((std::mem::take(cur), *wild));
        }
        *wild = false;
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('\''), c) => cur.push(c),
            (Some(_), '\\') | (None, '\\') => cur.extend(chars.next()),
            // T54-019: `$'…'` is ANSI-C quoting, escapes decoded.
            (None, '$') if chars.peek() == Some(&'\'') => {
                chars.next();
                let mut body = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\'' => break,
                        '\\' => {
                            body.push(c);
                            body.extend(chars.next());
                        }
                        c => body.push(c),
                    }
                }
                cur.push_str(&ansi_c(&body));
            }
            (None, '\'' | '"') => quote = Some(c),
            (Some(_), c) => cur.push(c),
            (None, '(') if depth == 0 && cur.ends_with(['?', '*', '+', '@', '!', '$']) => {
                depth = 1;
                wild = true;
                cur.push(c);
            }
            (None, '(') if depth > 0 => {
                depth += 1;
                cur.push(c);
            }
            (None, ')') if depth > 0 => {
                depth -= 1;
                cur.push(c);
            }
            (None, c) if depth > 0 => cur.push(c),
            (None, c) if c.is_whitespace() || ";&|<>()".contains(c) => {
                flush(&mut cur, &mut wild, &mut out);
                if seps && (c == '\n' || ";&|()".contains(c)) {
                    out.push((format!("{SEP}{c}"), false));
                } else if seps && "<>".contains(c) {
                    out.push((REDIRECT.to_owned(), false));
                }
            }
            (None, c) => cur.push(c),
        }
    }
    flush(&mut cur, &mut wild, &mut out);
    out
}

/// The text a `$'…'` body stands for: `\xHH`, `\NNN`, `\uHHHH`, `\UHHHHHHHH` and the one-letter
/// escapes; any other `\c` is `c` kept with its backslash, as bash does.
fn ansi_c(body: &str) -> String {
    let (mut out, mut chars) = (String::new(), body.chars().peekable());
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(e) = chars.next() else { break };
        let number = |chars: &mut std::iter::Peekable<std::str::Chars>, radix: u32, max: usize| {
            let mut digits = String::new();
            while digits.len() < max && chars.peek().is_some_and(|d| d.is_digit(radix)) {
                digits.extend(chars.next());
            }
            u32::from_str_radix(&digits, radix)
                .ok()
                .and_then(char::from_u32)
        };
        match e {
            'x' => out.extend(number(&mut chars, 16, 2)),
            'u' => out.extend(number(&mut chars, 16, 4)),
            'U' => out.extend(number(&mut chars, 16, 8)),
            '0'..='7' => {
                let mut digits = e.to_string();
                while digits.len() < 3 && chars.peek().is_some_and(|d| ('0'..='7').contains(d)) {
                    digits.extend(chars.next());
                }
                out.extend(
                    u32::from_str_radix(&digits, 8)
                        .ok()
                        .and_then(char::from_u32),
                );
            }
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'e' | 'E' => out.push('\u{1b}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '\\' | '\'' | '"' | '?' => out.push(e),
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// `~`, `~/…`, `$NAME`, `${NAME}` of the known names replaced; anything else with a `$` or a
/// backtick, and `~user` of another person, is kept as written and flagged.
fn expand(piece: &str) -> Word {
    let home = std::env::var("HOME").unwrap_or_default();
    let (mut text, mut unknown, mut expanded) = (String::new(), false, false);
    let mut rest = piece;
    if let Some(after) = piece.strip_prefix('~') {
        let end = after.find('/').unwrap_or(after.len());
        let user = &after[..end];
        if user.is_empty() || std::env::var("USER").is_ok_and(|u| u == user) {
            text.push_str(&home);
            rest = &after[end..];
            expanded = true;
        } else {
            unknown = true;
        }
    }
    let mut chars = rest.char_indices();
    while let Some((at, c)) = chars.next() {
        if c == '`' {
            unknown = true;
        }
        if c != '$' {
            text.push(c);
            continue;
        }
        let tail = &rest[at + 1..];
        let (name, used) = match tail.strip_prefix('{') {
            Some(inner) => inner
                .find('}')
                .map_or(("", 0), |end| (&inner[..end], end + 2)),
            None => {
                let end = tail
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(tail.len());
                (&tail[..end], end)
            }
        };
        if KNOWN.contains(&name) {
            text.push_str(&std::env::var(name).unwrap_or_default());
            expanded = true;
            chars.nth(used.saturating_sub(1));
        } else {
            unknown = true;
            text.push('$');
        }
    }
    Word {
        text,
        unknown,
        expanded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_c_quoting_is_decoded() {
        assert_eq!(plain(r"cat $'d\x61ta/m\157del'"), ["cat", "data/model"]);
        assert_eq!(
            plain(r"cat ~/$'\x64'ata"),
            [
                "cat",
                &format!("{}/data", std::env::var("HOME").unwrap_or_default())
            ]
        );
        assert_eq!(plain("echo $'a\\nb'"), ["echo", "a\nb"]);
    }

    #[test]
    fn a_quoted_shell_string_is_read_one_level() {
        let texts = |s: &str| words(s).into_iter().map(|w| w.text).collect::<Vec<_>>();
        assert!(texts("sh -c 'cat d*/hae/m*/k*'").contains(&"d*/hae/m*/k*".to_owned()));
        assert!(texts("eval \"cat a*/b*\"").contains(&"a*/b*".to_owned()));
        // Not a shell: an `echo` string stays one word.
        assert!(!texts("echo 'cat a*/b*'").contains(&"a*/b*".to_owned()));
    }

    /// T103-006: text a command only says, and variables whose values are in the script.
    #[test]
    fn told_words_and_literal_values() {
        let texts = |s: &str| {
            (told(s).into_iter())
                .filter_map(|(w, text)| text.then_some(w))
                .collect::<Vec<_>>()
        };
        assert_eq!(texts("x=$(date +%s); git show HEAD"), ["x=$(date +%s)"]);
        assert_eq!(texts("ls && echo \"a $?\" $b || true"), ["a $?", "$b"]);
        assert_eq!(texts("do echo $b"), ["$b"]);
        for said in [
            "echo `a`",
            "echo $b | sh",
            "echo $b > f",
            "GIT_DIR=$b git log",
            "ls $b",
        ] {
            assert!(texts(said).is_empty(), "{said}");
        }
        assert_eq!(substitutions("a $(b $(c)) $e $(f"), ["b $(c)", "f"]);
        let values = |script: &str, word: &str| with_literals(word, &literals(script));
        let list = |words: &[&str]| Some(words.iter().map(|w| (*w).to_owned()).collect());
        assert_eq!(values("C=/a; git -C \"$C\" log", "$C/x"), list(&["/a/x"]));
        assert_eq!(
            values("for r in a b; do git -C ../$r log; done", "../${r}"),
            list(&["../a", "../b"])
        );
        assert_eq!(values("C='a b'", "$C"), list(&["a b", "a", "b"]));
        assert_eq!(values("true", "exit $?"), list(&["exit 0"]));
        assert_eq!(values("true", "s/^/ / "), list(&["s/^/ / "]));
        for (script, word) in [
            ("ls", "$C"),
            ("C=/a; read C", "$C"),
            ("C=/a; C+=/b", "$C"),
            ("C=/a; C=$(b)", "$C"),
            ("C=/a; echo ${C:=/b}", "$C"),
            ("C=/a; printf -v C x", "$C"),
            ("C=/a; . ./f", "$C"),
            ("C=/a; eval \"C=/b\"", "$C"),
            ("for f in *; do cat $f; done", "$f"),
            ("C=/a", "${C%/*}"),
            ("C=/a", "$(b)"),
            ("C=/a", "`b`"),
        ] {
            assert_eq!(values(script, word), None, "{script}: {word}");
        }
    }

    /// T110-002: what a `$(…)` gives git as a revision or a message, and the forms that print commits.
    #[test]
    fn t110_what_a_substitution_gives_git() {
        let taken = |script: &str| {
            told(script)
                .into_iter()
                .any(|(w, text)| text && w.contains('$') && !w.contains("=$"))
        };
        for script in [
            "git diff $(git merge-base main HEAD)",
            "git --no-pager diff --stat \"$(git merge-base main HEAD)\"...HEAD -- src",
            "b=$(git merge-base main HEAD); git diff \"${b}\"..HEAD",
            "for c in $(git rev-list HEAD~3..HEAD); do git show $c; done",
            "git show $(cat rev.txt)",
            "git commit -qam \"$(printf one)\"",
            "git add $(ls src)",
        ] {
            assert!(taken(script), "{script}");
        }
        for script in [
            "git diff $(cat a) $(cat b)",
            "git diff $(git merge-base main HEAD)$X",
            "git diff --no-index $(git describe) x",
            "git -C $(cat where) log",
            "git --git-dir $(cat where) log",
            "git commit -F $(cat where)",
            "git commit -qF $(cat where)",
            "git log > $(cat where)",
            "git clone $(cat where)",
            "git zz $(git describe)",
            "grep -r git diff $(git describe)",
            "b=$(git describe); read b; git diff $b",
            "b=$(git describe); b+=x; git diff $b",
            "b=$(git describe); b=/; git diff $b",
            "b=$(git describe); . ./f; git diff $b",
            "git show $X",
        ] {
            assert!(!taken(script), "{script}");
        }
        for run in [
            "git merge-base main HEAD",
            "git rev-parse --short HEAD~1",
            "git log --format=%H -1 -- a.rs",
            "git rev-list --max-count=1 HEAD | tail -1",
            "git describe --tags --abbrev=0 2>/dev/null",
        ] {
            assert!(prints_revisions(run), "{run}");
        }
        for run in [
            "",
            "cat x",
            "git log -1",
            "git log -p --format=%H",
            "git log --raw --format=%H",
            "git log --format=%H%s",
            "git log --format=%s",
            "git rev-list --objects HEAD",
            "git rev-parse HEAD:a",
            "git rev-parse --text",
            "git rev-parse $x",
            "git branch --format=--text",
            "git describe; cat x",
            "git describe | head x",
            "git diff --raw",
        ] {
            assert!(!prints_revisions(run), "{run}");
        }
    }

    #[test]
    fn commands_split_at_separators() {
        assert_eq!(
            commands("cd && cat a; (cd x|y)\nz"),
            [
                vec!["cd"],
                vec!["cat", "a"],
                vec!["cd", "x"],
                vec!["y"],
                vec!["z"]
            ]
        );
    }
}
