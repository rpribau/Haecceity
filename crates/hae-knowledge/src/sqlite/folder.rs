//! `files_under` and `folder_facts` (docs/design/ATTACH-STEER-IMAGES.md §6, `[A22]`; AT3b): ranges
//! of the unique indexes on a path and a key. The rows of a large folder are read one by one with
//! the deadline checked between them, so the reader connection is never held long after it.

use super::{NODE_COLS, Sql, node_by_id, node_row, u};
use crate::folder::{Collected, FolderFacts, PACKAGES, PER_DOCUMENT, pick_documents};
use crate::folder::{HEADINGS, is_heading_of};
use crate::types::Node;
use rusqlite::{Connection, params};
use std::time::Instant;

/// The keys `<prefix><path>` of what is below `dir`: from the first (included) to the last (not).
/// `0` follows `/` and `;` follows `:`.
fn range(prefix: &str, dir: &str) -> (String, String) {
    if dir.is_empty() {
        let end = match prefix.strip_suffix(':') {
            Some(p) => format!("{p};"),
            None => "\u{10FFFF}".to_owned(),
        };
        return (prefix.to_owned(), end);
    }
    (format!("{prefix}{dir}/"), format!("{prefix}{dir}0"))
}

pub(super) fn files_under(c: &Connection, dir: &str) -> Sql<Vec<(String, u64)>> {
    let (from, to) = range("", dir);
    c.prepare_cached(
        "SELECT path, bytes FROM files WHERE path >= ?1 AND path < ?2 AND expired_at IS NULL \
         ORDER BY path",
    )?
    .query_map([from, to], |r| {
        Ok((r.get(0)?, u(r.get(1)?).unwrap_or_default()))
    })?
    .collect()
}

pub(super) fn folder_facts(
    c: &Connection,
    dir: &str,
    deadline: Instant,
) -> Sql<Option<FolderFacts>> {
    let late = || Instant::now() >= deadline;
    if late() {
        return Ok(None);
    }
    let (from, to) = range("pkg:", dir);
    let packages: Vec<Node> = c
        .prepare_cached(&format!(
            "SELECT {NODE_COLS} FROM nodes WHERE (key = ?1 OR (key >= ?2 AND key < ?3)) \
             AND kind = 'package' AND valid_to IS NULL ORDER BY key LIMIT {PACKAGES}"
        ))?
        .query_map(params![format!("pkg:{dir}"), from, to], node_row)?
        .collect::<Sql<_>>()?;

    let (from, to) = range("doc:", dir);
    let documents: Vec<(String, String)> = c
        .prepare_cached(
            "SELECT evidence_path, label FROM nodes WHERE key >= ?1 AND key < ?2 \
             AND kind = 'document' AND valid_to IS NULL AND evidence_path IS NOT NULL",
        )?
        .query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Sql<_>>()?;
    let mut headings: Vec<Node> = Vec::new();
    let mut of_doc = c.prepare_cached(&format!(
        "SELECT {NODE_COLS} FROM nodes WHERE evidence_path = ?1 AND kind = 'heading' \
         AND valid_to IS NULL ORDER BY evidence_start LIMIT {}",
        PER_DOCUMENT + 1
    ))?;
    for (path, title) in pick_documents(documents) {
        if late() {
            return Ok(None);
        }
        let found = of_doc
            .query_map([&path], node_row)?
            .collect::<Sql<Vec<_>>>()?;
        headings.extend(
            found
                .into_iter()
                .filter(|n| is_heading_of(n, &path, &title))
                .take(PER_DOCUMENT),
        );
    }
    headings.truncate(HEADINGS);

    let mut got = Collected::default();
    let mut touches = c.prepare_cached(
        "SELECT src, valid_from, evidence_session <> '', extra LIKE '%\"change\"%' FROM edges \
         WHERE dst = ?1 AND relation = 'touches' AND valid_to IS NULL",
    )?;
    let mut files = c.prepare_cached(
        "SELECT id, (SELECT count(*) FROM edges WHERE src = n.id AND valid_to IS NULL) \
         + (SELECT count(*) FROM edges WHERE dst = n.id AND valid_to IS NULL) \
         FROM nodes n WHERE key >= ?1 AND key < ?2 AND kind = 'file' AND valid_to IS NULL \
         ORDER BY key",
    )?;
    let (from, to) = range("file:", dir);
    let mut rows = files.query([from, to])?;
    while let Some(row) = rows.next()? {
        if late() {
            return Ok(None);
        }
        let id: i64 = row.get(0)?;
        got.file(id, row.get::<_, i64>(1)?.max(0) as u64);
        let mut edges = touches.query([id])?;
        while let Some(e) = edges.next()? {
            let at = u(e.get(1)?).unwrap_or_default();
            got.touched(e.get(0)?, at, e.get(2)?, e.get(3)?);
        }
    }
    let node = |id| Ok(node_by_id(c, id)?.filter(Node::live));
    got.facts(packages, headings, node).map(Some)
}
