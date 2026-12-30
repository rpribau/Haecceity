//! Prompt snippets (docs/design/ATTACH-STEER-IMAGES.md §8.1): `<config_dir>/snippets/<name>.md`,
//! the person's own reusable prompts, text and nothing else. The one reader and the one writer of
//! that folder; what a text may hold is decided by the caller (`hae_core`'s `/snippet`).

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::write::{locked, write_atomic};

/// The longest text, in bytes.
pub const MAX_TEXT: usize = 8 * 1024;
/// The longest description, in characters.
pub const MAX_DESCRIPTION: usize = 120;
/// The most snippets a person has.
pub const MAX_SNIPPETS: usize = 200;
/// The longest file read: the text, its frontmatter and room for CRLF.
const MAX_FILE: usize = 4 * MAX_TEXT;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub name: String,
    /// One line, at most [`MAX_DESCRIPTION`] characters.
    pub description: String,
    /// The agent wrote it (`made_by: model`), else the person.
    pub by_model: bool,
    pub text: String,
}

/// `[a-z0-9][a-z0-9-]{0,31}`.
pub fn valid_name(name: &str) -> bool {
    let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.len() <= 32 && name.starts_with(word) && name.chars().all(|c| word(c) || c == '-')
}

fn path(config_dir: &Path, name: &str) -> PathBuf {
    folder(config_dir).join(format!("{name}.md"))
}

fn folder(config_dir: &Path) -> PathBuf {
    config_dir.join("snippets")
}

/// `text` on one line of at most [`MAX_DESCRIPTION`] characters.
pub fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(MAX_DESCRIPTION).collect()
}

/// A snippet's text as it is kept: line ends as `\n`, no blank ends.
pub fn tidy(text: &str) -> String {
    text.replace("\r\n", "\n").trim().to_owned()
}

fn parse(name: &str, source: &str, warnings: &mut Vec<String>) -> Result<Snippet, String> {
    let (front, body) = crate::frontmatter::parse(source).map_err(|e| e.to_string())?;
    let text = tidy(body);
    if text.is_empty() {
        return Err("it has no text".into());
    }
    if text.len() > MAX_TEXT {
        return Err(format!("its text is over {MAX_TEXT} bytes"));
    }
    let mut snippet = Snippet {
        name: name.to_owned(),
        description: String::new(),
        by_model: false,
        text,
    };
    for (key, value) in front {
        match (key.as_str(), value) {
            ("description", Value::String(s)) => snippet.description = one_line(&s),
            ("made_by", Value::String(s)) => snippet.by_model = s == "model",
            _ => warnings.push(format!("field `{key}` is not read in a snippet; ignored")),
        }
    }
    if snippet.description.is_empty() {
        snippet.description = one_line(snippet.text.lines().next().unwrap_or_default());
    }
    Ok(snippet)
}

fn render(snippet: &Snippet) -> String {
    format!(
        "---\ndescription: '{}'\nmade_by: {}\n---\n{}\n",
        snippet.description.replace('\'', "''"),
        if snippet.by_model { "model" } else { "person" },
        snippet.text
    )
}

fn read_with(
    config_dir: &Path,
    name: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<Snippet>, String> {
    if !valid_name(name) {
        return Err("its name must be small letters, digits and -, up to 32".into());
    }
    // The person's own file, a link of theirs followed, never a no-read place.
    let file = match crate::opened::open_judged(None, &path(config_dir, name), true) {
        Ok((file, _)) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let bytes =
        crate::opened::read_at_most(&file, MAX_FILE as u64 + 1).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_FILE {
        return Err(format!("the file is over {MAX_FILE} bytes"));
    }
    parse(name, &String::from_utf8_lossy(&bytes), warnings).map(Some)
}

/// The snippet `name` as its file is now; `None` when there is none, `Err` when its file is not
/// one.
pub fn read(config_dir: &Path, name: &str) -> Result<Option<Snippet>, String> {
    read_with(config_dir, name, &mut Vec::new())
}

/// Every snippet, sorted by name; a file that is not one is left out with a warning.
pub fn list(config_dir: &Path, warnings: &mut Vec<String>) -> Vec<Snippet> {
    let mut names: Vec<String> = (std::fs::read_dir(folder(config_dir)).into_iter())
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            Some(name.strip_suffix(".md")?.to_owned())
        })
        .collect();
    names.sort();
    if names.len() > MAX_SNIPPETS {
        warnings.push(format!(
            "snippets: only the first {MAX_SNIPPETS} of {} files are read",
            names.len()
        ));
        names.truncate(MAX_SNIPPETS);
    }
    let mut out = Vec::new();
    for name in names {
        let shown = format!("snippets/{}.md", hae_protocol::visible(&name));
        let mut own = Vec::new();
        match read_with(config_dir, &name, &mut own) {
            Ok(found) => out.extend(found),
            Err(why) => own.push(format!("{why}; file ignored")),
        }
        warnings.extend(own.into_iter().map(|w| format!("{shown}: {w}")));
    }
    out
}

/// Writes `snippet` (mode 0600, through a new file and a rename, under the folder's lock) if its
/// file still holds `was`: what the person was shown, or `None` for a new one.
pub fn save(config_dir: &Path, snippet: &Snippet, was: Option<&Snippet>) -> Result<(), String> {
    let source = render(snippet);
    if parse(&snippet.name, &source, &mut Vec::new()).as_ref() != Ok(snippet) {
        return Err("it does not read back as it was written".into());
    }
    let folder = folder(config_dir);
    let _lock = locked(&folder).map_err(|e| e.to_string())?;
    let file = path(config_dir, &snippet.name);
    if file.is_symlink() {
        return Err(format!(
            "snippets/{}.md is a link, and a link is not written over",
            snippet.name
        ));
    }
    let now = read(config_dir, &snippet.name).map_err(|why| {
        format!(
            "snippets/{}.md is there and is not a snippet ({why}); fix it or delete it first",
            snippet.name
        )
    })?;
    if now.as_ref() != was {
        return Err(format!("/{} was changed meanwhile", snippet.name));
    }
    let files = || std::fs::read_dir(&folder).map_or(0, |d| d.flatten().count());
    if now.is_none() && files() >= MAX_SNIPPETS {
        return Err(format!(
            "there are {MAX_SNIPPETS} already; delete one first"
        ));
    }
    write_atomic(&file, &source, 0o600).map_err(|e| e.to_string())
}

/// Deletes the snippet `name`; false when there is none.
pub fn delete(config_dir: &Path, name: &str) -> Result<bool, String> {
    let folder = folder(config_dir);
    if !valid_name(name) || !folder.is_dir() {
        return Ok(false);
    }
    let _lock = locked(&folder).map_err(|e| e.to_string())?;
    match std::fs::remove_file(path(config_dir, name)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(name: &str, text: &str) -> Snippet {
        Snippet {
            name: name.into(),
            description: "It's a 'quoted' # one: yes".into(),
            by_model: true,
            text: text.into(),
        }
    }

    #[test]
    fn a_snippet_comes_back_as_it_was_saved_and_only_over_what_was_shown() {
        let dir = tempfile::tempdir().unwrap();
        let one = snippet("a-1", "---\nnot: front\n---\n\"x\" $ARGUMENTS\n\n  end");
        save(dir.path(), &one, None).unwrap();
        assert_eq!(read(dir.path(), "a-1"), Ok(Some(one.clone())));
        let two = snippet("a-1", "two");
        assert!(
            save(dir.path(), &two, None)
                .unwrap_err()
                .contains("meanwhile")
        );
        save(dir.path(), &two, Some(&one)).unwrap();
        assert_eq!(list(dir.path(), &mut Vec::new()), [two]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path(dir.path(), "a-1")), 0o600);
            assert_eq!(mode(&folder(dir.path())), 0o700);
        }
        assert_eq!(delete(dir.path(), "a-1"), Ok(true));
        assert_eq!(delete(dir.path(), "a-1"), Ok(false));
        assert_eq!(read(dir.path(), "a-1"), Ok(None));
    }

    #[test]
    fn a_file_that_is_no_snippet_is_not_read_and_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let folder = folder(dir.path());
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("empty.md"), "---\ndescription: x\n---\n").unwrap();
        std::fs::write(folder.join("long.md"), "x".repeat(MAX_TEXT + 1)).unwrap();
        std::fs::write(folder.join("Bad Name.md"), "x").unwrap();
        std::fs::write(folder.join("ok.md"), "Do it.\nNow.").unwrap();
        let mut warnings = Vec::new();
        let found = list(dir.path(), &mut warnings);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&*found[0].description, found[0].by_model),
            ("Do it.", false)
        );
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(save(dir.path(), &snippet("empty", "x"), None).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(folder.join("ok.md"), folder.join("link.md")).unwrap();
            let was = read(dir.path(), "link").unwrap();
            let e = save(dir.path(), &snippet("link", "x"), was.as_ref()).unwrap_err();
            assert!(e.contains("a link"), "{e}");
        }
        for bad in ["", "-a", "A", "a_b", "../x", "a/b", &"a".repeat(33)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
