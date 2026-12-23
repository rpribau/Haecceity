//! CH2 (docs/design/CHATS-IN-ONTOLOGY.md §4.1, `[A7]`): which commits hold a chat's work. One
//! pure join both stores run for `Derive::Produced`, so the SQLite store and the reference
//! `MemStore` cannot disagree. `made` is not decided here: it is the journal's `head` line
//! (`Observation::Head`), a fact of the turn, never recomputed.

use crate::types::How;
use std::collections::{BTreeMap, BTreeSet};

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

/// The `carried` and `probable` commits of a chat (commit sha → word), leaving out `made` ones:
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
) -> BTreeMap<String, How> {
    let mut out: BTreeMap<String, How> = BTreeMap::new();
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
                out.insert(commit.sha.clone(), How::Carried);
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
            out.entry(c.sha.clone()).or_insert(How::Probable);
        }
    }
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
