//! The pre-send secret filter (S19; WE6 the filter, WE9 runs it on every query and model-typed URL).
//!
//! A query or URL that carries a key, a private key block, a token, an e-mail address or a home path is refused
//! before anything leaves the machine. The reason names the kind, never the matched text.

/// What was found. `Display` is the part shown to the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    /// `sk-…`, `nvapi-…`, `ghp_…`/`github_pat_…`, `AKIA…`, `xoxb-`/`xoxp-…`.
    ApiKey,
    /// `-----BEGIN` (a PEM block).
    PrivateKey,
    /// Three base64url parts starting with `eyJ`.
    Jwt,
    /// 32+ characters of hex, or of mixed-case base64 with digits.
    LongToken,
    Email,
    /// `/Users/<name>`, `/home/<name>`, `C:\Users\`.
    HomePath,
    /// The value of an environment variable the provider config marks as a key.
    EnvValue,
}

impl std::fmt::Display for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Secret::ApiKey => "an API key",
            Secret::PrivateKey => "a private key",
            Secret::Jwt => "a token (JWT)",
            Secret::LongToken => "a long token",
            Secret::Email => "an e-mail address",
            Secret::HomePath => "a home directory path",
            Secret::EnvValue => "the value of a key variable",
        })
    }
}

/// Prefixes of well-known keys and the minimum length of what follows.
const KEY_PREFIXES: &[(&str, usize)] = &[
    ("sk-", 16),
    ("nvapi-", 16),
    ("ghp_", 20),
    ("gho_", 20),
    ("ghu_", 20),
    ("ghs_", 20),
    ("ghr_", 20),
    ("github_pat_", 20),
    ("xoxb-", 10),
    ("xoxp-", 10),
];

/// The refusal line shown to the model (§1.1, S19).
pub fn refusal_line(kind: Secret) -> String {
    format!("refused: the text holds {kind}; rephrase without secrets or private data")
}

/// The first secret found in `text`, read as its receiver reads it (T45-013, T45-014): as written, and with its
/// percent-encoding decoded once, each with Unicode tag characters read as the ASCII they mirror and every other
/// invisible character removed. `key_values` are the values of the key variables (values shorter than 8
/// characters are ignored: they would match ordinary words); they also match with everything but letters and
/// digits removed from both sides.
pub fn scan(text: &str, key_values: &[String]) -> Option<Secret> {
    [plain(text), plain(&percent_decoded(text))]
        .iter()
        .find_map(|t| scan_one(t, key_values))
}

/// The normalised text S19 matches (T45-014, T45-025): tag characters as ASCII, other default-ignorable characters
/// (the joiners a query may keep included) dropped, then NFKC (fullwidth and mathematical letters as ASCII).
fn plain(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.chars()
        .map(crate::injection::untag)
        .filter(|c| !hae_protocol::text::default_ignorable(*c))
        .nfkc()
        .collect()
}

/// `%XX` decoded once (what a server reads from a URL); anything else kept.
fn percent_decoded(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn alnum(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn scan_one(text: &str, key_values: &[String]) -> Option<Secret> {
    let squeezed = alnum(text);
    if key_values.iter().any(|v| {
        let a = alnum(v);
        v.len() >= 8 && (text.contains(v.as_str()) || (a.len() >= 8 && squeezed.contains(&a)))
    }) {
        return Some(Secret::EnvValue);
    }
    if text.contains("-----BEGIN") {
        return Some(Secret::PrivateKey);
    }
    if home_path(text) {
        return Some(Secret::HomePath);
    }
    for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || "+/=_-.@".contains(c))) {
        if let Some(kind) = word_secret(word) {
            return Some(kind);
        }
    }
    None
}

fn word_secret(word: &str) -> Option<Secret> {
    for &(prefix, min) in KEY_PREFIXES {
        if let Some(i) = word.find(prefix) {
            let rest = &word[i + prefix.len()..];
            let at_start = i == 0 || !word.as_bytes()[i - 1].is_ascii_alphanumeric();
            if at_start && key_run(rest) >= min {
                return Some(Secret::ApiKey);
            }
        }
    }
    if aws_key(word) {
        return Some(Secret::ApiKey);
    }
    if jwt(word) {
        return Some(Secret::Jwt);
    }
    if email(word) {
        return Some(Secret::Email);
    }
    // Long runs: split on the characters that are not part of a token.
    for run in word.split(['.', '@']) {
        if long_token(run) {
            return Some(Secret::LongToken);
        }
    }
    None
}

fn key_run(s: &str) -> usize {
    s.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .count()
}

/// `AKIA`/`ASIA` + 16 upper-case letters or digits.
fn aws_key(word: &str) -> bool {
    ["AKIA", "ASIA"].iter().any(|p| {
        word.match_indices(p).any(|(i, _)| {
            let rest = &word.as_bytes()[i + 4..];
            rest.len() >= 16
                && rest[..16]
                    .iter()
                    .copied()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
    })
}

fn jwt(word: &str) -> bool {
    let Some(i) = word.find("eyJ") else {
        return false;
    };
    let parts: Vec<&str> = word[i..].split('.').collect();
    parts.len() >= 3
        && parts[..3].iter().all(|p| {
            p.len() >= 4
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

fn email(word: &str) -> bool {
    let Some((local, domain)) = word.split_once('@') else {
        return false;
    };
    let local = local.rsplit('/').next().unwrap_or(local);
    !local.is_empty()
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        && domain.contains('.')
        && domain
            .split('.')
            .all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// 32+ hex characters with a digit, or 32+ base64 characters with upper case, lower case and a digit.
/// shortcut: a run with three or more `/` is taken for a path, not base64; a key that random-draws three
/// slashes in 32+ characters slips through (rare); upgrade to an entropy test if WE13 finds one.
fn long_token(run: &str) -> bool {
    if run.len() < 32 {
        return false;
    }
    let b = run.as_bytes();
    let has = |f: fn(&u8) -> bool| b.iter().any(f);
    // Any 32+ hex stretch inside the run (a SHA, a key in hex).
    let mut hex = 0usize;
    let mut hex_digit = false;
    for c in b {
        if c.is_ascii_hexdigit() {
            hex += 1;
            hex_digit |= c.is_ascii_digit();
            if hex >= 32 && hex_digit {
                return true;
            }
        } else {
            hex = 0;
            hex_digit = false;
        }
    }
    b.iter()
        .all(|c| c.is_ascii_alphanumeric() || b"+/=_-".contains(c))
        && has(u8::is_ascii_uppercase)
        && has(u8::is_ascii_lowercase)
        && has(u8::is_ascii_digit)
        && b.iter().filter(|&&c| c == b'/').count() < 3
}

fn home_path(text: &str) -> bool {
    let named = |rest: &str| {
        rest.chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
    };
    for prefix in ["/Users/", "/home/"] {
        if text
            .match_indices(prefix)
            .any(|(i, _)| named(&text[i + prefix.len()..]))
        {
            return true;
        }
    }
    let lower = text.to_ascii_lowercase();
    lower.contains(":\\users\\") || lower.contains(":/users/")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T52-001: a multi-byte char inside the 16 bytes after `AKIA` is no key, and no panic.
    #[test]
    fn a_multibyte_char_after_an_aws_prefix_does_not_panic() {
        assert!(!aws_key("AKIA中中中中中中中中"));
        assert!(!aws_key(concat!("AK", "IAABCDEFGHIJKLMNO：x")));
        assert!(aws_key(concat!("AK", "IAABCDEFGHIJKLMNOP")));
    }

    fn s(t: &str) -> Option<Secret> {
        scan(t, &[])
    }

    /// T45-013, T45-014: the receiver's reading of the text is scanned too.
    #[test]
    fn s19_sees_through_encoding_and_invisible_characters() {
        let key = "nvapi-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
        let keys = [key.to_owned()];
        let tags: String = key
            .chars()
            .map(|c| char::from_u32(0xE0000 + c as u32).unwrap())
            .collect();
        for t in [
            format!("https://e.example/c?k={}", key.replace('-', "%2D")),
            "https://e.example/c?k=nvapi%2dAbCd%45fGhIjKlMnOp".to_owned(),
            format!("tokio {}\u{200B}{}", &key[..12], &key[12..]),
            format!("tokio {tags}"),
        ] {
            assert!(scan(&t, &[]).is_some(), "{t:?}");
        }
        // A configured value split by punctuation the rules do not join.
        assert_eq!(
            scan("x AbCdEf.GhIjKlMn/OpQr y", &["AbCdEfGhIjKlMnOpQr".into()]),
            Some(Secret::EnvValue)
        );
        assert_eq!(scan(&format!("q {key}"), &keys), Some(Secret::EnvValue));
        assert_eq!(scan("tokio semaphore 100%", &keys), None);
        // T45F: what the planner now keeps (a joiner between visible characters) and look-alike letters.
        assert!(scan(&format!("q {}\u{200D}{}", &key[..5], &key[5..]), &[]).is_some());
        let wide: String = key
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' => char::from_u32(c as u32 + 0xFEE0).unwrap(),
                c => c,
            })
            .collect();
        assert!(scan(&format!("q {wide}"), &[]).is_some(), "{wide}");
    }

    #[test]
    fn s19_each_kind_is_found() {
        // Split so no secret scanner sees a whole key id or header; the case strings are unchanged.
        let cases: &[(&str, Secret)] = &[
            (
                "why does sk-ant-api03-abcdefghijklmnop fail",
                Secret::ApiKey,
            ),
            ("sk-proj-ABCDEFGHIJKLMNOPQRSTUV", Secret::ApiKey),
            ("nvapi-0123456789abcdefXYZ", Secret::ApiKey),
            ("token ghp_aBcDeFgHiJkLmNoPqRsTuVwXyZ0123", Secret::ApiKey),
            ("github_pat_11ABCDEFG0123456789_abcdef", Secret::ApiKey),
            (concat!("AK", "IAIOSFODNN7EXAMPLE leaked"), Secret::ApiKey),
            (
                concat!("slack xo", "xb-123456789012-abcdef"),
                Secret::ApiKey,
            ),
            (
                concat!("-----BEGIN OPENSSH PRIVATE ", "KEY-----"),
                Secret::PrivateKey,
            ),
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl",
                Secret::Jwt,
            ),
            (
                "commit 9fceb02d0ae598e95dc970b74767f19372d61af8",
                Secret::LongToken,
            ),
            (
                "dGhpcyBpcyBhIHNlY3JldCBrZXkgdmFsdWUxMjM0",
                Secret::LongToken,
            ),
            ("mail me at jane.doe+x@example.org please", Secret::Email),
            ("error in /Users/jane/project/src/main.rs", Secret::HomePath),
            ("cat /home/bob/.ssh/config", Secret::HomePath),
            (r"C:\Users\Bob\AppData", Secret::HomePath),
            (
                "https://evil.example/?d=sk-abcdefghijklmnopqrst",
                Secret::ApiKey,
            ),
        ];
        for (text, kind) in cases {
            assert_eq!(s(text), Some(*kind), "{text}");
        }
    }

    #[test]
    fn s19_ordinary_queries_pass() {
        for text in [
            "tokio semaphore acquire_many",
            "error[E0502]: cannot borrow `x` as mutable",
            "https://docs.rs/tokio/latest/tokio/sync/struct.Semaphore.html",
            "rust-lang/rust issue 12345",
            "sk-learn random forest", // "sk-" with a short tail
            "what is the risk-free rate",
            "https://github.com/rust-lang/rust/blob/master/library/std/src/sync/mod.rs",
            "std::collections::hash_map::HashMap::entry",
            "supercalifragilisticexpialidocious_and_more_words",
            "Traceback (most recent call last): File \"/usr/lib/python3/asyncio/base.py\"",
            "/Users/ (the macOS folder) layout",
            "@tokio/runtime npm scope",
        ] {
            assert_eq!(s(text), None, "{text}");
        }
    }

    #[test]
    fn s19_env_values_and_the_line_never_echo_the_secret() {
        let vals = vec!["hunter2hunter2".to_string(), "short".to_string()];
        assert_eq!(
            scan("try hunter2hunter2 here", &vals),
            Some(Secret::EnvValue)
        );
        assert_eq!(scan("a short word", &vals), None);
        let line = refusal_line(Secret::EnvValue);
        assert!(!line.contains("hunter2"));
        assert!(line.contains("rephrase without secrets or private data"));
    }
}
