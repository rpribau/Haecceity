//! The Sentinel → Haecceity rename (`docs/design/notes/RENAME.md`): the old names still work for
//! one release. Remove this module, its callers and its tests in the release after 0.3.
//!
//! - The user directories `…/sentinel` (config, data, state) and `…/share/sentinel-search` move
//!   once to the `hae` ones when those do not exist yet; `sentinel.json(c)` in the moved config
//!   directory becomes `hae.json(c)`.
//! - A project's `.sentinel/` folder and `sentinel.json(c)` files are read where the new ones are
//!   missing (never renamed: they are someone's repository), with a notice.
//! - `SENTINEL_*` variables are read as `HAE_*` (the `HAE_*` one wins), with a notice.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The project folder before the rename.
pub const OLD_FOLDER: &str = ".sentinel";
/// The config file names before the rename, in load order.
pub const OLD_CONFIG_FILES: [&str; 2] = ["sentinel.json", "sentinel.jsonc"];
const OLD_DIR: &str = "sentinel";
const OLD_ENV_PREFIX: &str = "SENTINEL_";
const ENV_PREFIX: &str = "HAE_";

/// `dir/rel` for a project-relative `rel`; a `rel` under `.hae/` that is missing there while
/// `.sentinel/` has it is read from `.sentinel/` (per file or folder, so a new `.hae/learned.md`
/// does not hide the old agents).
pub fn project_path(dir: &Path, rel: &str) -> PathBuf {
    let new = dir.join(rel);
    match rel.strip_prefix(".hae/") {
        Some(rest) if new.symlink_metadata().is_err() => {
            let old = dir.join(OLD_FOLDER).join(rest);
            if old.symlink_metadata().is_ok() {
                old
            } else {
                new
            }
        }
        _ => new,
    }
}

/// The old config files in `dir` that exist, read only when `dir` has no `hae.json(c)`.
pub(crate) fn old_config_files(dir: &Path) -> Vec<PathBuf> {
    OLD_CONFIG_FILES
        .iter()
        .map(|name| dir.join(name))
        .filter(|path| path.is_file())
        .collect()
}

/// The notice for a project directory that is read under its old names, if any.
pub(crate) fn project_notice(dir: &Path, shown: &str, old_files: bool) -> Option<String> {
    let folder = dir.join(OLD_FOLDER).is_dir();
    let what = match (folder, old_files) {
        (true, true) => ".sentinel/ (where .hae/ lacks a file) and sentinel.json(c) are",
        (true, false) => ".sentinel/ (where .hae/ lacks a file) is",
        (false, true) => "sentinel.json(c) is",
        (false, false) => return None,
    };
    let shown = if shown.is_empty() { "." } else { shown };
    Some(format!(
        "{shown}: {what} read under the old name for this release; rename to .hae/ and hae.jsonc"
    ))
}

/// Moves the old user directories to the new ones (see the module). Returns one line per move or
/// failure, for the caller to say once. Never overwrites: a new directory that exists wins, and
/// the old one is left alone.
pub fn migrate_user_dirs() -> Vec<String> {
    migrate_dirs([crate::config_dir(), crate::data_dir(), crate::state_dir()])
}

/// The old name and the new one of each user directory the migration moves.
fn dir_pairs(new_dirs: &[Option<PathBuf>; 3]) -> Vec<(PathBuf, PathBuf)> {
    let mut pairs: Vec<(PathBuf, PathBuf)> = new_dirs
        .iter()
        .flatten()
        .filter_map(|new| Some((new.parent()?.join(OLD_DIR), new.clone())))
        .collect();
    // The search server's data, next to the data directory.
    if let Some(data) = new_dirs[1].as_deref().and_then(Path::parent) {
        pairs.push((data.join("sentinel-search"), data.join("hae-search")));
    }
    pairs
}

/// T60-003: the old names the migration would promote to the person's folders. The isolation of
/// the agent's commands keeps them read-only (`hae_core::isolation`), so nothing a command made
/// there can be moved into the person's config, data or state folder at the next start.
pub fn old_user_dirs(config: &Path, data: &Path, state: &Path) -> Vec<PathBuf> {
    let new_dirs = [config, data, state].map(|d| Some(d.to_owned()));
    dir_pairs(&new_dirs)
        .into_iter()
        .map(|(old, _)| old)
        .collect()
}

/// `new_dirs`: the config, data and state directories.
fn migrate_dirs(new_dirs: [Option<PathBuf>; 3]) -> Vec<String> {
    let mut said = Vec::new();
    for (old, new) in dir_pairs(&new_dirs) {
        if new.symlink_metadata().is_ok() || !old.is_dir() {
            continue;
        }
        // Same parent, so one rename: atomic, and every file keeps its mode (tokens are 0600).
        match std::fs::rename(&old, &new) {
            Ok(()) => said.push(format!(
                "hae: moved {} to {} (Sentinel is now Haecceity)",
                old.display(),
                new.display()
            )),
            Err(e) => said.push(format!(
                "hae: could not move {} to {}: {e}",
                old.display(),
                new.display()
            )),
        }
    }
    // The config files inside the moved config directory.
    if let Some(config) = &new_dirs[0] {
        for (old, new) in OLD_CONFIG_FILES.iter().zip(["hae.json", "hae.jsonc"]) {
            let (old, new) = (config.join(old), config.join(new));
            if old.is_file() && new.symlink_metadata().is_err() {
                match std::fs::rename(&old, &new) {
                    Ok(()) => said.push(format!(
                        "hae: renamed {} to {}",
                        old.display(),
                        new.display()
                    )),
                    Err(e) => said.push(format!(
                        "hae: could not rename {} to {}: {e}",
                        old.display(),
                        new.display()
                    )),
                }
            }
        }
    }
    said
}

/// The process environment as text, each `SENTINEL_*` variable also under its `HAE_*` name
/// unless that one is set (the `HAE_*` one wins). Every reader of the binary's own variables
/// (`HAE_CONFIG`, `HAE_CONFIG_CONTENT`, `HAE_CLAUDE_*`, `HAE_LOG`) goes through this map.
pub fn process_env() -> BTreeMap<String, String> {
    let mut env = with_new_names(
        std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
    );
    if cfg!(debug_assertions) && borrowed_home(env.get("HOME")) {
        env.entry("HAE_NO_REAL_CLAUDE".into())
            .or_insert_with(|| "1".into());
    }
    env
}

/// T117-003: whether `home` is not the home folder the system has for this account (or there is
/// none): a test's or a probe's. A debug build then starts no real `claude` (the guard of
/// `hae_provider`, `setup::NO_REAL_CLAUDE_ENV`), whatever a launcher cleared; a release build,
/// the one people run, is never touched.
fn borrowed_home(home: Option<&String>) -> bool {
    #[cfg(unix)]
    {
        let account = nix::unistd::User::from_uid(nix::unistd::Uid::current())
            .ok()
            .flatten()
            .and_then(|user| user.dir.canonicalize().ok());
        let home = home.and_then(|h| std::path::Path::new(h).canonicalize().ok());
        home.is_none() || home != account
    }
    #[cfg(not(unix))]
    {
        home.is_none()
    }
}

fn with_new_names(vars: impl IntoIterator<Item = (String, String)>) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = vars.into_iter().collect();
    let renamed: Vec<(String, String)> = env
        .iter()
        .filter_map(|(k, v)| {
            let new = format!("{ENV_PREFIX}{}", k.strip_prefix(OLD_ENV_PREFIX)?);
            (!env.contains_key(&new)).then(|| (new, v.clone()))
        })
        .collect();
    env.extend(renamed);
    env
}

/// The notice for the `SENTINEL_*` variables in `names` (the process's), if any.
pub fn env_notice<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> Option<String> {
    let mut old: Vec<String> = names
        .into_iter()
        .filter(|n| n.as_ref().starts_with(OLD_ENV_PREFIX))
        .map(|n| n.as_ref().to_owned())
        .collect();
    old.sort();
    (!old.is_empty()).then(|| {
        format!(
            "hae: {} read as HAE_* for this release (a HAE_* variable that is set wins); rename them",
            old.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// T60-003: the names the isolation keeps read-only are the ones the migration moves.
    #[test]
    fn the_old_names_are_the_ones_the_migration_moves() {
        let old = old_user_dirs(
            Path::new("/h/.config/hae"),
            Path::new("/h/.local/share/hae"),
            Path::new("/h/.local/state/hae"),
        );
        let old: Vec<&str> = old.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(
            old,
            [
                "/h/.config/sentinel",
                "/h/.local/share/sentinel",
                "/h/.local/state/sentinel",
                "/h/.local/share/sentinel-search"
            ]
        );
    }

    #[test]
    fn old_dirs_move_once_with_their_files_and_modes() {
        let tmp = tempfile::tempdir().unwrap();
        let (config, data, state) = (
            tmp.path().join(".config"),
            tmp.path().join(".local/share"),
            tmp.path().join(".local/state"),
        );
        for base in [&config, &data, &state] {
            std::fs::create_dir_all(base.join("sentinel")).unwrap();
        }
        std::fs::write(config.join("sentinel/sentinel.jsonc"), "{}").unwrap();
        std::fs::write(config.join("sentinel/mcp.json"), "{}").unwrap();
        std::fs::create_dir_all(data.join("sentinel/knowledge/0123456789abcdef")).unwrap();
        std::fs::create_dir_all(data.join("sentinel/sessions")).unwrap();
        std::fs::create_dir_all(data.join("sentinel/memory")).unwrap();
        std::fs::create_dir_all(data.join("sentinel-search")).unwrap();
        let token = data.join("sentinel/forge-token.json");
        std::fs::write(&token, "secret").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        std::fs::create_dir_all(state.join("sentinel/trust")).unwrap();
        let new = [
            Some(config.join("hae")),
            Some(data.join("hae")),
            Some(state.join("hae")),
        ];

        let said = migrate_dirs(new.clone());
        assert_eq!(said.len(), 5, "{said:#?}");
        assert!(said.iter().all(|l| !l.contains("could not")), "{said:#?}");
        assert!(config.join("hae/hae.jsonc").is_file());
        assert!(config.join("hae/mcp.json").is_file());
        assert!(!config.join("hae/sentinel.jsonc").exists());
        assert!(data.join("hae/knowledge/0123456789abcdef").is_dir());
        assert!(data.join("hae/sessions").is_dir() && data.join("hae/memory").is_dir());
        assert!(data.join("hae-search").is_dir());
        assert!(state.join("hae/trust").is_dir());
        #[cfg(unix)]
        assert_eq!(mode(&data.join("hae/forge-token.json")), 0o600);
        for base in [&config, &data, &state] {
            assert!(!base.join("sentinel").exists());
        }
        // Once: nothing left to move, nothing said.
        assert!(migrate_dirs(new).is_empty());
    }

    #[test]
    fn an_existing_new_dir_is_never_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join(".config");
        std::fs::create_dir_all(config.join("sentinel")).unwrap();
        std::fs::write(config.join("sentinel/sentinel.jsonc"), "old").unwrap();
        std::fs::create_dir_all(config.join("hae")).unwrap();
        std::fs::write(config.join("hae/hae.jsonc"), "new").unwrap();
        // An old file name inside the new directory is not renamed over the new one either.
        std::fs::write(config.join("hae/sentinel.jsonc"), "stray").unwrap();
        assert!(migrate_dirs([Some(config.join("hae")), None, None]).is_empty());
        assert_eq!(
            std::fs::read_to_string(config.join("hae/hae.jsonc")).unwrap(),
            "new"
        );
        assert_eq!(
            std::fs::read_to_string(config.join("sentinel/sentinel.jsonc")).unwrap(),
            "old"
        );
    }

    #[test]
    fn nothing_to_move_says_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(migrate_dirs([Some(tmp.path().join(".config/hae")), None, None]).is_empty());
        assert!(!tmp.path().join(".config/hae").exists());
    }

    #[test]
    fn old_project_folder_is_read_where_the_new_one_lacks_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert_eq!(
            project_path(root, ".hae/learned.md"),
            root.join(".hae/learned.md")
        );
        assert_eq!(project_notice(root, "p", false), None);
        std::fs::create_dir_all(root.join(".sentinel/skills")).unwrap();
        std::fs::write(root.join(".sentinel/learned.md"), "x").unwrap();
        assert_eq!(
            project_path(root, ".hae/skills"),
            root.join(".sentinel/skills")
        );
        assert_eq!(project_path(root, ".hae/agents"), root.join(".hae/agents"));
        assert_eq!(project_path(root, "hae.jsonc"), root.join("hae.jsonc"));
        assert!(
            project_notice(root, "p", false)
                .unwrap()
                .starts_with("p: .sentinel/ ")
        );
        // T51-009: the project folder itself is named `.`, never empty.
        assert!(
            project_notice(root, "", false)
                .unwrap()
                .starts_with(".: .sentinel/ ")
        );
        // A new `.hae/` with its own learned.md: the old skills folder is still read.
        std::fs::create_dir_all(root.join(".hae")).unwrap();
        std::fs::write(root.join(".hae/learned.md"), "y").unwrap();
        assert_eq!(
            project_path(root, ".hae/learned.md"),
            root.join(".hae/learned.md")
        );
        assert_eq!(
            project_path(root, ".hae/skills"),
            root.join(".sentinel/skills")
        );
        std::fs::create_dir(root.join(".hae/skills")).unwrap();
        assert_eq!(project_path(root, ".hae/skills"), root.join(".hae/skills"));
        let both = project_notice(root, "p", true).unwrap();
        assert!(both.contains("and sentinel.json(c) are read"), "{both}");
    }

    #[test]
    fn old_variables_are_read_under_new_names_and_the_new_one_wins() {
        let env = with_new_names(
            [
                ("SENTINEL_LOG", "debug"),
                ("SENTINEL_CONFIG", "/old"),
                ("HAE_CONFIG", "/new"),
                ("PATH", "/bin"),
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned())),
        );
        assert_eq!(env["HAE_LOG"], "debug");
        assert_eq!(env["HAE_CONFIG"], "/new");
        assert_eq!(env["SENTINEL_CONFIG"], "/old");
        assert_eq!(env.len(), 5);
        let notice = env_notice(env.keys()).unwrap();
        assert!(
            notice.contains("SENTINEL_CONFIG, SENTINEL_LOG read as HAE_*"),
            "{notice}"
        );
        assert_eq!(env_notice(["PATH", "HAE_LOG"]), None);
    }
}
