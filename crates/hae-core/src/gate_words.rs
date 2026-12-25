//! T54-015: the words of a `bash` command as the shell will see them, for the credential gate: quotes
//! and backslashes removed, `~`, `$HOME`, `${HOME}` and the XDG variables replaced by what the shell
//! will put there, and a flag for a word whose expansion the gate cannot know (another variable, a
//! command substitution, arithmetic, a brace or extglob form). One place, so the glob match and the
//! cd tracking read the same words.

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
        if word.0 == SEP {
            out.push(Vec::new());
        } else if let Some(last) = out.last_mut() {
            last.push(word);
        }
    }
    out
}

/// The words in order, quotes dropped and the known expansions made (no `=`/`:` pieces).
pub(crate) fn plain(script: &str) -> Vec<String> {
    split(script)
        .into_iter()
        .map(|(w, _)| expand(&w).text)
        .collect()
}

/// The words of `script` with quotes and backslashes dropped, nothing expanded.
pub(crate) fn unexpanded(script: &str) -> Vec<String> {
    split(script).into_iter().map(|(w, _)| w).collect()
}

/// Words split on unquoted blanks and `;&|<>()`, quotes and backslashes dropped; the flag is an
/// extglob group (`@(a|b)`, `*(x)`, …) or a `$(…)` kept whole in its word.
fn split(script: &str) -> Vec<(String, bool)> {
    split_with(script, false)
}

/// The word [`split_with`] puts between two commands when asked to.
const SEP: &str = "\u{0}";

/// [`split`]; with `seps`, a [`SEP`] word where a command ends (`;&|()` or a newline).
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
                    out.push((SEP.to_owned(), false));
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
