//! CH2 (docs/design/CHATS-IN-ONTOLOGY.md §3.3, §3.4): what a chat changed, as facts the store
//! and the journal keep. The hunks of a tool's diff, their fingerprint, the git blob of a file
//! as the turn left it, the commits a turn made, a page's host and path, and the journal's
//! appender. No source text, prompt, answer or output is kept by anything here.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use hae_knowledge::Hunk;
use hae_knowledge::journal::{JOURNAL_MAX_BYTES, JOURNAL_VERSION, Line};
pub use hae_knowledge::prov::fingerprint;

/// Changes kept per chat; past it a change keeps its path and kind only (§9.6).
pub const CHANGES_MAX: usize = 400;
/// Hunks kept per change (§9.6): the first 64.
pub const HUNKS_MAX: usize = hae_knowledge::observe::HUNKS_MAX;
/// Pages per chat (§9.6).
pub const PAGES_MAX: usize = 50;
/// `made` commits of one turn (§3.4).
pub const MADE_MAX: usize = 50;

/// The runs of added lines of a unified diff (`[A3]`): a hunk is one run of consecutive `+`
/// lines inside a diff hunk, its lines counted from the header's `+` side; a run of `-` lines
/// with no `+` gives the `lines: 0` form at the line after it. At most [`HUNKS_MAX`].
pub fn hunks(diff: &str) -> Vec<Hunk> {
    let mut out = Vec::new();
    let mut line = 0u32; // the next line of the new file
    let mut in_hunk = false;
    let mut added: Vec<&str> = Vec::new();
    let mut start = 0u32;
    let mut removed = false;
    let mut flush = |added: &mut Vec<&str>, removed: &mut bool, start: u32, line: u32| {
        if !added.is_empty() {
            out.push(Hunk {
                start,
                end: line - 1,
                lines: added.len() as u32,
                fp: Some(fingerprint(added)),
            });
        } else if *removed {
            out.push(Hunk {
                start: line,
                end: line,
                lines: 0,
                fp: None,
            });
        }
        added.clear();
        *removed = false;
    };
    for raw in diff.split('\n') {
        let text = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = text.strip_prefix("@@ ") {
            flush(&mut added, &mut removed, start, line);
            // T95-015: a `.env` file's header gives no place, and its lines are not the file's.
            in_hunk = !rest.starts_with("a .env file");
            line = new_start(rest).unwrap_or(1);
            continue;
        }
        if !in_hunk {
            continue;
        }
        match raw.chars().next() {
            Some('+') => {
                if added.is_empty() {
                    start = line;
                }
                added.push(&raw[1..]);
                line += 1;
            }
            Some('-') => removed = true,
            // "\ No newline at end of file" belongs to the line before it.
            Some('\\') => {}
            Some(' ') => {
                flush(&mut added, &mut removed, start, line);
                line += 1;
            }
            _ => flush(&mut added, &mut removed, start, line),
        }
    }
    flush(&mut added, &mut removed, start, line);
    out.truncate(HUNKS_MAX);
    out
}

/// `+c,d` of `-a,b +c,d @@`: `c`, the first line of the new side (`0` for an empty new side
/// is read as the next line, 1).
fn new_start(header: &str) -> Option<u32> {
    let plus = header.split_whitespace().find(|w| w.starts_with('+'))?;
    let start: u32 = plus[1..].split(',').next()?.parse().ok()?;
    Some(start.max(1))
}

/// `[A8]` The paths worth a blob: a regular file (not a link) inside `root`, at most `max_bytes`;
/// each with its size. Anything else gives no blob (`null`).
pub fn blob_paths(root: &Path, paths: &[String], max_bytes: u64) -> Vec<(String, u64)> {
    let Ok(base) = root.canonicalize() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for p in paths {
        if p.is_empty() || p.starts_with('/') || p.split('/').any(|c| c == "..") {
            continue;
        }
        let full = base.join(p);
        let Ok(meta) = std::fs::symlink_metadata(&full) else {
            continue;
        };
        let inside = full
            .canonicalize()
            .is_ok_and(|real| real == full && real.starts_with(&base));
        if meta.file_type().is_file() && inside && meta.len() <= max_bytes {
            out.push((p.clone(), meta.len()));
        }
    }
    out
}

/// The git blob and size of each of `paths` that [`blob_paths`] accepts (§3.3): one
/// `git hash-object --no-filters` through `safe_git`; nothing when git cannot answer.
pub fn blobs(root: &Path, paths: &[String], max_bytes: u64) -> BTreeMap<String, (String, u64)> {
    let ok = blob_paths(root, paths, max_bytes);
    let names: Vec<String> = ok.iter().map(|(p, _)| p.clone()).collect();
    let ids = hae_knowledge::extract::git::blobs(root, &names);
    ok.into_iter()
        .filter_map(|(p, n)| Some((p.clone(), (ids.get(&p)?.clone(), n))))
        .collect()
}

/// `[A6]` A command that creates commits: `git` followed (after its options) by `commit`,
/// `merge`, `cherry-pick`, `revert`, `rebase` or `am`. A `pull`, `checkout` or `reset` moves the
/// head over other people's commits and makes none.
pub fn makes_commits(command: &str) -> bool {
    const MAKERS: [&str; 6] = ["commit", "merge", "cherry-pick", "revert", "rebase", "am"];
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || ";&|()".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    let mut i = 0;
    while i < words.len() {
        if words[i] == "git" || words[i].ends_with("/git") {
            let mut j = i + 1;
            while let Some(w) = words.get(j) {
                match *w {
                    "-C" | "-c" | "--git-dir" | "--work-tree" => j += 2,
                    w if w.starts_with('-') => j += 1,
                    w => {
                        if MAKERS.contains(&w) {
                            return true;
                        }
                        break;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

/// `[A9]` A fetched URL as a page: `(host, path)` with the user part, the query and the fragment
/// dropped (`safe_url`'s rule) and each path segment scrubbed and its credential shapes hidden;
/// `None` for anything that is not `http(s)://host…`.
pub fn page(url: &str, secrets: &[String]) -> Option<(String, String)> {
    let kept = hae_protocol::text::safe_url(url.trim());
    let rest = kept
        .strip_prefix("https://")
        .or_else(|| kept.strip_prefix("http://"))?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = host.to_ascii_lowercase();
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && (host.chars()).all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
    if !host_ok {
        return None;
    }
    let path = hae_knowledge::observe::hide_segments(path, secrets);
    let max = hae_knowledge::observe::PAGE_LABEL_CHARS.saturating_sub(host.len());
    Some((host, path.chars().take(max).collect()))
}

/// The journal of one chat (§3.4): `<data_dir>/chats/<id>.jsonl`, folder `0700`, file `0600`,
/// first line `{"v":1}`, at most [`JOURNAL_MAX_BYTES`] and then one last `{"t":"full"}`. A link
/// (the folder or the file) is refused; a write that fails is skipped with a log line.
#[derive(Debug, Clone)]
pub struct Journal {
    path: PathBuf,
}

const FULL: &[u8] = b"{\"t\":\"full\"}\n";

impl Journal {
    /// `None` for a session id that is not a plain file name.
    pub fn of(data_dir: &Path, session: &str) -> Option<Self> {
        hae_knowledge::journal::journal_path(data_dir, session).map(|path| Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The journal stopped at its cap (its last line is `full`).
    pub fn is_full(&self) -> bool {
        let Ok(mut f) = std::fs::File::open(&self.path) else {
            return false;
        };
        let len = f.metadata().map_or(0, |m| m.len());
        if len < FULL.len() as u64 || f.seek(SeekFrom::End(-(FULL.len() as i64))).is_err() {
            return false;
        }
        let mut tail = [0u8; 13];
        f.read_exact(&mut tail).is_ok() && tail == FULL
    }

    /// Append `lines` (one write); `false` when nothing was written.
    pub fn append(&self, lines: &[Line]) -> bool {
        if lines.is_empty() {
            return false;
        }
        match self.try_append(lines) {
            Ok(wrote) => wrote,
            Err(e) => {
                tracing::warn!(error = %e, "chat journal not written");
                false
            }
        }
    }

    /// Every line of the turns that start at the message `cut` or later: from the first such
    /// `turn` line to the end, by place, since a number may repeat (REWIND.md §6.3).
    pub fn lines_from(&self, cut: u32) -> Vec<Line> {
        self.split(cut).1
    }

    fn split(&self, cut: u32) -> (Vec<Line>, Vec<Line>) {
        let mut lines = hae_knowledge::journal::read(&self.path);
        let at = (lines.iter())
            .position(|l| matches!(l, Line::Turn { message, .. } if *message >= cut))
            .unwrap_or(lines.len());
        let from = lines.split_off(at);
        (lines, from)
    }

    /// Takes [`Journal::lines_from`] out of the file; the last line `full` goes with them, so the
    /// chat is recorded again. Called where no line is appended meanwhile.
    pub fn take_from(&self, cut: u32) -> std::io::Result<Vec<Line>> {
        let (stay, taken) = self.split(cut);
        if !taken.is_empty() {
            let mut bytes = format!("{{\"v\":{JOURNAL_VERSION}}}\n").into_bytes();
            for line in &stay {
                serde_json::to_writer(&mut bytes, line)?;
                bytes.push(b'\n');
            }
            crate::chat_forget::replace_file(&self.path, &bytes)?;
        }
        Ok(taken)
    }

    /// `/redo`: the lines [`Journal::take_from`] took, at the end again; done twice it is once.
    pub fn put_back(&self, lines: &[Line]) {
        if let Some(Line::Turn { message, .. }) = lines.first()
            && self.lines_from(*message).is_empty()
        {
            self.append(lines);
        }
    }

    fn try_append(&self, lines: &[Line]) -> std::io::Result<bool> {
        let dir = self.path.parent().ok_or(std::io::ErrorKind::NotFound)?;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(dir)?;
        let link =
            |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
        if link(dir) || link(&self.path) {
            return Err(std::io::Error::other("a link where the chat journal goes"));
        }
        if self.is_full() {
            return Ok(false);
        }
        let len = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        let mut bytes = Vec::new();
        if len == 0 {
            bytes.extend(format!("{{\"v\":{JOURNAL_VERSION}}}\n").as_bytes());
        }
        for line in lines {
            let mut one = serde_json::to_vec(line).map_err(std::io::Error::other)?;
            one.push(b'\n');
            if len + (bytes.len() + one.len() + FULL.len()) as u64 > JOURNAL_MAX_BYTES {
                bytes.extend(FULL);
                break;
            }
            bytes.extend(one);
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&self.path)?;
        file.write_all(&bytes)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diffs in the shape the tools return (`similar`'s unified diff, three lines of context).
    const EDIT: &str = "--- a.rs\n+++ a.rs\n@@ -7,7 +7,8 @@\n line 7\n line 8\n line 9\n-line 10\n+ten\n+ten and a half\n line 11\n line 12\n line 13\n";

    #[test]
    fn an_edit_gives_the_added_run_not_the_context() {
        let h = hunks(EDIT);
        assert_eq!(h.len(), 1, "{h:?}");
        assert_eq!((h[0].start, h[0].end, h[0].lines), (10, 11, 2));
        assert_eq!(
            h[0].fp.as_deref(),
            Some(fingerprint(&["ten", "ten and a half"]).as_str())
        );
    }

    #[test]
    fn a_creation_a_deletion_and_a_file_without_a_final_newline() {
        let created =
            "--- a.rs\n+++ a.rs\n@@ -0,0 +1,3 @@\n+a\n+b\n+c\n\\ No newline at end of file\n";
        let h = hunks(created);
        assert_eq!((h[0].start, h[0].end, h[0].lines), (1, 3, 3));
        let deleted = "--- a.rs\n+++ a.rs\n@@ -2,6 +2,4 @@\n line 2\n line 3\n line 4\n-line 5\n-line 6\n line 7\n";
        assert_eq!(
            hunks(deleted),
            [Hunk {
                start: 5,
                end: 5,
                lines: 0,
                fp: None
            }]
        );
        let last = "--- a.rs\n+++ a.rs\n@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+c\n\\ No newline at end of file\n";
        let h = hunks(last);
        assert_eq!((h[0].start, h[0].end, h[0].lines), (2, 2, 1));
        assert_eq!(h[0].fp.as_deref(), Some(fingerprint(&["c"]).as_str()));
        assert!(hunks("not a diff").is_empty());
    }

    #[test]
    fn crlf_lines_fingerprint_as_their_text() {
        let crlf = "--- a.rs\r\n+++ a.rs\r\n@@ -1,2 +1,3 @@\r\n a\r\n+new\r\n b\r\n";
        let h = hunks(crlf);
        assert_eq!((h[0].start, h[0].end), (2, 2));
        assert_eq!(h[0].fp.as_deref(), Some(fingerprint(&["new"]).as_str()));
    }

    #[test]
    fn sixty_five_hunks_are_cut_at_sixty_four() {
        let mut diff = String::from("--- a.rs\n+++ a.rs\n");
        for i in 0..65u32 {
            let at = 1 + i * 10;
            diff.push_str(&format!("@@ -{at},2 +{at},3 @@\n a\n+added {i}\n b\n"));
        }
        let h = hunks(&diff);
        assert_eq!(h.len(), 64);
        assert_eq!((h[63].start, h[63].lines), (1 + 63 * 10 + 1, 1));
    }

    #[test]
    fn the_fingerprint_ignores_trailing_white_space_only() {
        assert_eq!(fingerprint(&["a  ", "b\t"]), fingerprint(&["a", "b"]));
        assert_ne!(fingerprint(&["  a"]), fingerprint(&["a"]));
        assert_ne!(fingerprint(&["a", "b"]), fingerprint(&["a b"]));
        assert_eq!(fingerprint(&["x"]).len(), 16);
    }

    #[test]
    fn which_commands_make_commits() {
        for yes in [
            "git commit -m x",
            "git -C sub commit -am x",
            "cd a && git merge main",
            "git cherry-pick abc",
            "git rebase -i HEAD~2",
            "/usr/bin/git am < p",
            "git revert HEAD",
        ] {
            assert!(makes_commits(yes), "{yes}");
        }
        for no in [
            "git pull",
            "git checkout main",
            "git reset --hard",
            "git status",
            "echo commit",
        ] {
            assert!(!makes_commits(no), "{no}");
        }
    }

    #[test]
    fn a_page_keeps_host_and_path_and_hides_a_token_segment() {
        let s = |u| page(u, &["s3cr3t-value-12".to_owned()]);
        assert_eq!(
            s("https://user:pw@Docs.Example.org/guide/a?token=x#f"),
            Some(("docs.example.org".into(), "/guide/a".into()))
        );
        assert_eq!(
            s(concat!(
                "https://hooks.example.org/services/T00/gh",
                "p_abcdefghijklmnopqrstuvwxyz0123456789"
            )),
            Some(("hooks.example.org".into(), "/services/T00/***".into()))
        );
        assert_eq!(
            s("https://example.org/share/s3cr3t-value-12/x"),
            Some(("example.org".into(), "/share/***/x".into()))
        );
        assert_eq!(s("file:///etc/passwd"), None);
    }

    #[test]
    fn the_journal_is_private_starts_with_its_header_and_stops_at_its_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let j = Journal::of(tmp.path(), "ses_j").unwrap();
        assert!(Journal::of(tmp.path(), "../x").is_none());
        assert!(j.append(&[Line::Turn {
            turn: 1,
            message: 0
        }]));
        let text = std::fs::read_to_string(j.path()).unwrap();
        assert_eq!(
            text,
            "{\"v\":1}\n{\"t\":\"turn\",\"turn\":1,\"message\":0}\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(j.path()), 0o600);
            assert_eq!(mode(j.path().parent().unwrap()), 0o700);
        }
        let big = Line::Child {
            turn: 1,
            seq: 1,
            session: "c".into(),
            agent: "a".into(),
            task: "x".repeat(4000),
        };
        while j.append(std::slice::from_ref(&big)) {}
        assert!(j.is_full());
        let len = std::fs::metadata(j.path()).unwrap().len();
        assert!(len <= JOURNAL_MAX_BYTES, "{len}");
        assert!(!j.append(&[Line::Turn {
            turn: 2,
            message: 3
        }]));
        let lines = hae_knowledge::journal::read(j.path());
        assert_eq!(lines.last(), Some(&Line::Full));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_journal_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::write(&elsewhere, "keep").unwrap();
        std::fs::create_dir_all(tmp.path().join("chats")).unwrap();
        let j = Journal::of(tmp.path(), "ses_l").unwrap();
        std::os::unix::fs::symlink(&elsewhere, j.path()).unwrap();
        assert!(!j.append(&[Line::Turn {
            turn: 1,
            message: 0
        }]));
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "keep");
    }

    #[test]
    fn only_regular_files_inside_the_project_get_a_blob() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("p");
        std::fs::create_dir_all(root.join("d")).unwrap();
        std::fs::write(root.join("a.rs"), "x").unwrap();
        std::fs::write(root.join("big.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(tmp.path().join("outside"), "o").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("outside"), root.join("link")).unwrap();
        let names: Vec<String> = ["a.rs", "big.bin", "link", "d", "../outside", "gone"]
            .map(String::from)
            .into();
        let ok: Vec<String> = blob_paths(&root, &names, 50)
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(ok, ["a.rs"]);
    }
}
