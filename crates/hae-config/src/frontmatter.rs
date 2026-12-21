//! Frontmatter of markdown extension files (agents, commands, skills): a bounded YAML subset,
//! hand-written because the files come from cloned projects (design `V0.1-EXTENSIONS.md` B0).
//! Mappings by indentation (5 levels), block and flow lists of scalars, block lists of flat
//! mappings (at most 32 items, scalar values: hermes `required_environment_variables`), plain
//! and quoted scalars, `|`/`>` block scalars. Anchors, aliases, tags and flow mappings are refused.

use serde_json::{Map, Value};

const MAX_FILE: usize = 1 << 20;
const MAX_FRONTMATTER: usize = 64 << 10;
const MAX_DEPTH: usize = 5;
/// Items of one list that holds mappings.
const MAX_MAPPING_ITEMS: usize = 32;

#[derive(Debug, thiserror::Error)]
#[error("frontmatter line {line}: {message}")]
pub struct FrontmatterError {
    pub line: usize,
    pub message: String,
}

fn fail<T>(line: usize, message: impl Into<String>) -> Result<T, FrontmatterError> {
    Err(FrontmatterError {
        line,
        message: message.into(),
    })
}

/// Split `text` into frontmatter (as a JSON object) and body. A file whose first line is not
/// `---` has an empty frontmatter and is all body.
pub fn parse(text: &str) -> Result<(Map<String, Value>, &str), FrontmatterError> {
    if text.len() > MAX_FILE {
        return fail(1, "file over 1 MiB");
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut raw = text.split_inclusive('\n');
    let Some(first) = raw.next() else {
        return Ok((Map::new(), text));
    };
    if trim_eol(first) != "---" {
        return Ok((Map::new(), text));
    }
    let mut offset = first.len();
    let mut lines = Vec::new();
    for line in raw {
        offset += line.len();
        let line = trim_eol(line);
        if line == "---" {
            if offset - first.len() > MAX_FRONTMATTER {
                return fail(1, "frontmatter over 64 KiB");
            }
            let mut parser = Parser { lines, pos: 0 };
            parser.check_lines()?;
            let map = parser.mapping(0, 1)?;
            return Ok((map, &text[offset..]));
        }
        lines.push((lines.len() + 2, line));
    }
    fail(1, "no closing `---`")
}

fn trim_eol(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_list_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

struct Parser<'a> {
    /// `(file line number, text)`.
    lines: Vec<(usize, &'a str)>,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn check_lines(&self) -> Result<(), FrontmatterError> {
        for &(n, line) in &self.lines {
            if line.trim_start_matches([' ', '\t']).len() < line.trim_start_matches(' ').len() {
                return fail(n, "tab in indentation");
            }
            if line == "..." || line.starts_with("--- ") {
                return fail(n, "multiple documents are not supported");
            }
        }
        Ok(())
    }

    /// Next line that is neither blank nor a comment, without consuming it.
    fn peek(&mut self) -> Option<(usize, &'a str)> {
        while let Some(&(n, line)) = self.lines.get(self.pos) {
            let text = line.trim();
            if !text.is_empty() && !text.starts_with('#') {
                return Some((n, line));
            }
            self.pos += 1;
        }
        None
    }

    fn mapping(
        &mut self,
        indent: usize,
        depth: usize,
    ) -> Result<Map<String, Value>, FrontmatterError> {
        let mut map = Map::new();
        while let Some((n, line)) = self.peek() {
            let ind = indent_of(line);
            if ind < indent {
                break;
            }
            if ind > indent {
                return fail(n, "unexpected indentation");
            }
            self.pos += 1;
            let (key, rest) = split_key(&line[ind..], n)?;
            if map.contains_key(&key) {
                return fail(n, format!("duplicate key `{key}`"));
            }
            let value = self.value(rest.trim(), indent, depth, n)?;
            map.insert(key, value);
        }
        Ok(map)
    }

    fn value(
        &mut self,
        rest: &str,
        indent: usize,
        depth: usize,
        n: usize,
    ) -> Result<Value, FrontmatterError> {
        match rest {
            "" => {}
            _ if rest.starts_with('#') => {}
            "|" | "|-" | ">" | ">-" => {
                return Ok(Value::String(self.block_scalar(indent, rest)?));
            }
            _ if rest.starts_with(['|', '>']) => return fail(n, "unsupported block scalar header"),
            _ if rest.starts_with('[') => return flow_list(rest, n),
            _ => return scalar(rest, n),
        }
        // Empty value: a nested mapping or list, or null.
        let Some((child_n, child)) = self.peek() else {
            return Ok(Value::Null);
        };
        let child_indent = indent_of(child);
        if child_indent >= indent && is_list_item(&child[child_indent..]) {
            return self.list(child_indent, depth);
        }
        if child_indent <= indent {
            return Ok(Value::Null);
        }
        if depth == MAX_DEPTH {
            return fail(child_n, format!("more than {MAX_DEPTH} nesting levels"));
        }
        Ok(Value::Object(self.mapping(child_indent, depth + 1)?))
    }

    /// A block list at `indent` whose key is at `depth`; a mapping item is one level deeper.
    fn list(&mut self, indent: usize, depth: usize) -> Result<Value, FrontmatterError> {
        let mut items = Vec::new();
        let mut mappings = 0;
        while let Some((n, line)) = self.peek() {
            let text = &line[indent_of(line)..];
            if indent_of(line) != indent || !is_list_item(text) {
                break;
            }
            self.pos += 1;
            let item = text[1..].trim();
            if is_list_item(item) || item.starts_with('[') {
                return fail(n, "list items must be scalars or flat mappings");
            }
            let mapping = !item.starts_with(['"', '\''])
                && (item.contains(": ") || strip_comment(item).ends_with(':'));
            if mapping {
                mappings += 1;
                if mappings > MAX_MAPPING_ITEMS {
                    return fail(
                        n,
                        format!("more than {MAX_MAPPING_ITEMS} mappings in a list"),
                    );
                }
                if depth == MAX_DEPTH {
                    return fail(n, format!("more than {MAX_DEPTH} nesting levels"));
                }
                // The item's keys line up with the text after `- `.
                let column = indent + text.len() - text[1..].trim_start().len();
                items.push(Value::Object(self.item_mapping(item, column, n)?));
                continue;
            }
            items.push(if item.is_empty() {
                Value::Null
            } else {
                scalar(item, n)?
            });
        }
        Ok(Value::Array(items))
    }

    /// The flat mapping of one list item: `first` is the text after `- `, further keys sit at
    /// `column`. Values are scalars or block scalars; nesting is refused.
    fn item_mapping(
        &mut self,
        first: &str,
        column: usize,
        first_n: usize,
    ) -> Result<Map<String, Value>, FrontmatterError> {
        let mut map = Map::new();
        let mut entry = Some((first_n, first));
        while let Some((n, text)) = entry.take() {
            let (key, rest) = split_key(text, n)?;
            if map.contains_key(&key) {
                return fail(n, format!("duplicate key `{key}`"));
            }
            let rest = rest.trim();
            let value = match rest {
                "|" | "|-" | ">" | ">-" => Value::String(self.block_scalar(column, rest)?),
                _ if rest.starts_with(['|', '>']) => {
                    return fail(n, "unsupported block scalar header");
                }
                _ if rest.starts_with('[') => {
                    return fail(n, "values in a list of mappings must be scalars");
                }
                _ if rest.is_empty() || rest.starts_with('#') => {
                    let nested = |l: &str| {
                        let ind = indent_of(l);
                        ind > column || (ind == column && is_list_item(&l[ind..]))
                    };
                    if self.peek().is_some_and(|(_, l)| nested(l)) {
                        return fail(n, "values in a list of mappings must be scalars");
                    }
                    Value::Null
                }
                _ => scalar(rest, n)?,
            };
            map.insert(key, value);
            if let Some((n, line)) = self.peek() {
                let ind = indent_of(line);
                if ind > column {
                    return fail(n, "unexpected indentation");
                }
                if ind == column && !is_list_item(&line[ind..]) {
                    self.pos += 1;
                    entry = Some((n, &line[ind..]));
                }
            }
        }
        Ok(map)
    }

    /// `|` keeps line breaks, `>` folds lines into spaces (a blank line is a break); a `-`
    /// strips the final newline. Trailing blank lines are dropped (YAML "clip").
    fn block_scalar(&mut self, indent: usize, header: &str) -> Result<String, FrontmatterError> {
        let mut lines: Vec<&str> = Vec::new();
        let mut content_indent = None;
        while let Some(&(n, line)) = self.lines.get(self.pos) {
            if line.trim().is_empty() {
                lines.push("");
                self.pos += 1;
                continue;
            }
            let ind = indent_of(line);
            if ind <= indent {
                break;
            }
            let content = *content_indent.get_or_insert(ind);
            if ind < content {
                return fail(n, "block scalar line is less indented than its first line");
            }
            lines.push(&line[content..]);
            self.pos += 1;
        }
        while lines.last() == Some(&"") {
            lines.pop();
        }
        let mut out = String::new();
        if header.starts_with('|') {
            out = lines.join("\n");
        } else {
            // shortcut: more-indented lines are folded too (YAML keeps their breaks); add when a file needs it.
            let mut after_break = true;
            for line in &lines {
                if line.is_empty() {
                    out.push('\n');
                    after_break = true;
                } else {
                    if !after_break {
                        out.push(' ');
                    }
                    out.push_str(line);
                    after_break = false;
                }
            }
        }
        if !header.ends_with('-') && !lines.is_empty() {
            out.push('\n');
        }
        Ok(out)
    }
}

/// `key: rest` → (key, rest). Keys may be plain or quoted.
fn split_key(line: &str, n: usize) -> Result<(String, &str), FrontmatterError> {
    if is_list_item(line) {
        return fail(n, "expected `key: value`, found a list item");
    }
    let (key, rest) = if line.starts_with(['"', '\'']) {
        let (key, rest) = quoted(line, n)?;
        let Some(rest) = rest.trim_start().strip_prefix(':') else {
            return fail(n, "expected `:` after the quoted key");
        };
        (key, rest)
    } else {
        let colon = line
            .char_indices()
            .find(|&(i, c)| c == ':' && line[i + 1..].chars().next().is_none_or(|c| c == ' '));
        let Some((i, _)) = colon else {
            return fail(n, "expected `key: value`");
        };
        let key = line[..i].trim_end();
        if key == "<<" {
            return fail(n, "merge keys are not supported");
        }
        if let Some(message) = refused(key) {
            return fail(n, message);
        }
        if key.starts_with(['?', '[', '|', '>', '@', '`', '%']) {
            return fail(n, format!("unsupported key `{key}`"));
        }
        (key.to_owned(), &line[i + 1..])
    };
    if !rest.is_empty() && !rest.starts_with(' ') {
        return fail(n, "expected a space after `:`");
    }
    Ok((key, rest))
}

/// Plain scalars that start a construct this subset refuses.
fn refused(text: &str) -> Option<&'static str> {
    let mut chars = text.chars();
    match chars.next()? {
        '&' => Some("anchors are not supported"),
        '!' => Some("tags are not supported"),
        // A bare `*` (or `*.rs`) is a string: permission patterns use it.
        '*' if chars
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') =>
        {
            Some("aliases are not supported")
        }
        '{' => Some("flow mappings are not supported"),
        _ => None,
    }
}

/// Plain text up to a ` #` comment.
fn strip_comment(text: &str) -> &str {
    let hash = text
        .char_indices()
        .find(|&(i, c)| c == '#' && (i == 0 || text[..i].ends_with([' ', '\t'])));
    match hash {
        Some((i, _)) => text[..i].trim_end(),
        None => text,
    }
}

fn scalar(text: &str, n: usize) -> Result<Value, FrontmatterError> {
    if text.starts_with(['"', '\'']) {
        let (value, rest) = quoted(text, n)?;
        let rest = rest.trim_start();
        if !rest.is_empty() && !rest.starts_with('#') {
            return fail(n, "unexpected text after a quoted scalar");
        }
        return Ok(Value::String(value));
    }
    let text = strip_comment(text).trim();
    if let Some(message) = refused(text) {
        return fail(n, message);
    }
    Ok(match text {
        "" | "~" => Value::Null,
        _ if text.eq_ignore_ascii_case("null") => Value::Null,
        _ if text.eq_ignore_ascii_case("true") => Value::Bool(true),
        _ if text.eq_ignore_ascii_case("false") => Value::Bool(false),
        _ => number(text).unwrap_or_else(|| Value::String(text.to_owned())),
    })
}

fn number(text: &str) -> Option<Value> {
    let numeric = text.bytes().any(|b| b.is_ascii_digit())
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b));
    if !numeric {
        return None;
    }
    if let Ok(i) = text.parse::<i64>() {
        return Some(Value::from(i));
    }
    serde_json::Number::from_f64(text.parse().ok()?).map(Value::Number)
}

/// A quoted scalar at the start of `text` → (value, text after the closing quote).
fn quoted(text: &str, n: usize) -> Result<(String, &str), FrontmatterError> {
    let single = text.starts_with('\'');
    let mut out = String::new();
    let mut chars = text[1..].char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\'' if single => {
                if chars.next_if(|&(_, c)| c == '\'').is_none() {
                    return Ok((out, &text[i + 2..]));
                }
                out.push('\'');
            }
            '"' if !single => return Ok((out, &text[i + 2..])),
            '\\' if !single => out.push(match chars.next().map(|(_, c)| c) {
                Some('"') => '"',
                Some('\\') => '\\',
                Some('/') => '/',
                Some('n') => '\n',
                Some('t') => '\t',
                other => {
                    let shown = other.map(String::from).unwrap_or_default();
                    return fail(n, format!("unsupported escape `\\{shown}`"));
                }
            }),
            _ => out.push(c),
        }
    }
    fail(n, "unterminated quoted scalar")
}

/// `[a, "b"]` on one line.
fn flow_list(text: &str, n: usize) -> Result<Value, FrontmatterError> {
    let mut items = Vec::new();
    let mut rest = &text[1..];
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(']') {
            let after = after.trim_start();
            if !after.is_empty() && !after.starts_with('#') {
                return fail(n, "unexpected text after a flow list");
            }
            return Ok(Value::Array(items));
        }
        if rest.starts_with(['"', '\'']) {
            let (value, after) = quoted(rest, n)?;
            items.push(Value::String(value));
            rest = after.trim_start();
        } else {
            let end = rest.find([',', ']']).unwrap_or(rest.len());
            let item = rest[..end].trim();
            if item.starts_with(['[', '{']) || item.contains(['[', '{']) {
                return fail(n, "nested flow collections are not supported");
            }
            if !item.is_empty() {
                items.push(scalar(item, n)?);
            }
            rest = &rest[end..];
        }
        match rest.chars().next() {
            Some(',') => rest = &rest[1..],
            Some(']') => {}
            _ => return fail(n, "unterminated flow list"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn front(yaml: &str) -> Value {
        let text = format!("---\n{yaml}---\nbody\n");
        let (map, body) = parse(&text).unwrap();
        assert_eq!(body, "body\n");
        Value::Object(map)
    }

    fn error(yaml: &str) -> (usize, String) {
        let err = parse(&format!("---\n{yaml}---\n")).unwrap_err();
        (err.line, err.message)
    }

    #[test]
    fn frontmatter_scalars() {
        assert_eq!(
            front(
                "mode: subagent\ntemperature: 0.1\nsteps: 12\nhidden: true\nshown: FALSE\n\
                 a: ~\nb:\nc: null\nyes_is: yes\nd: a#b\n\
                 e: kept # comment removed\nurl: http://x/y\nver: 1.2.3\n"
            ),
            json!({
                "mode": "subagent", "temperature": 0.1, "steps": 12, "hidden": true,
                "shown": false, "a": null, "b": null, "c": null, "yes_is": "yes",
                "d": "a#b",
                "e": "kept", "url": "http://x/y", "ver": "1.2.3",
            })
        );
    }

    #[test]
    fn frontmatter_quoted_scalars() {
        assert_eq!(
            front("a: 'it''s'\nb: \"a\\\"b\\n\\t\\\\\\/\"\nc: \"true\" # c\n\"q k\": '1'\n"),
            json!({"a": "it's", "b": "a\"b\n\t\\/", "c": "true", "q k": "1"})
        );
    }

    #[test]
    fn frontmatter_star_is_a_string() {
        assert_eq!(
            front("a: *\nb: \"*\"\nc: '*.rs'\nd: *.env\n"),
            json!({"a": "*", "b": "*", "c": "*.rs", "d": "*.env"})
        );
    }

    #[test]
    fn frontmatter_nested_mappings_and_lists() {
        assert_eq!(
            front(
                "permission:\n  edit: deny\n  bash:\n    \"*\": ask\n    \"git *\": allow\n\
                 tools:\n  - Read\n  - \"Grep\"\nflat:\n- a\n- 2\nflow: [read, \"grep\", 3]\nempty: []\n"
            ),
            json!({
                "permission": {"edit": "deny", "bash": {"*": "ask", "git *": "allow"}},
                "tools": ["Read", "Grep"], "flat": ["a", 2], "flow": ["read", "grep", 3], "empty": [],
            })
        );
    }

    #[test]
    fn frontmatter_lists_of_mappings() {
        let yaml = "env:\n  - name: A_KEY\n    prompt: \"Key (starts with am_)\"\n    optional: true\n\
                    \x20 - name: B # c\n\n    help: >\n      one\n      two\n    required_for: x\n\
                    \x20 - plain\nfiles:\n- path: t.json\n  description: d\nmeta:\n  hermes:\n\
                    \x20   blueprint:\n      schedule: \"0 8 * * *\"\n      deep:\n        e: 5\n";
        assert_eq!(
            front(yaml),
            json!({
                "env": [
                    {"name": "A_KEY", "prompt": "Key (starts with am_)", "optional": true},
                    {"name": "B", "help": "one two\n", "required_for": "x"},
                    "plain",
                ],
                "files": [{"path": "t.json", "description": "d"}],
                "meta": {"hermes": {"blueprint": {"schedule": "0 8 * * *", "deep": {"e": 5}}}},
            })
        );
        let items = |n: usize| (0..n).map(|i| format!("  - k: {i}\n")).collect::<String>();
        assert!(parse(&format!("---\na:\n{}---\n", items(32))).is_ok());
        let (line, message) = error(&format!("a:\n{}", items(33)));
        assert_eq!(line, 35);
        assert!(message.contains("more than 32 mappings"), "{message}");
    }

    #[test]
    fn frontmatter_block_scalars() {
        let yaml = "lit: |\n  one\n    two\n\n  three\n\nstrip: |-\n  x\n  y\n\
                    fold: >\n  a\n  b\n\n  c\nfoldstrip: >-\n  a\n  b\nnext: 1\n";
        assert_eq!(
            front(yaml),
            json!({
                "lit": "one\n  two\n\nthree\n", "strip": "x\ny",
                "fold": "a b\nc\n", "foldstrip": "a b", "next": 1,
            })
        );
    }

    #[test]
    fn frontmatter_comments_blank_lines_and_body() {
        let (map, body) = parse("---\n# c\n\na: 1 # x\n---\n# Title\n---\nrest").unwrap();
        assert_eq!(Value::Object(map), json!({"a": 1}));
        assert_eq!(body, "# Title\n---\nrest");
        let (map, body) = parse("---\n---\n").unwrap();
        assert!(map.is_empty());
        assert_eq!(body, "");
    }

    #[test]
    fn frontmatter_absent_means_all_body() {
        let (map, body) = parse("# Agent\n---\na: 1\n").unwrap();
        assert!(map.is_empty());
        assert_eq!(body, "# Agent\n---\na: 1\n");
        assert_eq!(parse("").unwrap().1, "");
    }

    #[test]
    fn frontmatter_bom_and_crlf() {
        let (map, body) = parse("\u{feff}---\r\na: x\r\nb:\r\n  - y\r\n---\r\nbody\r\n").unwrap();
        assert_eq!(Value::Object(map), json!({"a": "x", "b": ["y"]}));
        assert_eq!(body, "body\r\n");
    }

    #[test]
    fn frontmatter_refusals_name_the_line() {
        let cases = [
            ("a: 1\nb: &x 2\n", 3, "anchors"),
            ("a: *x\n", 2, "aliases"),
            ("a: !!str 1\n", 2, "tags"),
            ("a: {b: c}\n", 2, "flow mappings"),
            ("<<: x\n", 2, "merge keys"),
            ("a: 1\n...\n", 3, "multiple documents"),
            ("a: 1\na: 2\n", 3, "duplicate key"),
            (
                "a:\n b:\n  c:\n   d:\n    e:\n     f: 1\n",
                7,
                "more than 5 nesting levels",
            ),
            (
                "a:\n b:\n  c:\n   d:\n    e:\n    - f: 1\n",
                7,
                "more than 5 nesting levels",
            ),
            ("a:\n\tb: 1\n", 3, "tab in indentation"),
            ("a: 1\n  b: 2\n", 3, "unexpected indentation"),
            ("just text\n", 2, "expected `key: value`"),
            ("- a\n", 2, "list item"),
            ("a:\n  - - b\n", 3, "list items must be scalars"),
            ("a:\n  - [b]\n", 3, "list items must be scalars"),
            ("a:\n  - b:\n      c: 1\n", 3, "must be scalars"),
            ("a:\n  - b:\n    - c\n", 3, "must be scalars"),
            ("a:\n  - b: [c]\n", 3, "must be scalars"),
            ("a:\n  - b: {c: d}\n", 3, "flow mappings"),
            ("a:\n  - b: &x c\n", 3, "anchors"),
            ("a:\n  - b: 1\n    b: 2\n", 4, "duplicate key"),
            ("a:\n  - b: 1\n      c: 2\n", 4, "unexpected indentation"),
            ("a: [b, [c]]\n", 2, "nested flow"),
            ("a: [b, c\n", 2, "unterminated flow list"),
            ("a: 'b\n", 2, "unterminated quoted"),
            ("a: \"\\x\"\n", 2, "unsupported escape"),
            ("a: |+\n  b\n", 2, "block scalar header"),
            ("a: \"b\" c\n", 2, "after a quoted scalar"),
        ];
        for (yaml, line, message) in cases {
            let (got_line, got) = error(yaml);
            assert_eq!(got_line, line, "{yaml:?}: {got}");
            assert!(got.contains(message), "{yaml:?}: {got}");
        }
        let err = parse("---\na: 1\n").unwrap_err();
        assert_eq!(err.to_string(), "frontmatter line 1: no closing `---`");
    }

    #[test]
    fn frontmatter_caps() {
        let big = format!("---\na: \"{}\"\n---\n", "x".repeat(64 << 10));
        assert!(parse(&big).unwrap_err().message.contains("64 KiB"));
        let huge = format!("---\na: 1\n---\n{}", "x".repeat(1 << 20));
        assert!(parse(&huge).unwrap_err().message.contains("1 MiB"));
        let fits = format!("---\na: \"{}\"\n---\n", "x".repeat(60 << 10));
        assert!(parse(&fits).is_ok());
    }

    #[test]
    fn frontmatter_permission_matches_jsonc() {
        let yaml = front(
            "permission:\n  edit: deny\n  bash:\n    \"*\": ask\n    \"git *\": allow\n    rm *: deny\n",
        );
        let jsonc = crate::parse_jsonc(
            r#"{"permission": {"edit": "deny", "bash": {"*": "ask", "git *": "allow", "rm *": "deny"}}}"#,
            std::path::Path::new("x.jsonc"),
        )
        .unwrap();
        let ruleset = |v: &Value| {
            serde_json::from_value::<crate::PermissionConfig>(v["permission"].clone())
                .unwrap()
                .0
        };
        assert_eq!(ruleset(&yaml), ruleset(&jsonc));
        assert_eq!(ruleset(&yaml).0.len(), 4);
    }
}
