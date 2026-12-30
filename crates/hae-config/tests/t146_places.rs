//! T146 (security round SB12 of SIDEBAR.md): the guard of a folder (D9, R6, R24) and the judge of a
//! project folder (R2) against folders this system really has. Every home here is a temporary one;
//! the only real places named are the system's own volume folders, which are only looked up.

#[cfg(target_os = "macos")]
use std::path::Path;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
use hae_config::places::same_file;
use hae_config::places::{Once, key_places_in, once_in};
use hae_config::projects::Judge;

fn home() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap().join("ana");
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/id_t146"), "FAKE-T146-KEY, not a key\n").unwrap();
    (tmp, home)
}

/// T146-001: on macOS the folder that holds the person's home through a firmlink is no ancestor of
/// it by what it is on the disk (`/System/Volumes/Data` has an inode of its own), so the guard does not
/// see it as above the home: "for this chat" is offered for it, a search of it is not refused, and the
/// judge takes it as a project. A yes for it then covers every key place of the home.
#[cfg(target_os = "macos")]
#[test]
fn t146_001_the_volume_that_holds_the_home_is_above_it() {
    let (_tmp, home) = home();
    let volume = Path::new("/System/Volumes/Data");
    let spelled = volume.join(home.strip_prefix("/").unwrap());
    assert!(
        same_file(&spelled, &home),
        "{} is not the home here",
        spelled.display()
    );
    let places = key_places_in(&home, None, None, true);
    // The home and its keys by that spelling are known by what they are: the guard works there.
    assert_eq!(once_in(&spelled, &home, &places), Some(Once::Home));
    assert_eq!(
        once_in(&spelled.join(".ssh"), &home, &places),
        Some(Once::Keys)
    );
    let judge = Judge::of(&home, &places, &[]);
    let mut wrong = Vec::new();
    for dir in ["/System", "/System/Volumes", "/System/Volumes/Data"] {
        let dir = Path::new(dir);
        let once = once_in(dir, &home, &places);
        if once != Some(Once::Holds) {
            wrong.push(format!(
                "{}: once is {once:?}, so \"for this chat\" is offered and a search of it is not refused",
                dir.display()
            ));
        }
        if let Ok(root) = judge.judge(dir) {
            wrong.push(format!(
                "{}: the judge takes it as a project ({})",
                dir.display(),
                root.display()
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// T146-002: key places of this system that `key_places` does not name. Each holds a token, a
/// private key, a password store, the shell's history, or code the shell runs at its start; each is
/// offered "for this chat" and can be a project.
#[test]
fn t146_002_the_key_places_this_system_has_are_known() {
    let (_tmp, home) = home();
    let macos = cfg!(target_os = "macos");
    let mut missed: Vec<(&str, &str)> = vec![
        // A forge's or a service's token, in a file of its own folder.
        (".config/tea", "config.yml"),
        (".config/glab-cli", "config.yml"),
        (".config/github-copilot", "apps.json"),
        (".gemini", "oauth_creds.json"),
        (".ollama", "id_ed25519"),
        (".fly", "config.yml"),
        (".supabase", "access-token"),
        (".config/hcloud", "cli.toml"),
        (".config/stripe", "config.toml"),
        // The shell's history, as `.bash_history` and `.zsh_history` are.
        (".local/share/fish", "fish_history"),
        // Code fish runs at its start, as `.config/fish/config.fish` is.
        (".config/fish/conf.d", "t146.fish"),
        (".config/fish/functions", "ls.fish"),
    ];
    if macos {
        missed.extend([
            // Terminal's own history of each zsh window.
            (".zsh_sessions", "A1B2.history"),
            ("Library/Application Support/tea", "config.yml"),
            ("Library/Application Support/Bitwarden", "data.json"),
        ]);
    } else {
        missed.extend([
            (".config/Bitwarden", "data.json"),
            (".config/1Password", "1password.sqlite"),
            // What the desktop and systemd start at the next login.
            (".config/autostart", "t146.desktop"),
            (".config/systemd/user", "t146.service"),
        ]);
    }
    for (dir, file) in &missed {
        std::fs::create_dir_all(home.join(dir)).unwrap();
        std::fs::write(home.join(dir).join(file), "FAKE-T146-TOKEN\n").unwrap();
    }
    let places = key_places_in(&home, None, None, macos);
    let judge = Judge::of(&home, &places, &[]);
    let mut wrong = Vec::new();
    for (dir, file) in &missed {
        let at = home.join(dir);
        let once = once_in(&at, &home, &places);
        if once != Some(Once::Keys) {
            wrong.push(format!("~/{dir} (holds {file}): once is {once:?}"));
        }
        if judge.judge(&at).is_ok() {
            wrong.push(format!("~/{dir}: the judge takes it as a project"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
