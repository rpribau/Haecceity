//! CH2 (docs/design/CHATS-IN-ONTOLOGY.md §4.1, `[A7]`): which commits hold a chat's work. One
//! pure join both stores run for `Derive::Produced`, so the SQLite store and the reference
//! `MemStore` cannot disagree. `made` is not decided here: it is the journal's `head` line
//! (`Observation::Head`), a fact of the turn, never recomputed.

use crate::types::{How, Hunk, NewEdge, Partly, Relation};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// The git blob id of the empty file: the same in every repository, so it proves nothing.
pub const EMPTY_BLOB: &str = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
/// A file under this many bytes is `carried` only by a commit of the same path (a one-line file
/// is the same in many places).
pub const SMALL_FILE_BYTES: u64 = 200;
/// `probable`: the first commit of a changed path within this many days of the change.
pub const PROBABLE_SECS: u64 = 14 * 24 * 3600;
/// The edge `extra` keys of a change's blob and size.
pub const BLOB_KEY: &str = "blob";
pub const BYTES_KEY: &str = "bytes";
/// AR1 (V0.3.2-PART-B.md §7): on a `probable` edge, the paths that made the guess, and, once the
/// commit was read, how much of the chat it holds ([`Partly`]; `of: 0`: read, nothing proven).
pub const PATHS_KEY: &str = "paths";
pub const PARTLY_KEY: &str = "partly";
/// A run of fewer lines, or with fewer characters that are not white space, proves nothing.
pub const RUN_LINES_MIN: u32 = 3;
pub const RUN_CHARS_MIN: usize = 40;
/// Paths of one commit that are read.
pub const PAIR_PATHS_MAX: usize = 30;
/// The time one path of one commit may take, git and the search together.
pub const PAIR_TIME: Duration = Duration::from_secs(2);

/// One change edge of the chat: its file, the blob it left (if known), the file's size then,
/// and when it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    pub path: String,
    pub blob: Option<String>,
    pub bytes: Option<u64>,
    pub at: u64,
}

/// One `Commit touches File` edge of the history: the commit, its time (the author's), the path
/// and the blob the commit left there (`None`: no `--raw` data, or a deletion).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRow {
    pub sha: String,
    pub time: u64,
    pub path: String,
    pub blob: Option<String>,
}

/// The `carried` and `probable` commits of a chat (commit sha → word, and for a `probable` one the
/// paths it is guessed from, sorted), leaving out `made` ones:
///
/// - **carried**: some change's blob equals the commit's blob for some path (a rename is
///   found), the commit is not older than the change, the blob is not the empty file, and a
///   change of a file under [`SMALL_FILE_BYTES`] (or of unknown size) joins on its own path only;
/// - **probable**: for a changed path none of whose changes is carried, the first commit of that
///   path after its last change (a later second), within [`PROBABLE_SECS`].
pub fn produced(
    changes: &[ChangeRow],
    commits: &[CommitRow],
    made: &BTreeSet<String>,
) -> BTreeMap<String, (How, Vec<String>)> {
    let mut out: BTreeMap<String, (How, Vec<String>)> = BTreeMap::new();
    let mut carried_paths: BTreeSet<&str> = BTreeSet::new();
    for change in changes {
        let Some(blob) = change.blob.as_deref().filter(|b| *b != EMPTY_BLOB) else {
            continue;
        };
        let small = change.bytes.is_none_or(|b| b < SMALL_FILE_BYTES);
        for commit in commits {
            if commit.blob.as_deref() == Some(blob)
                && commit.time >= change.at
                && (!small || commit.path == change.path)
                && !made.contains(&commit.sha)
            {
                out.insert(commit.sha.clone(), (How::Carried, Vec::new()));
                carried_paths.insert(&change.path);
            }
        }
    }
    let mut last: BTreeMap<&str, u64> = BTreeMap::new();
    for change in changes {
        let t = last.entry(&change.path).or_insert(change.at);
        *t = (*t).max(change.at);
    }
    for (path, at) in last {
        if carried_paths.contains(path) {
            continue;
        }
        let first = (commits.iter())
            .filter(|c| c.path == path && c.time > at && c.time <= at + PROBABLE_SECS)
            .min_by(|a, b| a.time.cmp(&b.time).then(a.sha.cmp(&b.sha)));
        if let Some(c) = first
            && !made.contains(&c.sha)
        {
            let (how, paths) = (out.entry(c.sha.clone())).or_insert((How::Probable, Vec::new()));
            if *how == How::Probable {
                paths.push(path.to_owned());
            }
        }
    }
    out
}

/// The `extra` of a derived `produced` edge. `old` is the live edge's: what was read of the commit
/// stays while the guess rests on the same paths.
pub(crate) fn edge_extra(
    how: How,
    paths: &[String],
    old: Option<&serde_json::Value>,
) -> serde_json::Value {
    let mut extra = serde_json::json!({ "how": how.as_str() });
    if how == How::Probable {
        extra[PATHS_KEY] = serde_json::json!(paths);
        if let Some(old) = old
            && old[PATHS_KEY] == extra[PATHS_KEY]
            && let Some(partly) = old.get(PARTLY_KEY)
        {
            extra[PARTLY_KEY] = partly.clone();
        }
    }
    extra
}

/// What a `produced` edge's `extra` says of a commit that holds a part of the chat's lines: only a
/// `probable` one with at least one proven run.
pub fn partly(extra: &serde_json::Value) -> Option<Partly> {
    (extra["how"].as_str() == Some(How::Probable.as_str())).then_some(())?;
    serde_json::from_value::<Partly>(extra.get(PARTLY_KEY)?.clone())
        .ok()
        .filter(|p| p.runs > 0)
}

/// The paths a `probable` edge's `extra` names ([`PATHS_KEY`]).
pub fn guessed_paths(extra: &serde_json::Value) -> Vec<String> {
    serde_json::from_value(extra[PATHS_KEY].clone()).unwrap_or_default()
}

/// One `probable` commit of a chat nobody read yet ([`crate::Store::guessed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guess {
    pub session: String,
    pub sha: String,
    /// The commit's time, for the newest first.
    pub time: u64,
    pub paths: Vec<String>,
}

impl Guess {
    /// The guess of a live `produced` edge, `None` when it is another word or was read.
    pub(crate) fn of(
        ses_key: &str,
        commit_key: &str,
        time: u64,
        extra: &serde_json::Value,
    ) -> Option<Self> {
        let paths = guessed_paths(extra);
        (extra["how"].as_str() == Some(How::Probable.as_str())
            && extra.get(PARTLY_KEY).is_none()
            && !paths.is_empty())
        .then_some(Self {
            session: ses_key.strip_prefix("ses:")?.to_owned(),
            sha: commit_key.strip_prefix("commit:")?.to_owned(),
            time,
            paths,
        })
    }

    /// The newest commit first, then by id and chat: both stores give one order.
    pub(crate) fn sort(all: &mut [Self]) {
        all.sort_by(|a, b| {
            (b.time.cmp(&a.time)).then_with(|| (&a.sha, &a.session).cmp(&(&b.sha, &b.session)))
        });
    }

    /// The same edge with what was read: still `probable`, so an older build reads it as before.
    pub fn read(&self, partly: Partly, now: u64) -> NewEdge {
        let mut edge = crate::extract::det_edge(
            &format!("ses:{}", self.session),
            &format!("commit:{}", self.sha),
            Relation::Produced,
            "derive",
            crate::types::Evidence {
                session: Some(self.session.clone()),
                ..Default::default()
            },
            now,
        );
        edge.trust = How::Probable.trust();
        edge.extra = edge_extra(How::Probable, &self.paths, None);
        edge.extra[PARTLY_KEY] = serde_json::json!(partly);
        edge
    }
}

/// The first 16 hex digits of the SHA-256 of `lines`, each with trailing white space removed,
/// joined by `\n` (CHATS-IN-ONTOLOGY.md §3.3).
pub fn fingerprint(lines: &[&str]) -> String {
    let joined = (lines.iter())
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n");
    format!("{:x}", Sha256::digest(joined.as_bytes()))[..16].to_owned()
}

/// AR1: how many of a chat's `hunks` (runs of added lines, of one path) are among the `runs` of
/// lines a commit added to that path: a window of exactly the hunk's lines with its fingerprint.
/// The same hunk twice counts once, a line in two hunks once; a run too small to prove anything
/// ([`RUN_LINES_MIN`], [`RUN_CHARS_MIN`]) not at all. Past `until` the rest are not found.
pub fn matched(hunks: &[Hunk], runs: &[Vec<String>], until: Instant) -> Partly {
    let runs: Vec<Vec<&str>> = (runs.iter())
        .map(|run| run.iter().map(String::as_str).collect())
        .collect();
    let mut seen = BTreeSet::new();
    let mut lines = BTreeSet::new();
    let mut out = Partly::default();
    for h in hunks.iter().filter(|h| h.lines >= RUN_LINES_MIN) {
        let (Some(fp), n) = (h.fp.as_deref(), h.lines as usize) else {
            continue;
        };
        if !seen.insert((fp, n)) {
            continue;
        }
        let found = runs.iter().enumerate().find_map(|(r, run)| {
            (run.windows(n).enumerate())
                .take_while(|_| Instant::now() < until)
                .find(|(_, w)| fingerprint(w) == fp)
                .map(|(i, w)| {
                    let chars = w.iter().flat_map(|l| l.chars());
                    (r, i, chars.filter(|c| !c.is_whitespace()).count())
                })
        });
        match found {
            Some((_, _, chars)) if chars < RUN_CHARS_MIN => {}
            Some((r, i, _)) => {
                out.of += 1;
                out.runs += 1;
                lines.extend((i..i + n).map(|l| (r, l)));
            }
            None => out.of += 1,
        }
    }
    out.lines = lines.len() as u32;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, blob: Option<&str>, bytes: u64, at: u64) -> ChangeRow {
        ChangeRow {
            path: path.into(),
            blob: blob.map(Into::into),
            bytes: Some(bytes),
            at,
        }
    }

    fn commit(sha: &str, time: u64, path: &str, blob: Option<&str>) -> CommitRow {
        CommitRow {
            sha: sha.into(),
            time,
            path: path.into(),
            blob: blob.map(Into::into),
        }
    }

    fn words(changes: &[ChangeRow], commits: &[CommitRow]) -> Vec<(String, How)> {
        produced(changes, commits, &BTreeSet::new())
            .into_iter()
            .map(|(sha, (how, _))| (sha, how))
            .collect()
    }

    #[test]
    fn a_blob_match_is_carried_whatever_the_path() {
        let changes = [change("a.rs", Some("b1"), 500, 100)];
        let commits = [commit("c1", 200, "moved/a.rs", Some("b1"))];
        assert_eq!(words(&changes, &commits), [("c1".into(), How::Carried)]);
    }

    #[test]
    fn an_older_commit_the_empty_file_and_a_small_file_elsewhere_are_not_carried() {
        // The file put back as last month's commit had it.
        let old = [change("a.rs", Some("b1"), 500, 100)];
        assert!(words(&old, &[commit("c0", 50, "a.rs", Some("b1"))]).is_empty());
        let empty = [change("x/__init__.py", Some(EMPTY_BLOB), 0, 100)];
        assert!(
            words(
                &empty,
                &[commit("c1", 200, "y/__init__.py", Some(EMPTY_BLOB))]
            )
            .is_empty()
        );
        let small = [change("x/VERSION", Some("b2"), 6, 100)];
        assert!(words(&small, &[commit("c2", 200, "y/VERSION", Some("b2"))]).is_empty());
        assert_eq!(
            words(&small, &[commit("c3", 200, "x/VERSION", Some("b2"))]),
            [("c3".into(), How::Carried)]
        );
    }

    #[test]
    fn the_first_later_commit_of_the_path_within_14_days_is_probable() {
        let changes = [
            change("a.rs", Some("b1"), 500, 100),
            change("a.rs", None, 500, 150),
        ];
        let commits = [
            commit("early", 120, "a.rs", Some("zz")),
            commit("first", 160, "a.rs", Some("other")),
            commit("second", 170, "a.rs", Some("other2")),
        ];
        assert_eq!(words(&changes, &commits), [("first".into(), How::Probable)]);
        let late = [commit("late", 150 + PROBABLE_SECS + 1, "a.rs", None)];
        assert!(words(&changes, &late).is_empty());
    }

    #[test]
    fn made_commits_are_left_alone() {
        let changes = [change("a.rs", Some("b1"), 500, 100)];
        let commits = [commit("c1", 200, "a.rs", Some("b1"))];
        let made: BTreeSet<String> = ["c1".to_owned()].into();
        assert!(produced(&changes, &commits, &made).is_empty());
    }
}
