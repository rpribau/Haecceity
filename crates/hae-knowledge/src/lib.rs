//! The knowledge core (docs/design/KNOWLEDGE-CORE.md): a provenance-first graph with an ontology
//! over the project and the conversations. This crate knows nothing about the engine, the TUI or
//! the wire. Owner of this file: KC0b, FROZEN during the wave (each module's owner is in
//! KNOWLEDGE-CORE.md §13.1).

pub mod extract;
pub mod fake;
pub mod folder;
pub mod journal;
pub mod map;
pub mod mem;
pub mod model;
pub mod observe;
pub mod prov;
pub mod query;
pub mod registry;
pub mod safe_git;
pub mod sqlite;
pub mod store;
pub mod types;
pub mod words;

pub use extract::{
    ExtractConfig, Language, extract_files, extract_memory, extract_project, home_or_above,
};
pub use fake::FakeTier;
pub use folder::{FolderChange, FolderFacts};
pub use map::{MapFacts, map_block};
pub use mem::MemStore;
pub use model::{
    Budget, CallSummary, ModelInput, ModelOutput, ModelTier, parse_output, should_run,
};
pub use observe::{Observation, observe, observe_with};
pub use query::{
    Answer, Found, Group, Link, More, NodeRef, Opened, Overview, PathAnswer, Query, Recent, Record,
    RecordFile, Scope, Seeds, Team,
};
pub use sqlite::SqliteStore;
pub use store::{EXPIRED_KEEP_DAYS, PURGE_PASS_LIMIT, Store, expired_cutoff};
pub use types::*;

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Where a project's store lives: `<data_dir>/knowledge/<16 hex of sha256(canonical root)>/`.
/// No config key names it (a project layer cannot move it, §4.1).
pub fn store_dir(data_dir: &Path, project_root: &Path) -> PathBuf {
    let root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let hash = format!("{:x}", Sha256::digest(root.to_string_lossy().as_bytes()));
    knowledge_dir(data_dir).join(&hash[..16])
}

/// A git remote as a repository id `<host>/<owner>/<name>` (docs/design/KNOWLEDGE-CORE-2.md
/// §3.1, §3.2, audit F19; TK0): the scheme, credentials and port removed, the host lower-cased,
/// a trailing `/` and `.git` removed; the scp form `git@host:owner/name.git` reads the same as
/// `https://host/owner/name`. A `file://` URL or a local path is `file/<path>`. `None` for a
/// remote with no host or no path. Used for `Repository` keys (`repo:<id>`, TK1) and the team
/// hash (`hae_team::team_hash`, TK2): one rule, so every member names a repository alike.
pub fn normalize_remote(remote: &str) -> Option<String> {
    let remote = remote.trim();
    let (host, path) = if let Some((scheme, rest)) = remote.split_once("://") {
        if scheme.eq_ignore_ascii_case("file") {
            ("file".to_owned(), rest)
        } else {
            let (authority, path) = rest.split_once('/')?;
            let host = authority.rsplit('@').next().unwrap_or(authority);
            (
                host.split(':').next().unwrap_or(host).to_ascii_lowercase(),
                path,
            )
        }
    } else if remote.starts_with('/') {
        ("file".to_owned(), remote)
    } else {
        // scp form: [user@]host:path
        let (authority, path) = remote.split_once(':')?;
        if authority.contains('/') {
            return None;
        }
        let host = authority.rsplit('@').next().unwrap_or(authority);
        (host.to_ascii_lowercase(), path)
    };
    let path = path.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    (!host.is_empty() && !path.is_empty()).then(|| format!("{host}/{path}"))
}

/// `repo:<repo id>` of a remote (§3.2), when it normalises.
pub fn repo_key(remote: &str) -> Option<String> {
    normalize_remote(remote).map(|id| format!("repo:{id}"))
}

/// `<data_dir>/knowledge`: the folder the `knowledge_file` forced ask protects (§8.4).
pub fn knowledge_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("knowledge")
}

/// `true` when `path` (absolute) is inside `<data_dir>/knowledge`, compared lexically after
/// removing `.` and `..` components (the caller canonicalises what it can, as for `memory_file`).
pub fn is_store_path(data_dir: &Path, path: &Path) -> bool {
    normal(path).starts_with(normal(&knowledge_dir(data_dir)))
}

/// `path` with `.` and `..` components removed, lexically.
pub(crate) fn normal(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_dir_is_sixteen_hex_under_knowledge() {
        let dir = store_dir(Path::new("/data"), Path::new("/nonexistent/project"));
        let name = dir.file_name().unwrap().to_str().unwrap();
        assert_eq!(dir.parent().unwrap(), Path::new("/data/knowledge"));
        assert_eq!(name.len(), 16);
        assert!(name.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(
            dir,
            store_dir(Path::new("/data"), Path::new("/nonexistent/other"))
        );
    }

    #[test]
    fn remotes_normalise_to_one_repository_id() {
        for remote in [
            "https://github.com/Acme/billing.git",
            "https://alice:tok@GitHub.com/Acme/billing",
            "http://github.com:443/Acme/billing/",
            "ssh://git@github.com:22/Acme/billing.git",
            "git@github.com:Acme/billing.git",
            "  git@GITHUB.COM:Acme/billing  ",
        ] {
            assert_eq!(
                normalize_remote(remote).as_deref(),
                Some("github.com/Acme/billing"),
                "{remote}"
            );
        }
        assert_eq!(
            repo_key("https://dev.azure.com/org/project/_git/repo").as_deref(),
            Some("repo:dev.azure.com/org/project/_git/repo")
        );
        assert_eq!(
            normalize_remote("file:///srv/git/team.git").as_deref(),
            Some("file/srv/git/team")
        );
        assert_eq!(
            normalize_remote("/srv/git/team.git").as_deref(),
            Some("file/srv/git/team")
        );
        for bad in [
            "",
            "https://github.com",
            "github.com",
            "./relative/path",
            "git@host:",
        ] {
            assert_eq!(normalize_remote(bad), None, "{bad}");
        }
    }

    #[test]
    fn store_paths() {
        let data = Path::new("/data");
        assert!(is_store_path(
            data,
            Path::new("/data/knowledge/abc/core.sqlite")
        ));
        assert!(is_store_path(data, Path::new("/data/x/../knowledge/abc")));
        assert!(!is_store_path(
            data,
            Path::new("/data/knowledge/../memory/MEMORY.md")
        ));
        assert!(!is_store_path(data, Path::new("/data/knowledgeX")));
    }
}
