//! The code tokenizer (§3.11): plain words like tantivy's default tokenizer (split on what is not alphanumeric,
//! lower-cased, tokens over 40 bytes dropped), plus code identifiers indexed whole and by part.
//! `Semaphore::acquire_many` → `semaphore::acquire_many`, `semaphore`, `acquire`, `many`; `acquireMany` →
//! `acquiremany`, `acquire`, `many`; `acquire_many` → `acquire_many`, `acquire`, `many`.
//!
//! A compound sits at its first part's position with `position_length` = its part count, so a phrase over the parts
//! (`"acquire many"`) still matches; the query builder uses only tokens of length 1 for phrases.

use tantivy::tokenizer::{Token, TokenStream, Tokenizer};

/// The name the schema's text fields use.
pub const NAME: &str = "sentinel_code";

/// Tokens longer than this (bytes) are dropped, as tantivy's default `RemoveLongFilter(40)` does.
const MAX_TOKEN: usize = 40;

#[derive(Clone, Default)]
pub struct CodeTokenizer;

pub struct CodeTokenStream {
    tokens: Vec<Token>,
    next: usize,
}

impl Tokenizer for CodeTokenizer {
    type TokenStream<'a> = CodeTokenStream;
    fn token_stream<'a>(&'a mut self, text: &'a str) -> CodeTokenStream {
        CodeTokenStream {
            tokens: tokens(text),
            next: 0,
        }
    }
}

impl TokenStream for CodeTokenStream {
    fn advance(&mut self) -> bool {
        self.next += 1;
        self.next <= self.tokens.len()
    }
    fn token(&self) -> &Token {
        &self.tokens[self.next - 1]
    }
    fn token_mut(&mut self) -> &mut Token {
        &mut self.tokens[self.next - 1]
    }
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The analyzer's whole output for `text` (used for indexing and for building queries, so both agree).
pub fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let b = text.as_bytes();
    let mut i = 0;
    while i < text.len() {
        let c = text[i..].chars().next().unwrap_or(' ');
        if !word_char(c) {
            i += c.len_utf8();
            continue;
        }
        // A compound: word runs joined by `::` or `.` with a word character on both sides.
        let start = i;
        let mut end = i;
        loop {
            while end < text.len() {
                let c = text[end..].chars().next().unwrap_or(' ');
                if !word_char(c) {
                    break;
                }
                end += c.len_utf8();
            }
            let sep = if b.get(end) == Some(&b':') && b.get(end + 1) == Some(&b':') {
                2
            } else if b.get(end) == Some(&b'.') {
                1
            } else {
                0
            };
            let after = text.get(end + sep..).and_then(|s| s.chars().next());
            if sep > 0 && after.is_some_and(word_char) {
                end += sep;
            } else {
                break;
            }
        }
        i = end;
        let whole = &text[start..end];
        let parts = parts(whole);
        if parts.is_empty() {
            continue;
        }
        if parts.len() > 1 {
            push(&mut out, whole, start, end, pos, parts.len());
        }
        for (k, (from, to)) in parts.iter().enumerate() {
            push(
                &mut out,
                &whole[*from..*to],
                start + from,
                start + to,
                pos + k,
                1,
            );
        }
        pos += parts.len();
    }
    out
}

fn push(out: &mut Vec<Token>, text: &str, from: usize, to: usize, position: usize, len: usize) {
    let text = text.to_lowercase();
    if text.len() > MAX_TOKEN {
        return;
    }
    out.push(Token {
        offset_from: from,
        offset_to: to,
        position,
        text,
        position_length: len,
    });
}

/// Byte ranges of the parts of one compound: split on `::`, `.`, `_`, then on camelCase boundaries
/// (`HTTPServer` → `HTTP`, `Server`; a digit stays with the letters before it).
fn parts(whole: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let chars: Vec<(usize, char)> = whole.char_indices().collect();
    let mut start: Option<usize> = None;
    for (k, &(at, c)) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if let Some(s) = start.take() {
                out.push((s, at));
            }
            continue;
        }
        if let Some(s) = start {
            let prev = chars[k - 1].1;
            let next = chars.get(k + 1).map(|x| x.1);
            let boundary = c.is_uppercase()
                && (prev.is_lowercase()
                    || prev.is_ascii_digit()
                    || (prev.is_uppercase() && next.is_some_and(char::is_lowercase)));
            if boundary && at > s {
                out.push((s, at));
                start = Some(at);
            }
        } else {
            start = Some(at);
        }
    }
    if let Some(s) = start {
        out.push((s, whole.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(s: &str) -> Vec<String> {
        tokens(s).into_iter().map(|t| t.text).collect()
    }

    #[test]
    fn plain_words_like_the_default() {
        assert_eq!(
            texts("Hello, happy tax payer!"),
            ["hello", "happy", "tax", "payer"]
        );
        let p: Vec<usize> = tokens("a b c").iter().map(|t| t.position).collect();
        assert_eq!(p, [0, 1, 2]);
    }

    #[test]
    fn stream_matches_tokens() {
        let mut t = CodeTokenizer;
        let mut s = t.token_stream("fooBar baz");
        let mut seen = Vec::new();
        while s.advance() {
            seen.push(s.token().text.clone());
        }
        assert_eq!(seen, ["foobar", "foo", "bar", "baz"]);
    }
}
