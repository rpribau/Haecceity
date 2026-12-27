//! The chat journal (docs/design/CHATS-IN-ONTOLOGY.md §3.4; CH1 the types and the reader, CH2
//! the writer): `<data_dir>/chats/<session id>.jsonl`, folder `0700`, file `0600`, at most
//! [`JOURNAL_MAX_BYTES`], first line `{"v":1}`. It holds the facts of a turn that neither the
//! session file nor the trace can give back (blob ids, the head), so a rebuild keeps them. It
//! holds no prompt, no answer, no output and no file content, and it is not a contract another
//! program reads. The folder is out of every tool's reach (`hae-core`'s credential gate).

use crate::types::{ChangeKind, Hunk};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The `v` of the first line.
pub const JOURNAL_VERSION: u32 = 1;
/// One chat's journal stops here; its last line is [`Line::Full`].
pub const JOURNAL_MAX_BYTES: u64 = 1024 * 1024;

/// The first line of a journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub v: u32,
}

/// One line after the header (the §3.4 table). Paths are project-relative and walk-accepted when
/// written; a reader checks them again (`ExtractConfig::accepts`, §9.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Line {
    /// `[A2]` A turn starts: `message` is the index in the session file's `messages` of the user
    /// message that started it.
    Turn { turn: u32, message: u32 },
    /// `[A5]` One change, written with its call (an interrupted turn keeps it); no blob.
    Change {
        turn: u32,
        seq: u32,
        path: String,
        kind: ChangeKind,
        hunks: Vec<Hunk>,
    },
    /// `[A5]` The file's git blob id at the end of the turn.
    Blob {
        turn: u32,
        path: String,
        blob: String,
        /// CH2 (`[A7]`): the file's size in bytes when the blob was taken.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u64>,
    },
    /// `[A6]` The head before and after a turn that moved it, and the commits the turn made.
    Head {
        turn: u32,
        before: Option<String>,
        after: Option<String>,
        made: Vec<String>,
    },
    /// A call of an MCP server's tool: the configured server name.
    Used { turn: u32, seq: u32, server: String },
    /// A page a `webfetch` read: host and path, each segment scrubbed (`[A9]`).
    Page {
        turn: u32,
        seq: u32,
        host: String,
        path: String,
    },
    /// The subagent of a `task` call; `task` is 80 characters, scrubbed.
    Child {
        turn: u32,
        seq: u32,
        session: String,
        agent: String,
        task: String,
    },
    /// The turn ended `failed` (T105-001). Only that: the error's text may name the account.
    Failed { turn: u32 },
    /// The journal reached [`JOURNAL_MAX_BYTES`]: later facts of the chat are not recorded.
    Full,
}

/// `<data_dir>/chats`: the journals, and (`[A18]`) the notes files under `notes/`.
pub fn chats_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("chats")
}

/// `<data_dir>/chats/<session>.jsonl`, or `None` for an id that is not a plain file name
/// (letters, digits, `-` and `_` only), so no id can name a path outside the folder.
pub fn journal_path(data_dir: &Path, session: &str) -> Option<PathBuf> {
    let plain = !session.is_empty()
        && session.len() <= 128
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then(|| chats_dir(data_dir).join(format!("{session}.jsonl")))
}

/// `true` when `path` (absolute) is inside `<data_dir>/chats`, compared lexically after
/// removing `.` and `..` (as [`crate::is_store_path`]).
pub fn is_chats_path(data_dir: &Path, path: &Path) -> bool {
    crate::normal(path).starts_with(crate::normal(&chats_dir(data_dir)))
}

/// Every line of the journal at `path` after a header of [`JOURNAL_VERSION`], in order. A
/// missing file, a link, a file of another version or one without a header gives nothing; a
/// line that does not parse is skipped; nothing past [`JOURNAL_MAX_BYTES`] and one more line is
/// read.
pub fn read(path: &Path) -> Vec<Line> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Vec::new();
    };
    if !meta.file_type().is_file() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path)
        .and_then(|f| f.take(JOURNAL_MAX_BYTES + 64).read_to_end(&mut bytes));
    if read.is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines();
    let header = lines
        .next()
        .and_then(|l| serde_json::from_str::<Header>(l).ok());
    if header != Some(Header { v: JOURNAL_VERSION }) {
        return Vec::new();
    }
    lines
        .filter_map(|l| serde_json::from_str::<Line>(l).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lines_have_the_shapes_of_the_table() {
        let lines = [
            (
                Line::Turn {
                    turn: 3,
                    message: 7,
                },
                json!({"t": "turn", "turn": 3, "message": 7}),
            ),
            (
                Line::Change {
                    turn: 3,
                    seq: 7,
                    path: "crates/billing/src/timeout.rs".into(),
                    kind: ChangeKind::Edited,
                    hunks: vec![
                        Hunk {
                            start: 40,
                            end: 61,
                            lines: 22,
                            fp: Some("9f2a41c07d3e8b15".into()),
                        },
                        Hunk {
                            start: 80,
                            end: 80,
                            lines: 0,
                            fp: None,
                        },
                    ],
                },
                json!({"t": "change", "turn": 3, "seq": 7, "path": "crates/billing/src/timeout.rs",
                       "kind": "edited", "hunks": [
                           {"start": 40, "end": 61, "lines": 22, "fp": "9f2a41c07d3e8b15"},
                           {"start": 80, "end": 80, "lines": 0, "fp": null}]}),
            ),
            (
                Line::Blob {
                    turn: 3,
                    path: "a.rs".into(),
                    blob: "3b18e512dba79e4c8300dd08aeb37f8e728b8dad".into(),
                    bytes: None,
                },
                json!({"t": "blob", "turn": 3, "path": "a.rs",
                       "blob": "3b18e512dba79e4c8300dd08aeb37f8e728b8dad"}),
            ),
            (
                Line::Head {
                    turn: 3,
                    before: Some("a".into()),
                    after: None,
                    made: vec!["b".into()],
                },
                json!({"t": "head", "turn": 3, "before": "a", "after": null, "made": ["b"]}),
            ),
            (
                Line::Used {
                    turn: 1,
                    seq: 2,
                    server: "docs".into(),
                },
                json!({"t": "used", "turn": 1, "seq": 2, "server": "docs"}),
            ),
            (
                Line::Page {
                    turn: 1,
                    seq: 3,
                    host: "example.org".into(),
                    path: "/guide".into(),
                },
                json!({"t": "page", "turn": 1, "seq": 3, "host": "example.org", "path": "/guide"}),
            ),
            (
                Line::Child {
                    turn: 1,
                    seq: 4,
                    session: "ses_child".into(),
                    agent: "explore".into(),
                    task: "find the parser".into(),
                },
                json!({"t": "child", "turn": 1, "seq": 4, "session": "ses_child",
                       "agent": "explore", "task": "find the parser"}),
            ),
            (Line::Failed { turn: 1 }, json!({"t": "failed", "turn": 1})),
            (Line::Full, json!({"t": "full"})),
        ];
        for (line, want) in lines {
            assert_eq!(serde_json::to_value(&line).unwrap(), want);
            assert_eq!(serde_json::from_value::<Line>(want).unwrap(), line);
        }
    }

    #[test]
    fn read_needs_the_header_and_skips_bad_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("s.jsonl");
        std::fs::write(
            &path,
            "{\"v\":1}\n{\"t\":\"turn\",\"turn\":1,\"message\":0}\nnot json\n\
             {\"t\":\"unknown\"}\n{\"t\":\"full\"}\n",
        )
        .unwrap();
        assert_eq!(
            read(&path),
            [
                Line::Turn {
                    turn: 1,
                    message: 0
                },
                Line::Full
            ]
        );
        std::fs::write(&path, "{\"v\":2}\n{\"t\":\"full\"}\n").unwrap();
        assert!(read(&path).is_empty(), "another version");
        std::fs::write(&path, "{\"t\":\"full\"}\n").unwrap();
        assert!(read(&path).is_empty(), "no header");
        assert!(read(&tmp.path().join("missing.jsonl")).is_empty());
        #[cfg(unix)]
        {
            let real = tmp.path().join("real.jsonl");
            std::fs::write(&real, "{\"v\":1}\n{\"t\":\"full\"}\n").unwrap();
            let link = tmp.path().join("link.jsonl");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert!(read(&link).is_empty(), "a link is not followed");
        }
    }

    #[test]
    fn paths_stay_in_the_folder() {
        let data = Path::new("/data");
        assert_eq!(
            journal_path(data, "019b3c4e-0000-7000-8000-000000000001"),
            Some(PathBuf::from(
                "/data/chats/019b3c4e-0000-7000-8000-000000000001.jsonl"
            ))
        );
        for bad in ["", "../x", "a/b", "a.b", "x\0"] {
            assert_eq!(journal_path(data, bad), None, "{bad:?}");
        }
        assert!(is_chats_path(data, Path::new("/data/chats/s.jsonl")));
        assert!(is_chats_path(
            data,
            Path::new("/data/chats/notes/0123.jsonl")
        ));
        assert!(is_chats_path(data, Path::new("/data/x/../chats/s.jsonl")));
        assert!(!is_chats_path(
            data,
            Path::new("/data/chats/../sessions/s.json")
        ));
        assert!(!is_chats_path(data, Path::new("/data/chatsX/s.jsonl")));
    }
}
