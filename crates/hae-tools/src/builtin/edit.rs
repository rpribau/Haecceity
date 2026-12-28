use futures::future::BoxFuture;
use hae_protocol::{ToolDefinition, keys};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use super::FileText;
use crate::{PermissionAsk, Tool, ToolContext, ToolError, ToolOutput};

/// `edit`: exact string replacement with the OpenCode fallback cascade (Unicode-normalised,
/// trailing-whitespace-insensitive), uniqueness check, CRLF/BOM preservation,
/// disproportionate-match guard and miss hints. Permission `edit` with the diff as metadata.
pub struct EditTool;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EditArgs {
    /// The absolute path to the file to modify
    pub file_path: String,
    /// The text to replace
    #[serde(default)]
    #[schemars(transform = no_default)]
    pub old_string: String,
    /// The text to replace it with (must be different from oldString)
    #[serde(default)]
    #[schemars(transform = no_default)]
    pub new_string: String,
    /// Replace all occurrences of oldString (default false)
    #[serde(default)]
    pub replace_all: bool,
    /// Several edits to this file, applied in order, each to the result of the previous one. Use instead of oldString/newString. If one fails, none is applied.
    #[serde(default)]
    #[schemars(with = "Vec<EditItem>")]
    pub edits: Option<Vec<EditItem>>,
}

/// Optional only so that `edits` can replace them: an empty-string default would be noise to the model.
fn no_default(schema: &mut schemars::Schema) {
    schema.remove("default");
}

/// One edit of an `edits` batch: the same fields as the single form.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EditItem {
    /// The text to replace
    pub old_string: String,
    /// The text to replace it with (must be different from oldString)
    pub new_string: String,
    /// Replace all occurrences of oldString (default false)
    #[serde(default)]
    pub replace_all: bool,
}

/// Text derived from OpenCode (MIT licence): see NOTICE.md.
const DESCRIPTION: &str = "
Performs exact string replacements in files.

`newString` replaces `oldString` completely: text in `oldString` that is not also in `newString` is deleted. To ADD code, include the anchor text in BOTH `oldString` and `newString`, for example `oldString: \"}\\n\"`, `newString: \"}\\n\\nfn new() {}\\n\"`. Or use `write` with the full file.

Usage:
- Use your `read` tool on the file before editing it, so `oldString` matches the file exactly.
- When editing text from Read tool output, ensure you preserve the exact indentation (tabs/spaces) as it appears AFTER the line number prefix. The line number prefix format is: line number + colon + space (e.g., `1: `). Everything after that space is the actual file content to match. Never include any part of the line number prefix in the oldString or newString.
- ALWAYS prefer editing existing files in the codebase. NEVER write new files unless explicitly required.
- Only use emojis if the user explicitly requests it. Avoid adding emojis to files unless asked.
- The edit will FAIL if `oldString` is not found in the file with an error \"Could not find oldString in the file. It must match exactly, including whitespace, indentation, and line endings.\"
- The edit will FAIL if `oldString` is found multiple times in the file with an error \"Found multiple matches for oldString.\" that lists each match with its line number. Extend `oldString` with surrounding lines from the match you mean so it is unique.
- Use `replaceAll` for replacing and renaming strings across the file. This parameter is useful if you want to rename a variable for instance.
- Independent changes to the same file belong in one call: list them in `edits` instead of `oldString`/`newString`.
";

const NOT_FOUND: &str = "Could not find oldString in the file. It must match exactly, including whitespace, indentation, and line endings.";
const DISPROPORTIONATE: &str = "Refusing replacement because the matched span is much larger than oldString. Re-read the file and provide the full exact oldString for the intended replacement.";

impl Tool for EditTool {
    fn name(&self) -> &str {
        "edit"
    }

    fn definition(&self) -> ToolDefinition {
        super::definition::<EditArgs>("edit", DESCRIPTION)
    }

    fn execute(
        &self,
        args: serde_json::Value,
        ctx: ToolContext,
    ) -> BoxFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            let mut args: EditArgs = super::parse(args)?;
            if args.file_path.is_empty() {
                return Err(ToolError::Failed("filePath is required".into()));
            }
            let batch = args.edits.is_some();
            let edits = match args.edits.take() {
                Some(_) if !args.old_string.is_empty() || !args.new_string.is_empty() => {
                    return Err(ToolError::Failed(
                        "Use one form: either oldString/newString or edits, not both.".into(),
                    ));
                }
                Some(edits) if edits.is_empty() => {
                    return Err(ToolError::Failed(
                        "edits is empty: list at least one {oldString, newString}.".into(),
                    ));
                }
                Some(edits) => edits,
                None if args.old_string.is_empty() && args.new_string.is_empty() => {
                    return Err(ToolError::Failed(
                        "oldString and newString are required (or list several edits in edits)."
                            .into(),
                    ));
                }
                None if args.old_string == args.new_string => {
                    return Err(ToolError::Failed(
                        "No changes to apply: oldString and newString are identical.".into(),
                    ));
                }
                None => vec![EditItem {
                    old_string: args.old_string.clone(),
                    new_string: args.new_string.clone(),
                    replace_all: args.replace_all,
                }],
            };
            // The existence checks below look at the first edit: a batch may create a file too.
            args.old_string.clone_from(&edits[0].old_string);
            let path = super::resolve(&ctx, &args.file_path);
            let rel = super::relative(&ctx, &path);
            let _guard = super::lock_file(&path).await;

            if path.is_dir() {
                return Err(ToolError::Failed(format!(
                    "Path is a directory, not a file: {}",
                    path.display()
                )));
            }
            // T87-001/002: judged on what the path names now, and written through what was opened.
            let opened = match super::opened::Opened::open_for_write(&path).await {
                Err(_) if !args.old_string.is_empty() && !path.exists() => None,
                opened => Some(opened?),
            };
            let Some(opened) = opened.filter(|o| o.exists() || args.old_string.is_empty()) else {
                return Err(ToolError::Failed(format!(
                    "File {} not found{}",
                    path.display(),
                    super::did_you_mean(&ctx, &args.file_path, &path).await
                )));
            };
            super::check_external(&ctx, &opened.real, false).await?;
            let exists = opened.exists();

            let file = if exists {
                let bytes = opened
                    .read(u64::MAX)
                    .map_err(|e| super::io_error(&path, e))?;
                let raw = String::from_utf8(bytes).map_err(|_| {
                    ToolError::Failed(format!("Cannot edit non-UTF-8 file: {}", path.display()))
                })?;
                FileText::decode(&raw)
            } else {
                FileText::decode("")
            };
            // All or nothing: every edit applies to the text in memory before anything is written.
            let (mut new_text, mut replacements, mut warnings) = (file.text.clone(), 0, Vec::new());
            for (i, edit) in edits.iter().enumerate() {
                let created = i == 0 && !exists;
                let applied = match apply(&new_text, edit, created) {
                    Ok(applied) => applied,
                    Err(msg) => {
                        // T95-001: the text of a miss quotes the file, so it is a read of it, asked
                        // as `read` asks (a `.env` file, a stored key).
                        let read = PermissionAsk {
                            permission: keys::READ.into(),
                            patterns: super::opened_patterns(&ctx, &path, &opened.real),
                            always: vec!["*".into()],
                            metadata: json!({}),
                        };
                        ctx.permissions.ask_quote(read).await?;
                        return Err(ToolError::Failed(if batch {
                            format!(
                                "edits[{i}] failed, so none of the {} edits were applied and the file is unchanged.\n\n{msg}",
                                edits.len()
                            )
                        } else {
                            msg
                        }));
                    }
                };
                new_text = applied.0;
                replacements += applied.1;
                if let Some(warning) = applied.2 {
                    warnings.push(if batch {
                        format!("edits[{i}]: {warning}")
                    } else {
                        warning
                    });
                }
            }

            let patterns = super::opened_patterns(&ctx, &path, &opened.real);
            let diff = super::unified_diff(&rel, &patterns, &file.text, &new_text);
            super::ask(
                &ctx,
                keys::EDIT,
                patterns,
                vec!["*".into()],
                json!({ "filepath": path, "diff": diff }),
            )
            .await?;

            opened
                .write_async(&path, file.encode(&new_text).into_bytes())
                .await?;

            let (additions, deletions) = super::changed_lines(&file.text, &new_text);
            let mut output = if batch {
                format!("Applied {} edits successfully.", edits.len())
            } else {
                String::from("Edit applied successfully.")
            };
            for warning in warnings {
                output.push_str("\n\n");
                output.push_str(&warning);
            }
            Ok(ToolOutput {
                title: rel.clone(),
                output,
                metadata: json!({
                    "filepath": path,
                    "diff": diff,
                    "replacements": replacements,
                    "filediff": { "file": rel, "additions": additions, "deletions": deletions },
                }),
            })
        })
    }
}

/// One edit against `text`: the new text, the replacement count and the destructive-edit warning,
/// or the error text for the model. `created`: the file does not exist yet, so an empty oldString
/// writes newString as the whole file.
fn apply(
    text: &str,
    edit: &EditItem,
    created: bool,
) -> Result<(String, usize, Option<String>), String> {
    let mut old_string = edit.old_string.replace("\r\n", "\n");
    let mut new_string = edit.new_string.replace("\r\n", "\n");
    if old_string == new_string {
        return Err("No changes to apply: oldString and newString are identical.".into());
    }
    if old_string.is_empty() {
        if !created {
            return Err("oldString cannot be empty when editing an existing file. Provide the exact text to replace, or use write for an intentional full-file replacement.".into());
        }
        return Ok((new_string, 1, None));
    }
    let mut result = replace(text, &old_string, &new_string, edit.replace_all);
    // `read` output copied with its `N: ` prefixes (tuning2: 15 such edits, all missed).
    if result.is_err()
        && let Some(stripped) = strip_line_numbers(&old_string)
    {
        old_string = stripped;
        new_string = strip_line_numbers(&new_string).unwrap_or(new_string);
        result = replace(text, &old_string, &new_string, edit.replace_all);
    }
    let (new_text, count) = result?;
    Ok((
        new_text,
        count,
        destructive_warning(&old_string, &new_string),
    ))
}

type Replacer = fn(&str, &str) -> Vec<String>;

/// The V1 cascade, exact first. Each replacer yields candidate spans of `content`.
/// (`MultiOccurrenceReplacer` is omitted: with `replaceAll` handled below it equals `simple`.)
const REPLACERS: &[Replacer] = &[
    simple,
    unicode_normalized,
    line_trimmed,
    block_anchor,
    whitespace_normalized,
    indentation_flexible,
    escape_normalized,
    trimmed_boundary,
    context_aware,
];

/// Replace `old` in `content` (both LF). Returns the new text and the replacement count, or
/// the error text for the model.
fn replace(
    content: &str,
    old: &str,
    new: &str,
    replace_all: bool,
) -> Result<(String, usize), String> {
    let (mut multiple, mut refused) = (None, false);
    for replacer in REPLACERS {
        for candidate in replacer(content, old) {
            let Some(idx) = (!candidate.is_empty())
                .then(|| content.find(&candidate))
                .flatten()
            else {
                continue;
            };
            if is_disproportionate(&candidate, old) {
                refused = true;
                continue;
            }
            let new = restore_indent(content, idx, old, &candidate, new);
            if replace_all {
                let count = content.matches(candidate.as_str()).count();
                return Ok((content.replace(candidate.as_str(), &new), count));
            }
            if content.rfind(&candidate) != Some(idx) {
                multiple.get_or_insert(candidate);
                continue;
            }
            let mut out = String::with_capacity(content.len() + new.len());
            out.push_str(&content[..idx]);
            out.push_str(&new);
            out.push_str(&content[idx + candidate.len()..]);
            return Ok((out, 1));
        }
    }
    if refused {
        Err(DISPROPORTIONATE.into())
    } else if let Some(candidate) = multiple {
        Err(multiple_matches(content, &candidate))
    } else if applied_before(content, new) {
        Err(format!(
            "{NOT_FOUND}\n\nnewString is already in the file, so this edit may already be applied."
        ))
    } else if let Some(hint) = closest_block(content, old) {
        Err(format!("{NOT_FOUND}\n\n{hint}"))
    } else {
        Err(NOT_FOUND.into())
    }
}

/// The "multiple matches" error: each match numbered like `read` output with two lines of context,
/// so the next oldString can be extended in one try. replaceAll comes last: Lightning took it as
/// the way out when it came first (hard-baseline).
fn multiple_matches(content: &str, candidate: &str) -> String {
    const MAX_SHOWN: usize = 8;
    const CONTEXT: usize = 2;
    let lines: Vec<&str> = content.lines().collect();
    let starts: Vec<usize> = content.match_indices(candidate).map(|(i, _)| i).collect();
    let span = candidate.trim_end_matches('\n').matches('\n').count();
    let firsts: Vec<usize> = starts
        .iter()
        .take(MAX_SHOWN)
        .map(|&idx| content[..idx].matches('\n').count())
        .collect();
    let windows: Vec<(usize, usize)> = firsts
        .iter()
        .map(|&first| {
            let from = first.saturating_sub(CONTEXT);
            (from, (first + span + CONTEXT + 1).min(lines.len()))
        })
        .collect();
    let same = windows
        .windows(2)
        .all(|w| lines[w[0].0..w[0].1] == lines[w[1].0..w[1].1]);
    // Identical windows give nothing to extend oldString with (tuning4, `symbol`/`ascii_symbol`):
    // point at the nearest line above that differs between the matches, the same distance up in each.
    let top = firsts.iter().copied().min().unwrap_or(0);
    let distinct = (CONTEXT + 1..=top).filter(|_| same).find(|&d| {
        firsts
            .windows(2)
            .any(|f| lines[f[0] - d] != lines[f[1] - d])
    });
    let advice = match (same, distinct) {
        (false, _) => "extend oldString with 1-2 surrounding lines from the match you mean",
        (true, Some(_)) => {
            "include a line that differs between the matches, such as the first line shown for each, and every line from it down to the match"
        }
        (true, None) => "include a line that differs between the matches",
    };
    let mut out = format!(
        "Found multiple matches for oldString. It occurs {} times; {advice}, so it matches exactly once.",
        starts.len()
    );
    for (&first, &(from, to)) in firsts.iter().zip(&windows) {
        out.push_str(&format!("\n\nMatch at line {}:\n<content>", first + 1));
        if let Some(d) = distinct {
            out.push_str(&format!("\n{}: {}", first - d + 1, lines[first - d]));
            if d > CONTEXT + 1 {
                out.push_str("\n...");
            }
        }
        for (k, line) in lines[from..to].iter().enumerate() {
            out.push_str(&format!("\n{}: {line}", from + k + 1));
        }
        out.push_str("\n</content>");
    }
    if starts.len() > MAX_SHOWN {
        out.push_str(&format!("\n\n...and {} more.", starts.len() - MAX_SHOWN));
    }
    out.push_str("\n\nSet replaceAll to true only if you really mean every occurrence.");
    out
}

/// The window of the file most similar to `old`, line by line, numbered like `read` output, so
/// the model can copy the real text into oldString. `None` when nothing scores as similar.
fn closest_block(content: &str, old: &str) -> Option<String> {
    const MAX_LINES: usize = 40;
    let wanted: Vec<&str> = find_lines(old).into_iter().take(MAX_LINES).collect();
    let lines: Vec<&str> = content.lines().collect();
    let n = wanted.len().min(lines.len());
    let non_blank = wanted.iter().filter(|l| !l.trim().is_empty()).count();
    // shortcut: no hint past this many line comparisons, so a huge file cannot stall the edit.
    if n == 0 || non_blank == 0 || lines.len() * n > 200_000 {
        return None;
    }
    let mut best: Option<(f64, usize)> = None;
    for i in 0..=lines.len() - n {
        let score = wanted
            .iter()
            .zip(&lines[i..i + n])
            .filter(|(w, _)| !w.trim().is_empty())
            .map(|(w, l)| similarity(w.trim(), l.trim()))
            .sum::<f64>()
            / non_blank as f64;
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, i));
        }
    }
    let (_, i) = best.filter(|(score, _)| *score >= 0.6)?;
    let numbered: Vec<String> = (i..i + n)
        .map(|k| format!("{}: {}", k + 1, lines[k]))
        .collect();
    Some(format!(
        "The file changed since you read it (or oldString is not exact). Lines {}-{} now read:\n<content>\n{}\n</content>\nCopy oldString from these lines exactly, without the line-number prefixes.",
        i + 1,
        i + n,
        numbered.join("\n")
    ))
}

/// Warning when an applied edit removes a declared name that `new` no longer contains as a whole
/// word while `new` declares a different one: a function, class or type replaced by another
/// (T9-001, T11-002). Decided by the name, not by line similarity, so an extended line or a body
/// fix that keeps its declaration never warns, and `new` declaring nothing (a deletion) never does.
/// The warning quotes the line that declared the lost name.
fn destructive_warning(old: &str, new: &str) -> Option<String> {
    if !new.lines().any(|line| declared_name(line).is_some()) {
        return None;
    }
    let lost = old.lines().find_map(|line| {
        let name = declared_name(line)?;
        (!contains_word(new, &name)).then(|| line.trim())
    })?;
    Some(format!(
        "This removed `{lost}`. If you meant to add code, undo it: call edit with oldString = the newString you just sent, and newString = your original oldString followed by the new code."
    ))
}

/// Keywords that open a declaration; the declared name is the word after them.
const DECLARATIONS: &[&str] = &["fn", "def", "func", "class", "struct", "enum", "type"];
/// Words that may precede a declaration keyword (`pub fn`, `async def`, `export class`).
const MODIFIERS: &[&str] = &[
    "pub",
    "public",
    "private",
    "protected",
    "internal",
    "export",
    "static",
    "async",
    "const",
    "unsafe",
    "extern",
    "inline",
    "final",
    "abstract",
    "sealed",
    "partial",
    "virtual",
    "override",
];
/// Words that start a statement, so `return f(x)` or `new T(x)` declares nothing.
const STATEMENTS: &[&str] = &[
    "if", "elif", "while", "for", "switch", "catch", "return", "else", "new", "throw", "await",
    "yield", "case", "assert", "delete", "do", "sizeof", "not", "and", "or", "in", "is", "lambda",
];

/// The name a line declares: the word after a declaration keyword (`fn mean`, `class Square:`,
/// `enum class Color {`, Go's `func (s *Stack) Push(`), the macro of a `#ifndef` guard, or the word
/// before the first `(` of a C-style signature (`size_t count_words(…)`, `bool operator==(…)`).
/// `None` for anything else, so a call, an assignment or a comment is never a declaration.
/// shortcut: no parser, so a C++ variable `T v(args);` reads as a declaration named `v`; upgrade
/// to a real grammar if that misfires.
fn declared_name(line: &str) -> Option<String> {
    let line = line.trim();
    if let Some(guard) = line.strip_prefix("#ifndef") {
        return guard
            .split_whitespace()
            .next()
            .filter(|g| is_ident(g))
            .map(str::to_string);
    }
    if line.starts_with(['#', '/', '*']) {
        return None;
    }
    keyword_name(line).or_else(|| signature_name(line))
}

fn keyword_name(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let k = words.iter().position(|w| DECLARATIONS.contains(w))?;
    if !words[..k].iter().all(|w| is_modifier(w)) {
        return None;
    }
    let joined = words[k + 1..].join(" ");
    let mut rest = joined.as_str();
    if rest.starts_with('(') {
        // Go method receiver: `func (s *Stack) Push(…)` names `Push`.
        rest = rest.split_once(')')?.1;
    }
    rest = rest.trim_start();
    for keyword in ["class ", "struct "] {
        if let Some(after) = rest.strip_prefix(keyword) {
            rest = after.trim_start();
        }
    }
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    // `struct Matrix m = …` is a local variable, not a declaration: a name opens a declaration
    // only when a delimiter, the end of the line, or Go's `struct`/`interface` follows it.
    let after = after.trim_start();
    let opens = after.is_empty()
        || after.starts_with(['(', '<', '{', '[', ':', ';', '='])
        || after.starts_with("struct")
        || after.starts_with("interface");
    (is_ident(name) && opens).then(|| name.to_string())
}

fn signature_name(line: &str) -> Option<String> {
    let (head, _) = line.split_once('(')?;
    if head.contains(['"', '\'']) {
        return None;
    }
    let words: Vec<&str> = head.split_whitespace().collect();
    let [.., prev, name] = words.as_slice() else {
        return None;
    };
    let name = name.trim_start_matches(['*', '&']);
    // The name needs a type or modifier before it: `fn(x)` and `x = f(y)` are calls.
    let typed = prev.chars().any(|c| c.is_alphanumeric() || c == '_')
        && prev
            .ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '*' | '&' | '>' | ']'));
    let named = name.split("::").all(is_ident)
        || name
            .rsplit("::")
            .next()
            .is_some_and(|base| base.starts_with("operator"));
    (typed && named && !STATEMENTS.contains(prev) && !STATEMENTS.contains(&name))
        .then(|| name.to_string())
}

fn is_ident(word: &str) -> bool {
    word.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && word.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn is_modifier(word: &str) -> bool {
    MODIFIERS.contains(&word) || word.starts_with("pub(")
}

/// Whether `word` occurs in `text` with no identifier character on either side.
fn contains_word(text: &str, word: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word)
        .any(|(at, _)| !text[..at].ends_with(ident) && !text[at + word.len()..].starts_with(ident))
}

/// `s` without the `N: ` prefixes of `read` output, when every non-blank line carries one
/// (a blank file line reads `N: `, often trimmed to `N:`). `None` otherwise.
fn strip_line_numbers(s: &str) -> Option<String> {
    fn strip(line: &str) -> Option<&str> {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        if rest.len() == line.len() {
            return None;
        }
        let rest = rest.strip_prefix(':')?;
        Some(rest.strip_prefix(' ').unwrap_or(rest))
    }
    let mut any = false;
    let lines: Option<Vec<&str>> = s
        .split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                return Some(line);
            }
            any = true;
            strip(line)
        })
        .collect();
    lines.filter(|_| any).map(|l| l.join("\n"))
}

/// Whether `new` sits in `content` as whole lines (or as a multi-line span), which an earlier edit
/// would leave behind. A word inside a longer line is no evidence that the edit ran.
fn applied_before(content: &str, new: &str) -> bool {
    if new.contains('\n') {
        content.contains(new)
    } else {
        content.lines().any(|line| line == new)
    }
}

/// Safety net against a fuzzy match swallowing far more than `old`.
fn is_disproportionate(matched: &str, old: &str) -> bool {
    let (matched_lines, old_lines) = (matched.split('\n').count(), old.split('\n').count());
    if matched_lines >= (old_lines + 3).max(2 * old_lines) {
        return true;
    }
    let (matched_len, old_len) = (matched.trim().len(), old.trim().len());
    matched_lines > 1 && matched_len > (old_len + 500).max(4 * old_len)
}

/// A fuzzy match widens to whole lines, so it carries the file's indentation, which `old` may have
/// left out or changed. The first line of `new` moves to the block's indentation. If `old` is
/// dedented relative to the block (its body is no deeper than the block), every line of `new`
/// shifts by the same columns, so lines shallower than its first line keep their depth (clamped at
/// column 0). Otherwise `old` is in the file's columns and the other lines of `new` keep their
/// columns, deliberate dedents included. Either way the indentation is written in the block's unit
/// (tabs or spaces), so spaces written into a tab-indented block do not mix with its tabs.
fn restore_indent(content: &str, idx: usize, old: &str, matched: &str, new: &str) -> String {
    let block = leading_ws(matched);
    let at_line_start = idx == 0 || content.as_bytes()[idx - 1] == b'\n';
    if matched == old || !at_line_start || block.is_empty() {
        return new.to_string();
    }
    let body = old.split('\n').skip(1).find(|l| !l.trim().is_empty());
    let relative = body.is_some_and(|l| width(leading_ws(l)) <= width(block));
    let anchor = new
        .split('\n')
        .find(|l| !l.trim().is_empty())
        .map_or(0, |l| width(leading_ws(l)));
    let shift = width(block) as isize - anchor as isize;
    let tabs = block.contains('\t');
    let mut first = true;
    new.split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                return line.to_string();
            }
            let is_first = std::mem::replace(&mut first, false);
            let col = match (relative, is_first) {
                (true, _) => (width(leading_ws(line)) as isize + shift).max(0) as usize,
                (false, true) => width(block),
                (false, false) => width(leading_ws(line)),
            };
            format!(
                "{}{}",
                indent(col, tabs),
                line.trim_start_matches([' ', '\t'])
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn leading_ws(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Columns of a whitespace run, a tab counting as four (so tabs and spaces compare by depth).
fn width(ws: &str) -> usize {
    ws.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// Whitespace `col` columns deep in the file's unit: tabs (four columns each) or spaces.
fn indent(col: usize, tabs: bool) -> String {
    if tabs {
        format!("{}{}", "\t".repeat(col / 4), " ".repeat(col % 4))
    } else {
        " ".repeat(col)
    }
}

fn simple(_content: &str, find: &str) -> Vec<String> {
    vec![find.to_string()]
}

/// Typographic quotes, dashes and unusual spaces → ASCII (always one char for one char).
fn normalize_char(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
        c => c,
    }
}

fn normalize(s: &str) -> String {
    s.chars().map(normalize_char).collect()
}

/// Exact match after Unicode normalisation of both sides, mapped back to original text.
fn unicode_normalized(content: &str, find: &str) -> Vec<String> {
    let (norm_content, norm_find) = (normalize(content), normalize(find));
    let chars: Vec<usize> = content.char_indices().map(|(i, _)| i).collect();
    let find_chars = norm_find.chars().count();
    norm_content
        .match_indices(&norm_find)
        .map(|(byte, _)| {
            let start = norm_content[..byte].chars().count();
            let end = chars
                .get(start + find_chars)
                .copied()
                .unwrap_or(content.len());
            content[chars[start]..end].to_string()
        })
        .collect()
}

/// `find` split into lines, without the empty piece after a trailing newline.
fn find_lines(find: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = find.split('\n').collect();
    if lines.len() > 1 && lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

/// Lines of `content` and a way to cut the original span of lines `i..=j`.
struct Lines<'a> {
    content: &'a str,
    lines: Vec<&'a str>,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn new(content: &'a str) -> Self {
        let lines: Vec<&str> = content.split('\n').collect();
        let mut starts = Vec::with_capacity(lines.len());
        let mut at = 0;
        for line in &lines {
            starts.push(at);
            at += line.len() + 1;
        }
        Self {
            content,
            lines,
            starts,
        }
    }

    fn block(&self, i: usize, j: usize) -> String {
        self.content[self.starts[i]..self.starts[j] + self.lines[j].len()].to_string()
    }

    /// Every window of `n` lines as `(first index, lines)`.
    fn windows(&self, n: usize) -> impl Iterator<Item = (usize, &[&'a str])> {
        self.lines.windows(n.max(1)).enumerate()
    }
}

/// Line-by-line match ignoring leading/trailing whitespace (and Unicode punctuation variants).
fn line_trimmed(content: &str, find: &str) -> Vec<String> {
    let lines = Lines::new(content);
    let wanted: Vec<String> = find_lines(find)
        .iter()
        .map(|l| normalize(l.trim()))
        .collect();
    lines
        .windows(wanted.len())
        .filter(|(_, block)| {
            block
                .iter()
                .zip(&wanted)
                .all(|(line, want)| normalize(line.trim()) == *want)
        })
        .map(|(i, _)| lines.block(i, i + wanted.len() - 1))
        .collect()
}

/// First/last lines as anchors, middle lines scored by Levenshtein similarity.
fn block_anchor(content: &str, find: &str) -> Vec<String> {
    let wanted = find_lines(find);
    let n = wanted.len();
    if n < 3 {
        return Vec::new();
    }
    let lines = Lines::new(content);
    let (first, last) = (wanted[0].trim(), wanted[n - 1].trim());
    let tolerance = (n / 4).max(1);
    let mut best: Option<(f64, usize, usize)> = None;
    for i in 0..lines.lines.len() {
        if lines.lines[i].trim() != first {
            continue;
        }
        let Some(j) = (i + 2..lines.lines.len()).find(|&j| lines.lines[j].trim() == last) else {
            continue;
        };
        if (j - i + 1).abs_diff(n) > tolerance {
            continue;
        }
        let middle = &lines.lines[i + 1..j];
        let pairs = middle.len().min(n - 2);
        let score = if pairs == 0 {
            1.0
        } else {
            (0..pairs)
                .map(|k| similarity(middle[k].trim(), wanted[k + 1].trim()))
                .sum::<f64>()
                / pairs as f64
        };
        if score >= 0.65 && best.is_none_or(|(s, _, _)| score > s) {
            best = Some((score, i, j));
        }
    }
    best.map(|(_, i, j)| lines.block(i, j))
        .into_iter()
        .collect()
}

/// `1 - levenshtein / max_len`; long lines only compare for equality to bound the work.
fn similarity(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    if longest > 500 {
        return f64::from(u8::from(a == b));
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (row[j + 1] + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ca != cb));
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    1.0 - row[b.len()] as f64 / longest as f64
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Runs of whitespace compare equal (single line: also inside a longer line).
fn whitespace_normalized(content: &str, find: &str) -> Vec<String> {
    let target = collapse_whitespace(find);
    if target.is_empty() {
        return Vec::new();
    }
    let lines = Lines::new(content);
    let wanted = find_lines(find);
    if wanted.len() > 1 {
        return lines
            .windows(wanted.len())
            .filter(|(_, block)| collapse_whitespace(&block.join("\n")) == target)
            .map(|(i, _)| lines.block(i, i + wanted.len() - 1))
            .collect();
    }
    let tokens: Vec<&str> = find.split_whitespace().collect();
    lines
        .lines
        .iter()
        .filter_map(|line| {
            if collapse_whitespace(line) == target {
                Some((*line).to_string())
            } else {
                match_tokens(line, &tokens).map(|(a, b)| line[a..b].to_string())
            }
        })
        .collect()
}

/// Byte span in `line` of `tokens` separated by at least one whitespace char each.
fn match_tokens(line: &str, tokens: &[&str]) -> Option<(usize, usize)> {
    let (first, rest) = tokens.split_first()?;
    'starts: for (start, _) in line.match_indices(first) {
        let mut at = start + first.len();
        for token in rest {
            let tail = &line[at..];
            let trimmed = tail.trim_start();
            if trimmed.len() == tail.len() || !trimmed.starts_with(token) {
                continue 'starts;
            }
            at = line.len() - trimmed.len() + token.len();
        }
        return Some((start, at));
    }
    None
}

/// Blocks equal after removing the common leading indentation of each side.
fn indentation_flexible(content: &str, find: &str) -> Vec<String> {
    fn dedent(lines: &[&str]) -> String {
        let indent = |l: &&str| l.chars().take_while(|c| c.is_whitespace()).count();
        let min = lines
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(indent)
            .min()
            .unwrap_or(0);
        lines
            .iter()
            .map(|l| {
                if l.trim().is_empty() {
                    String::new()
                } else {
                    l.chars().skip(min).collect()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    let wanted = find_lines(find);
    let target = dedent(&wanted);
    let lines = Lines::new(content);
    lines
        .windows(wanted.len())
        .filter(|(_, block)| dedent(block) == target)
        .map(|(i, _)| lines.block(i, i + wanted.len() - 1))
        .collect()
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(c @ ('\'' | '"' | '`' | '\\' | '$')) => out.push(c),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `find` written with literal escape sequences (`\n`, `\"`...).
fn escape_normalized(content: &str, find: &str) -> Vec<String> {
    let target = unescape(find);
    let mut out = Vec::new();
    if content.contains(&target) {
        out.push(target.clone());
    }
    let lines = Lines::new(content);
    let n = find_lines(&target).len();
    out.extend(
        lines
            .windows(n)
            .filter(|(_, block)| unescape(&block.join("\n")) == target)
            .map(|(i, _)| lines.block(i, i + n - 1)),
    );
    out
}

/// `find` with surrounding blank lines or spaces removed.
fn trimmed_boundary(content: &str, find: &str) -> Vec<String> {
    let target = find.trim();
    if target == find {
        return Vec::new();
    }
    let mut out = Vec::new();
    if content.contains(target) {
        out.push(target.to_string());
    }
    let lines = Lines::new(content);
    let n = find_lines(find).len();
    out.extend(
        lines
            .windows(n)
            .filter(|(_, block)| block.join("\n").trim() == target)
            .map(|(i, _)| lines.block(i, i + n - 1)),
    );
    out
}

/// Same line count, first/last lines as anchors, at least half the non-empty middle lines equal.
fn context_aware(content: &str, find: &str) -> Vec<String> {
    let wanted = find_lines(find);
    let n = wanted.len();
    if n < 3 {
        return Vec::new();
    }
    let lines = Lines::new(content);
    let (first, last) = (wanted[0].trim(), wanted[n - 1].trim());
    let middle = &wanted[1..n - 1];
    lines
        .windows(n)
        .find(|(_, block)| {
            if block[0].trim() != first || block[n - 1].trim() != last {
                return false;
            }
            let non_empty = middle.iter().filter(|l| !l.trim().is_empty()).count();
            let equal = middle
                .iter()
                .zip(&block[1..n - 1])
                .filter(|(w, l)| !w.trim().is_empty() && w.trim() == l.trim())
                .count();
            non_empty == 0 || equal * 2 >= non_empty
        })
        .map(|(i, _)| lines.block(i, i + n - 1))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disproportionate_guard() {
        assert!(is_disproportionate("a\nb\nc\nd", "a"));
        assert!(!is_disproportionate("a\nb", "a\nb"));
        let long = format!("x\n{}", "y".repeat(600));
        assert!(is_disproportionate(&long, "x\ny"));
    }

    #[test]
    fn declared_name_by_language() {
        for (line, name) in [
            ("pub fn mean(xs: &[f64]) -> Option<f64> {", Some("mean")),
            ("    def area(self):", Some("area")),
            ("class Square(Shape):", Some("Square")),
            ("pub(crate) struct Matrix<T> {", Some("Matrix")),
            ("enum class Color {", Some("Color")),
            ("type Stack struct {", Some("Stack")),
            ("func (s *Stack) Push(x int) {", Some("Push")),
            ("public static int Count(string s)", Some("Count")),
            ("#ifndef STRUTIL_H", Some("STRUTIL_H")),
            ("size_t count_words(const char *s);", Some("count_words")),
            ("char *make_name(void) {", Some("make_name")),
            ("struct Matrix *new_matrix(int n)", Some("new_matrix")),
            (
                "bool operator==(const Matrix& other) const;",
                Some("operator=="),
            ),
            (
                "Matrix Matrix::transpose() const {",
                Some("Matrix::transpose"),
            ),
            ("struct Matrix m = make();", None),
            ("return mean(xs);", None),
            ("x = mean(xs);", None),
            ("} else if (ready) {", None),
            ("total = total + mean(xs);", None),
            ("std::cout << foo(x);", None),
            ("// mean(xs) is the average", None),
            ("#include <stdio.h>", None),
            ("from shapes import Circle, Square", None),
            ("    return sum / n;", None),
        ] {
            assert_eq!(declared_name(line).as_deref(), name, "{line}");
        }
    }

    #[test]
    fn cascade_fallbacks() {
        let indented = "fn a() {\n        let x = 1;\n        let y = 2;\n}\n";
        let (out, _) = replace(indented, "    let x = 1;\n    let y = 2;", "z", false).unwrap();
        assert_eq!(out, "fn a() {\n        z\n}\n");
        let (out, _) = replace("a  b c\n", "a b  c", "d", false).unwrap();
        assert_eq!(out, "d\n");
        let (out, _) = replace("say(\"hi\")\n", "say(\\\"hi\\\")", "ok", false).unwrap();
        assert_eq!(out, "ok\n");
        let block = "start\n  one\n  two\nend\n";
        let (out, _) = replace(block, "start\n  one\n  tw0\nend", "x", false).unwrap();
        assert_eq!(out, "x\n");
    }
}
