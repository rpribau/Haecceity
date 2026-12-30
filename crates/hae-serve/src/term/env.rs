//! What a terminal's shell starts with (TERMINAL-PANE.md D7): the person's login shell and `hae
//! serve`'s environment without what only `hae` was given.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub type Env = BTreeMap<OsString, OsString>;

/// The environment of a terminal's shell: `own` less the names `hidden` (the model keys), every
/// `HAE_*` and `SENTINEL_*` (so also the mark of a session: this is the person) and what decides
/// colours for another terminal, plus what a program asks of this one.
pub fn terminal_env(own: impl IntoIterator<Item = (OsString, OsString)>, hidden: &[String]) -> Env {
    let mut env: Env = (own.into_iter())
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            let upper = name.to_ascii_uppercase();
            !(hidden.iter().any(|h| *h == name)
                || upper.starts_with("HAE_")
                || upper.starts_with("SENTINEL_")
                || ["NO_COLOR", "FORCE_COLOR", "COLORFGBG"].contains(&name.as_ref()))
        })
        .collect();
    let mut set = |name: &str, value: &str| env.insert(name.into(), value.into());
    set("TERM", "xterm-256color");
    set("COLORTERM", "truecolor");
    set("TERM_PROGRAM", "Haecceity");
    set("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    let locale = ["LANG", "LC_ALL", "LC_CTYPE"];
    if !(locale.iter()).any(|n| env.get(OsStr::new(n)).is_some_and(|v| !v.is_empty())) {
        let (name, value) = if cfg!(target_os = "macos") {
            ("LC_CTYPE", "UTF-8")
        } else {
            ("LANG", "C.UTF-8")
        };
        env.insert(name.into(), value.into());
    }
    env
}

/// The person's login shell: `$SHELL` when it is an absolute path to a program the system lists as
/// a shell (`listed`, the text of `/etc/shells`), else the system's usual one, else `/bin/sh`.
pub fn login_shell(asked: Option<&OsStr>, listed: &str) -> Option<PathBuf> {
    let asked = asked.map(Path::new).filter(|p| {
        p.is_absolute()
            && (listed.lines())
                .any(|l| Path::new(l.trim()) == *p && !l.trim_start().starts_with('#'))
    });
    let usual = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    (asked.into_iter())
        .chain([Path::new(usual), Path::new("/bin/sh")])
        .find(|p| executable(p))
        .map(Path::to_path_buf)
}

/// The system's list of shells.
pub fn listed_shells() -> String {
    std::fs::read_to_string("/etc/shells").unwrap_or_default()
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    let runs = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let runs = true;
    meta.is_file() && runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_loses_what_only_hae_was_given() {
        let own = [
            ("PATH", "/bin"),
            ("HOME", "/h"),
            ("NVIDIA_API_KEY", "k"),
            ("MY_KEY", "k"),
            ("HAE_UNDER_SESSION", "1"),
            ("HAE_CONFIG_CONTENT", "{}"),
            ("SENTINEL_X", "1"),
            ("NO_COLOR", "1"),
            ("TERM", "dumb"),
        ];
        let own = |more: &[(&str, &str)]| -> Vec<(OsString, OsString)> {
            (own.iter().chain(more))
                .map(|(k, v)| (k.into(), v.into()))
                .collect()
        };
        let hidden = ["NVIDIA_API_KEY".to_owned(), "MY_KEY".to_owned()];
        let env = terminal_env(own(&[]), &hidden);
        let names: Vec<&str> = env.keys().filter_map(|k| k.to_str()).collect();
        let locale = if cfg!(target_os = "macos") {
            "LC_CTYPE"
        } else {
            "LANG"
        };
        let mut want = vec![
            "COLORTERM",
            "HOME",
            locale,
            "PATH",
            "TERM",
            "TERM_PROGRAM",
            "TERM_PROGRAM_VERSION",
        ];
        want.sort_unstable();
        assert_eq!(names, want);
        assert_eq!(env[OsStr::new("TERM")], "xterm-256color");
        // The person's own locale is theirs.
        let env = terminal_env(own(&[("LC_ALL", "es_MX.UTF-8")]), &hidden);
        assert!(!env.contains_key(OsStr::new(locale)));
    }

    #[test]
    fn only_a_shell_the_system_lists_is_started() {
        let usual = login_shell(None, "").unwrap();
        let sh = |asked: &str, listed: &str| login_shell(Some(OsStr::new(asked)), listed).unwrap();
        assert_eq!(sh("/bin/sh", "# shells\n/bin/sh\n"), Path::new("/bin/sh"));
        for (asked, listed) in [
            ("/bin/ls", "/bin/sh\n"),
            ("sh", "sh\n"),
            ("/no/such/shell", "/no/such/shell\n"),
            ("/tmp", "/tmp\n"),
            ("", "\n"),
        ] {
            assert_eq!(sh(asked, listed), usual, "{asked}");
        }
    }
}
