//! The team repository's own clock (T48A; docs/bugs/T48-003, T48-005, T48-010, T48-014): the
//! commit graph of the default branch as fetched. Every time a file states (`built_at`,
//! `created`, a line's `at`) is written by its signer; the commits that hold a signature are not
//! chosen that way: their place in the graph is fixed by their parents' ids. A signed record is
//! known by its signature's bytes (a blob id), whatever path holds it, and exists from every
//! commit that introduced that blob: a later re-commit, removal and re-add, rename or merge adds
//! commits but never removes the first one. A window (a key's `until`, a member's `left`, a key
//! the forge stopped listing) ends at a commit, and a record is inside it when one of its
//! commits is that commit or one of its ancestors.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

/// The file in the clone's git directory that holds the last log read, after its head's id.
const CACHE_FILE: &str = "hae-history";

/// A commit's place: 0 is the oldest, in git's topological order, so an ancestor always has a
/// lower place than its descendants (commits on parallel branches are ordered by git's walk).
pub(crate) type At = usize;

pub(crate) struct History {
    commits: Vec<String>,
    index: HashMap<String, At>,
    parents: Vec<Vec<At>>,
    /// Per path, newest first: the commit and the blob it left there (`None`: removed).
    changes: HashMap<String, Vec<(At, Option<String>)>>,
    /// Per blob, every commit that wrote it at any path, oldest first.
    intros: HashMap<String, Vec<At>>,
    ancestors: RefCell<HashMap<At, Rc<Vec<bool>>>>,
}

impl History {
    /// The history of `head` in the clone, cached by commit id in the clone's git directory: the
    /// cached log when `head` is its commit, else `git log` of the commits since it (the clone
    /// moves forward, `--ff-only`) before it, else one whole `git log`.
    pub(crate) fn load(clone: &Path, head: &str) -> crate::Result<History> {
        let cache = clone.join(".git").join(CACHE_FILE);
        let cached = std::fs::read(&cache).ok().and_then(|b| {
            let nl = b.iter().position(|c| *c == b'\n')?;
            let sha = String::from_utf8(b[..nl].to_vec()).ok()?;
            Some((sha, b[nl + 1..].to_vec()))
        });
        let hex = |s: &str| s.len() >= 40 && s.chars().all(|c| c.is_ascii_hexdigit());
        let out = match cached {
            Some((sha, log)) if sha == head => return Ok(Self::parse(&log)),
            Some((sha, log))
                if hex(&sha) && hex(head) && crate::repo::is_ancestor(clone, &sha, head) =>
            {
                let mut out = crate::repo::log(clone, &format!("{sha}..{head}"))?;
                out.extend(log);
                out
            }
            _ => crate::repo::log(clone, head)?,
        };
        let mut file = format!("{head}\n").into_bytes();
        file.extend(&out);
        // A cache: a failed write costs the next sync one whole `git log`.
        let _ = std::fs::write(&cache, file);
        Ok(Self::parse(&out))
    }

    /// [`crate::repo::Git::Log`]'s output: `\0<sha> <parents>` per commit, newest first, then its
    /// raw lines `:<modes> <blobs> <status>\t<path>` (a merge: one more `:`, mode and blob per
    /// parent; the last blob is the result).
    pub(crate) fn parse(out: &[u8]) -> History {
        let text = String::from_utf8_lossy(out);
        let mut listed: Vec<(String, Vec<String>)> = Vec::new();
        let mut raw: Vec<(usize, String, Option<String>)> = Vec::new();
        for line in text.lines() {
            if let Some(header) = line.strip_prefix('\0') {
                let mut words = header.split(' ').filter(|w| !w.is_empty());
                if let Some(sha) = words.next() {
                    listed.push((sha.to_owned(), words.map(str::to_owned).collect()));
                }
            } else if let Some(rest) = line.strip_prefix(':')
                && !listed.is_empty()
                && let Some((meta, path)) = rest.split_once('\t')
            {
                let parents = 1 + meta.chars().take_while(|c| *c == ':').count();
                let words: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
                let Some(blob) = words.get(2 * parents + 1) else {
                    continue;
                };
                let blob = (!blob.chars().all(|c| c == '0')).then(|| (*blob).to_owned());
                raw.push((listed.len() - 1, path.to_owned(), blob));
            }
        }
        let n = listed.len();
        let at = |newest_first: usize| n - 1 - newest_first;
        let index: HashMap<String, At> = (listed.iter().enumerate())
            .map(|(i, (sha, _))| (sha.clone(), at(i)))
            .collect();
        let mut commits = vec![String::new(); n];
        let mut parents = vec![Vec::new(); n];
        for (i, (sha, ps)) in listed.into_iter().enumerate() {
            parents[at(i)] = ps.iter().filter_map(|p| index.get(p).copied()).collect();
            commits[at(i)] = sha;
        }
        let mut changes: HashMap<String, Vec<(At, Option<String>)>> = HashMap::new();
        let mut intros: HashMap<String, Vec<At>> = HashMap::new();
        for (i, path, blob) in raw {
            if let Some(blob) = &blob {
                intros.entry(blob.clone()).or_default().push(at(i));
            }
            changes.entry(path).or_default().push((at(i), blob));
        }
        for list in intros.values_mut() {
            list.sort_unstable();
            list.dedup();
        }
        History {
            commits,
            index,
            parents,
            changes,
            intros,
            ancestors: RefCell::default(),
        }
    }

    pub(crate) fn sha(&self, at: At) -> &str {
        self.commits.get(at).map_or("", String::as_str)
    }

    pub(crate) fn at_of(&self, sha: &str) -> Option<At> {
        self.index.get(sha).copied()
    }

    /// Every commit that wrote `blob` at any path, oldest first: when a record with these bytes
    /// exists (T48-014).
    pub(crate) fn intros(&self, blob: &str) -> &[At] {
        self.intros.get(blob).map_or(&[], Vec::as_slice)
    }

    /// Every commit that gave `path` new bytes, oldest first.
    pub(crate) fn versions(&self, path: &str) -> Vec<At> {
        let mut out: Vec<At> = (self.changes.get(path).into_iter().flatten())
            .filter(|(_, b)| b.is_some())
            .map(|(at, _)| *at)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// A commit with more than one parent: the history is not linear (T48-019).
    pub(crate) fn merges(&self) -> bool {
        self.parents.iter().any(|p| p.len() > 1)
    }

    /// Every path the history ever held.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &String> {
        self.changes.keys()
    }

    /// A record that exists from the commits `file` existed at every commit of `end`: inside a
    /// window that the commits `end` closed (a statement re-added on a branch forked earlier
    /// closes the window there too: on parallel branches the window fails closed).
    pub(crate) fn held(&self, file: &[At], end: &[At]) -> bool {
        !end.is_empty() && (end.iter()).all(|e| file.iter().any(|f| self.before(*f, *e)))
    }

    /// `a` is `end` or one of its ancestors.
    pub(crate) fn before(&self, a: At, end: At) -> bool {
        if a == end {
            return true;
        }
        if a > end || end >= self.commits.len() {
            return false;
        }
        let seen = self.ancestors_of(end);
        seen.get(a).copied().unwrap_or(false)
    }

    fn ancestors_of(&self, end: At) -> Rc<Vec<bool>> {
        if let Some(seen) = self.ancestors.borrow().get(&end) {
            return seen.clone();
        }
        let mut seen = vec![false; self.commits.len()];
        let mut todo = vec![end];
        while let Some(c) = todo.pop() {
            if !std::mem::replace(&mut seen[c], true) {
                todo.extend(self.parents[c].iter().copied());
            }
        }
        let seen = Rc::new(seen);
        self.ancestors.borrow_mut().insert(end, seen.clone());
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@e",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// The cached log read forward (and after the clone moved back) is the whole log.
    #[test]
    fn the_cache_reads_only_new_commits_and_matches_a_whole_log() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "main"]);
        let commit = |name: &str| {
            std::fs::write(dir.join(name), name).unwrap();
            git(dir, &["add", "-A"]);
            git(dir, &["commit", "-q", "-m", name]);
            git(dir, &["rev-parse", "HEAD"])
        };
        let whole = |head: &str| History::parse(&crate::repo::log(dir, head).unwrap());
        let same = |a: &History, b: &History| a.commits == b.commits && a.parents == b.parents;
        let first = commit("a");
        assert!(same(&History::load(dir, &first).unwrap(), &whole(&first)));
        commit("b");
        let third = commit("c");
        let cached = History::load(dir, &third).unwrap();
        assert!(same(&cached, &whole(&third)) && cached.intros.len() == 3);
        // Moved back (a dropped commit): not an ancestor, read whole again.
        git(dir, &["reset", "-q", "--hard", &first]);
        let back = commit("d");
        assert!(same(&History::load(dir, &back).unwrap(), &whole(&back)));
    }

    const Z: &str = "0000000000000000000000000000000000000000";

    /// `r` → `a` (adds x) and `s` (side: adds y), merged by `m`; then `d` removes x.
    #[test]
    fn ancestry_versions_and_removals() {
        let out = format!(
            "\0d m\n\n:100644 000000 bx {Z} D\tx\n\
             \0m a s\n\n\
             \0s r\n\n:000000 100644 {Z} by A\ty\n\
             \0a r\n\n:000000 100644 {Z} bx A\tx\n\
             \0r \n\n:000000 100644 {Z} b0 A\tx\n"
        );
        let h = History::parse(out.as_bytes());
        let at = |s: &str| h.at_of(s).unwrap();
        assert_eq!(at("d"), 4);
        assert!(h.before(at("r"), at("a")) && h.before(at("s"), at("m")));
        assert!(!h.before(at("s"), at("a")) && !h.before(at("a"), at("s")));
        assert!(!h.before(at("m"), at("a")));
        assert_eq!(h.intros("bx"), [at("a")]);
        assert_eq!(h.intros("by"), [at("s")]);
        assert_eq!(h.versions("x"), vec![at("r"), at("a")]);
        // `s` is outside a window that ended at `a`, `r` inside it; either end holds `r`.
        assert!(!h.held(&[at("s")], &[at("a")]) && h.held(&[at("s"), at("r")], &[at("a")]));
        // A window closed at `a` and again at `s` holds only what both hold.
        assert!(
            h.held(&[at("r")], &[at("a"), at("s")]) && !h.held(&[at("a")], &[at("a"), at("s")])
        );
    }
}
