//! What the map says of one folder (docs/design/ATTACH-STEER-IMAGES.md §6.3, `[A22]`; AT3b): the
//! types of [`crate::Store::folder_facts`] and the picking both stores share.

use crate::types::{Node, NodeKind};

/// The files named as most connected, the headings, the last changes and the packages, at most.
pub const CONNECTED: usize = 12;
pub const HEADINGS: usize = 10;
pub const CHANGES: usize = 5;
pub const PACKAGES: usize = 10;
/// Headings of one document, so one long document does not fill the list.
pub const PER_DOCUMENT: usize = 2;

const DAY: u64 = 86_400;

/// Every node is as stored: the caller cleans each string before a model sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderFacts {
    /// The packages whose manifest is in the folder, by key.
    pub packages: Vec<Node>,
    /// The files with the most live edges, and how many.
    pub connected: Vec<(Node, u64)>,
    /// Headings of the documents nearest the folder; `evidence.path` is the document.
    pub headings: Vec<Node>,
    /// Newest first.
    pub changes: Vec<FolderChange>,
}

/// A commit that touched the folder, or (`commit` is `None`) a day on which a chat changed it:
/// never which chat.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderChange {
    pub at: u64,
    pub commit: Option<Node>,
}

/// `path` is below the folder `dir` (`""`: the project).
pub fn below(path: &str, dir: &str) -> bool {
    dir.is_empty() || (path.strip_prefix(dir)).is_some_and(|rest| rest.starts_with('/'))
}

/// The ten documents `(path, title)` whose headings are shown: the nearest to the folder first.
pub(crate) fn pick_documents(mut found: Vec<(String, String)>) -> Vec<(String, String)> {
    found.sort_by(|a, b| {
        let depth = |p: &str| p.matches('/').count();
        (depth(&a.0), &a.0).cmp(&(depth(&b.0), &b.0))
    });
    found.truncate(HEADINGS);
    found
}

/// A heading of the document, less the one that is its title.
pub(crate) fn is_heading_of(n: &Node, path: &str, title: &str) -> bool {
    n.kind == NodeKind::Heading && n.evidence.path.as_deref() == Some(path) && n.label != title
}

#[derive(Clone, Copy, PartialEq)]
enum Change {
    Commit(i64),
    ChatOn(u64),
}

/// The best files and the newest changes seen so far, by node id: a folder of any size costs a
/// few entries. Files come by key, so that ties keep the first.
#[derive(Default)]
pub(crate) struct Collected {
    files: Vec<(u64, i64)>,
    changes: Vec<(u64, Change)>,
}

impl Collected {
    pub(crate) fn file(&mut self, id: i64, links: u64) {
        if self.files.len() == CONNECTED && self.files[CONNECTED - 1].0 >= links {
            return;
        }
        let at = self.files.partition_point(|(n, _)| *n >= links);
        self.files.insert(at, (links, id));
        self.files.truncate(CONNECTED);
    }

    /// One `touches` edge into a file. `chat`: a chat's call, a change only when `changed` (a read
    /// touches too).
    pub(crate) fn touched(&mut self, src: i64, at: u64, chat: bool, changed: bool) {
        let what = match (chat, changed) {
            (true, false) => return,
            (true, true) => Change::ChatOn(at / DAY),
            (false, _) => Change::Commit(src),
        };
        if let Some(i) = self.changes.iter().position(|(_, c)| *c == what) {
            if self.changes[i].0 >= at {
                return;
            }
            self.changes.remove(i);
        }
        let i = self.changes.partition_point(|(t, _)| *t >= at);
        self.changes.insert(i, (at, what));
        self.changes.truncate(CHANGES);
    }

    /// The nodes behind the ids, read once each.
    pub(crate) fn facts<E>(
        self,
        packages: Vec<Node>,
        headings: Vec<Node>,
        node: impl Fn(i64) -> Result<Option<Node>, E>,
    ) -> Result<FolderFacts, E> {
        let mut out = FolderFacts {
            packages,
            headings,
            ..FolderFacts::default()
        };
        for (links, id) in self.files {
            out.connected.extend(node(id)?.map(|n| (n, links)));
        }
        for (at, what) in self.changes {
            let commit = match what {
                Change::ChatOn(_) => None,
                Change::Commit(id) => match node(id)?.filter(|n| n.kind == NodeKind::Commit) {
                    None => continue,
                    commit => commit,
                },
            };
            out.changes.push(FolderChange { at, commit });
        }
        Ok(out)
    }
}
