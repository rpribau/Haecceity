//! Directives: `team/directives/<id>.md` (+ `.sig`), short signed decisions of a lead
//! (docs/design/KNOWLEDGE-CORE-2.md §8.3; audit F9, F18, F19). Types and caps: TK0, FROZEN;
//! parsing, verification and the window: TK2; the block at turn start: TK4.

use serde::{Deserialize, Serialize};

pub const DIRECTIVES_DIR: &str = "team/directives";
/// The title (characters).
pub const TITLE_MAX: usize = 80;
/// The body (characters).
pub const BODY_MAX: usize = 1_200;
/// Live directives at most; the oldest beyond it are not shown (T3, T5).
pub const LIVE_MAX: usize = 20;
/// `applies_to` entries.
pub const APPLIES_TO_MAX: usize = 20;

/// The YAML frontmatter between the two `---` lines, field by field as §8.3 writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectiveFront {
    /// UUID v7.
    pub id: String,
    pub title: String,
    /// `acct:<host>/<login>` of a roster lead.
    pub author: String,
    /// RFC 3339 (`2026-12-18T10:00:00Z`): the time the signing key must be valid at.
    pub created: String,
    /// `YYYY-MM-DD`.
    pub valid_from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_to: Option<String>,
    /// `team`, `repo:<repo id>` or `concept:<slug>`.
    pub applies_to: Vec<String>,
    #[serde(default)]
    pub priority: Priority,
    /// The directive id this one replaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    #[default]
    Normal,
    Important,
}

/// A parsed directive file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Directive {
    pub front: DirectiveFront,
    pub body: String,
}

/// What a lead writes with `/directive new` (§8.3 step 1), run through [`crate::run_verb`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDirective {
    pub title: String,
    pub body: String,
    pub applies_to: Vec<String>,
    pub priority: Priority,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub supersedes: Option<String>,
}

/// Parse `<id>.md`: frontmatter shape, caps. Verification (signature, key at `created`, `scrub`,
/// `suspicious`) is the caller's. The frontmatter is the `key: value` subset §8.3 writes: one
/// key per line, `[a, b]` lists, optional quotes, comments after two spaces and `#`; unknown keys
/// are ignored (a newer writer).
pub fn parse(text: &str) -> crate::Result<Directive> {
    let bad = |why: &str| crate::TeamError::Invalid(format!("directive: {why}"));
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
        .ok_or_else(|| bad("no frontmatter"))?;
    let end = rest
        .find("\n---\n")
        .map(|i| (i, i + 5))
        .or_else(|| rest.find("\n---\r\n").map(|i| (i, i + 6)))
        .or_else(|| rest.strip_suffix("\n---").map(|r| (r.len(), rest.len())))
        .ok_or_else(|| bad("the frontmatter is not closed"))?;
    let (head, body) = (&rest[..end.0], &rest[end.1..]);
    let mut fields = std::collections::BTreeMap::new();
    for line in head.lines() {
        let line = line.split("  #").next().unwrap_or("").trim_end();
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| bad("a line is not `key: value`"))?;
        fields.insert(key.trim().to_owned(), value.trim().to_owned());
    }
    let unquote = |v: &str| {
        let v = v.trim();
        v.strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(v)
            .to_owned()
    };
    let get = |key: &str| {
        fields
            .get(key)
            .map(|v| unquote(v))
            .filter(|v| !v.is_empty())
    };
    let need = |key: &str| get(key).ok_or_else(|| bad(&format!("`{key}` is missing")));
    let applies_to: Vec<String> = need("applies_to")?
        .trim()
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .ok_or_else(|| bad("`applies_to` is not a [list]"))?
        .split(',')
        .map(unquote)
        .filter(|v| !v.is_empty())
        .collect();
    let priority = match get("priority").as_deref() {
        None | Some("normal") => Priority::Normal,
        Some("important") => Priority::Important,
        Some(_) => return Err(bad("`priority` is normal or important")),
    };
    let front = DirectiveFront {
        id: need("id")?,
        title: need("title")?,
        author: need("author")?,
        created: need("created")?,
        valid_from: need("valid_from")?,
        valid_to: get("valid_to"),
        applies_to,
        priority,
        supersedes: get("supersedes"),
    };
    let directive = Directive {
        front,
        body: body.trim().to_owned(),
    };
    check(&directive)?;
    Ok(directive)
}

/// The shape and caps of §8.3.
fn check(d: &Directive) -> crate::Result<()> {
    let bad = |why: String| Err(crate::TeamError::Invalid(format!("directive: {why}")));
    let f = &d.front;
    let date = |v: &str| chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").is_ok();
    if f.title.chars().count() > TITLE_MAX || f.title.contains('\n') {
        return bad(format!("the title is above {TITLE_MAX} characters"));
    }
    if d.body.chars().count() > BODY_MAX {
        return bad(format!("the body is above {BODY_MAX} characters"));
    }
    if f.applies_to.is_empty() || f.applies_to.len() > APPLIES_TO_MAX {
        return bad(format!("`applies_to` holds 1 to {APPLIES_TO_MAX} entries"));
    }
    if let Some(a) = f
        .applies_to
        .iter()
        .find(|a| !(*a == "team" || a.starts_with("repo:") || a.starts_with("concept:")))
    {
        return bad(format!(
            "`applies_to` entry {a:?} is not team, repo:… or concept:…"
        ));
    }
    if created_at(f).is_none() {
        return bad("`created` is not an RFC 3339 time".into());
    }
    if !date(&f.valid_from) || f.valid_to.as_deref().is_some_and(|v| !date(v)) {
        return bad("`valid_from`/`valid_to` are YYYY-MM-DD".into());
    }
    if f.id.is_empty() || !f.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return bad("`id` is a UUID".into());
    }
    Ok(())
}

/// `created` in unix seconds: the time the signing key must be valid at (§3.5).
pub fn created_at(front: &DirectiveFront) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(&front.created)
        .ok()
        .and_then(|t| u64::try_from(t.timestamp()).ok())
}

/// Inside its window at `now` (dates compared in UTC): shown to the model only then; outside it
/// the directive stays in the store.
pub fn live_at(front: &DirectiveFront, now: u64) -> bool {
    let today = crate::day_of(now);
    front.valid_from.as_str() <= today.as_str()
        && front
            .valid_to
            .as_deref()
            .is_none_or(|to| today.as_str() <= to)
}

/// The file's text (frontmatter and body) as `parse` reads it.
pub fn render(directive: &Directive) -> String {
    let f = &directive.front;
    let mut out = String::from("---\n");
    let mut line = |k: &str, v: &str| out.push_str(&format!("{k}: {v}\n"));
    line("id", &f.id);
    line("title", &f.title);
    line("author", &f.author);
    line("created", &f.created);
    line("valid_from", &f.valid_from);
    if let Some(to) = &f.valid_to {
        line("valid_to", to);
    }
    line("applies_to", &format!("[{}]", f.applies_to.join(", ")));
    line(
        "priority",
        match f.priority {
            Priority::Normal => "normal",
            Priority::Important => "important",
        },
    );
    if let Some(s) = &f.supersedes {
        line("supersedes", s);
    }
    out.push_str("---\n");
    out.push_str(directive.body.trim());
    out.push('\n');
    out
}
