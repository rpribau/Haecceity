//! XDG-style directories (also on macOS, matching OpenCode).

use std::path::{Path, PathBuf};

/// The folder under the data folder where `hae serve --open` keeps the page with the pairing link
/// for the seconds a browser needs to open it (T113-002): a row of the credential table.
pub const PAIRING_DIR: &str = "pairing";

/// `$XDG_CONFIG_HOME/hae` or `~/.config/hae`.
pub fn config_dir() -> Option<PathBuf> {
    xdg_dir("XDG_CONFIG_HOME", ".config")
}

/// `$XDG_DATA_HOME/hae` or `~/.local/share/hae` (sessions, tool-output spill).
pub fn data_dir() -> Option<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share")
}

/// `$XDG_STATE_HOME/hae` or `~/.local/state/hae` (logs).
pub fn state_dir() -> Option<PathBuf> {
    xdg_dir("XDG_STATE_HOME", ".local/state")
}

fn xdg_dir(var: &str, fallback: &str) -> Option<PathBuf> {
    let xdg = std::env::var_os(var).map(PathBuf::from);
    // T112: without `HOME` the system answers the account's home, and a cleared environment carries no mark of a test
    // either. A debug program refuses that loudly; a release program goes on.
    #[cfg(debug_assertions)]
    assert!(
        xdg.as_ref().is_some_and(|dir| dir.is_absolute())
            || std::env::var_os("HOME").is_some_and(|home| !home.is_empty()),
        "T112: HOME is not set, so this debug program would resolve the person's own folders"
    );
    let dir = resolve_xdg(xdg, std::env::home_dir(), fallback);
    #[cfg(debug_assertions)]
    if let (Some(dir), Some(real)) = (&dir, std::env::var_os("HAE_TEST_REAL_HOME")) {
        assert!(
            !is_persons(dir, Path::new(&real)),
            "T112: a test resolved the person's own folder {}",
            dir.display()
        );
    }
    dir
}

/// Whether `dir` is one of Haecceity's folders of the person whose home is `real`.
#[cfg(debug_assertions)]
fn is_persons(dir: &Path, real: &Path) -> bool {
    [".config", ".local/share", ".local/state"]
        .iter()
        .any(|base| dir.starts_with(real.join(base).join("hae")))
}

/// XDG spec: an unset, empty or relative variable falls back to `home/fallback`.
fn resolve_xdg(xdg: Option<PathBuf>, home: Option<PathBuf>, fallback: &str) -> Option<PathBuf> {
    let base = match xdg {
        Some(dir) if dir.is_absolute() => dir,
        _ => home?.join(fallback),
    };
    Some(base.join("hae"))
}

/// Expand a leading `~` / `~/` / `$HOME` / `$HOME/` to the home directory.
pub fn expand_home(path: &str) -> String {
    expand_home_with(path, std::env::home_dir().as_deref())
}

fn expand_home_with(path: &str, home: Option<&Path>) -> String {
    let Some(home) = home else {
        return path.to_owned();
    };
    for prefix in ["~", "$HOME"] {
        if let Some(rest) = path.strip_prefix(prefix)
            && (rest.is_empty() || rest.starts_with('/'))
        {
            return format!("{}{rest}", home.display());
        }
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(
            resolve_xdg(Some("/xdg/cfg".into()), home.clone(), ".config"),
            Some(PathBuf::from("/xdg/cfg/hae"))
        );
        for (fallback, want) in [
            (".config", "/home/u/.config/hae"),
            (".local/share", "/home/u/.local/share/hae"),
            (".local/state", "/home/u/.local/state/hae"),
        ] {
            assert_eq!(resolve_xdg(None, home.clone(), fallback), Some(want.into()));
        }
        // Relative XDG values are invalid per spec and ignored.
        assert_eq!(
            resolve_xdg(Some("rel".into()), home.clone(), ".config"),
            Some(PathBuf::from("/home/u/.config/hae"))
        );
        assert_eq!(resolve_xdg(None, None, ".config"), None);
        // The public functions resolve on a normal machine and end with the app name.
        for dir in [config_dir(), data_dir(), state_dir()] {
            assert!(dir.unwrap().ends_with("hae"));
        }
    }

    /// T112: `.cargo/config.toml` gave this program a HOME of its own, and the person's folders
    /// are refused.
    #[test]
    fn tests_have_their_own_home() {
        let real = std::env::var_os("HAE_TEST_REAL_HOME")
            .expect("run the tests with cargo, through scripts/test-home.sh");
        let real = Path::new(&real);
        assert_ne!(std::env::home_dir().as_deref(), Some(real));
        for dir in [config_dir(), data_dir(), state_dir()] {
            assert!(!is_persons(&dir.unwrap(), real));
        }
        assert!(is_persons(&real.join(".local/state/hae/unasked"), real));
        assert!(!is_persons(&real.join("code/hae"), real));
    }

    #[test]
    fn home_expansion() {
        let home = Some(Path::new("/h"));
        assert_eq!(expand_home_with("~", home), "/h");
        assert_eq!(expand_home_with("~/a/b", home), "/h/a/b");
        assert_eq!(expand_home_with("$HOME/x", home), "/h/x");
        assert_eq!(expand_home_with("~user/x", home), "~user/x");
        assert_eq!(expand_home_with("a/~", home), "a/~");
        assert_eq!(expand_home_with("~/a", None), "~/a");
    }
}
