//! Staged writes: what the model asks to persist waits in one file until the user's own command
//! applies or drops it (docs/design/HAE-SCOPE.md §1.5, audit F26). Nothing reads this file
//! into a prompt. Each item is a `## <n>` heading and single-line `key: value` fields; SK7 reuses
//! the format for agent-written skills.

use std::io;
use std::path::Path;

/// One staged item: its fields in order.
pub(crate) type Item = Vec<(String, String)>;

/// The field `key` of `item`, or `""`.
pub(crate) fn field<'a>(item: &'a Item, key: &str) -> &'a str {
    item.iter()
        .find(|(k, _)| k == key)
        .map_or("", |(_, v)| v.as_str())
}

/// The items of `path`, in order; a missing or unreadable file has none.
pub(crate) fn read(path: &Path) -> Vec<Item> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut items: Vec<Item> = Vec::new();
    for line in text.lines() {
        if line.starts_with("## ") {
            items.push(Vec::new());
        } else if let (Some(item), Some((key, value))) = (items.last_mut(), line.split_once(": ")) {
            item.push((key.to_owned(), value.to_owned()));
        }
    }
    items
}

/// A lock held longer than this is taken to be left by a dead process and broken.
const STALE_LOCK: std::time::Duration = std::time::Duration::from_secs(10);
/// How long [`locked`] waits for another holder.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Runs `f` while holding `<path>.lock` (created exclusively), so a read-modify-write of `path`
/// by two sessions at once loses nothing. The lock is removed when `f` returns or panics.
pub(crate) fn locked<T>(path: &Path, f: impl FnOnce() -> T) -> io::Result<T> {
    struct Held(std::path::PathBuf);
    impl Drop for Held {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock = path.with_extension("lock");
    let start = std::time::Instant::now();
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(_) => {
                let _held = Held(lock);
                return Ok(f());
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let stale = std::fs::metadata(&lock)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > STALE_LOCK));
                if stale {
                    let _ = std::fs::remove_file(&lock);
                } else if start.elapsed() > LOCK_WAIT {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("{} is held by another session", lock.display()),
                    ));
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Replaces `path` with `items` under `header` (numbered from 1), through a temporary file and a
/// rename, so a reader never sees half a file. Line breaks in values become spaces: a value can
/// never start a field or an item of its own. Callers that read first hold [`locked`].
pub(crate) fn write(path: &Path, header: &str, items: &[Item]) -> io::Result<()> {
    let mut text = format!("{header}\n");
    for (n, item) in items.iter().enumerate() {
        text.push_str(&format!("\n## {}\n", n + 1));
        for (key, value) in item {
            text.push_str(&format!("{key}: {}\n", one_line(value)));
        }
    }
    write_atomic(path, &text)
}

/// `text` as one line: every control character (line breaks too) becomes a space.
pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Writes `text` to `path` through `<path>.<pid>.tmp` and a rename; creates the directory.
pub(crate) fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_round_trip_and_values_stay_on_one_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x/pending.md");
        let items = vec![
            vec![
                ("action".into(), "add".into()),
                ("content".into(), "a\n## 9\naction: remove".into()),
            ],
            vec![("action".into(), "remove".into())],
        ];
        write(&path, "# header", &items).unwrap();
        let back = read(&path);
        assert_eq!(back.len(), 2);
        assert_eq!(field(&back[0], "content"), "a ## 9 action: remove");
        assert_eq!(field(&back[0], "action"), "add");
        assert_eq!(field(&back[1], "action"), "remove");
        assert_eq!(field(&back[1], "content"), "");
        assert!(read(&dir.path().join("none")).is_empty());
    }
}
