//! SB1 (SIDEBAR.md §3.3, R4, R6): the key places, what is allowed only once at a time, and the empty
//! folder of a chat with no folder. Every home here is a temporary one.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use hae_config::places::{
    NO_PROJECT, Once, is_no_project, is_under, key_places_in, make_no_project, once_in,
};

struct Home {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    places: Vec<PathBuf>,
}

fn home() -> Home {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap().join("ana");
    for dir in [
        ".ssh/old",
        ".config/gh",
        ".config/other",
        "Documents/invoices",
        "code/link",
    ] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    std::fs::write(home.join(".netrc"), "").unwrap();
    let places = key_places_in(&home, None, None, cfg!(target_os = "macos"));
    Home {
        _tmp: tmp,
        home,
        places,
    }
}

impl Home {
    fn once(&self, dir: impl AsRef<Path>) -> Option<Once> {
        once_in(&self.home.join(dir), &self.home, &self.places)
    }
}

#[test]
fn the_home_and_the_key_places_are_allowed_only_once() {
    let h = home();
    symlink(h.home.join(".ssh"), h.home.join("code/keys")).unwrap();
    for (dir, want) in [
        ("", Some(Once::Home)),
        ("code/..", Some(Once::Home)),
        ("/", Some(Once::Holds)),
        ("..", Some(Once::Holds)),
        (".ssh", Some(Once::Keys)),
        (".ssh/old", Some(Once::Keys)),
        // Not there yet: known by its name, in any case.
        (".ssh/new/deep", Some(Once::Keys)),
        (".aws", Some(Once::Keys)),
        (".AWS/sso", Some(Once::Keys)),
        ("code/keys", Some(Once::Keys)),
        ("code/keys/old", Some(Once::Keys)),
        (".config", Some(Once::Holds)),
        (".config/gh", Some(Once::Keys)),
        (".config/fish", Some(Once::Holds)),
        (".local/share", Some(Once::Holds)),
        (".cargo", Some(Once::Holds)),
        (".config/other", None),
        ("Documents", None),
        ("Documents/invoices", None),
        ("Documents/not-made", None),
        ("code", None),
    ] {
        assert_eq!(h.once(dir), want, "{dir}");
    }
}

/// [S102] A folder's name is part of the pattern a yes is kept as.
#[test]
fn a_folder_whose_path_is_a_pattern_is_allowed_only_once() {
    let h = home();
    for name in ["*", "Doc?", "D*s", "a\\b"] {
        std::fs::create_dir(h.home.join(name)).unwrap();
        assert_eq!(h.once(name), Some(Once::Pattern), "{name}");
        assert_eq!(
            h.once(format!("{name}/in")),
            Some(Once::Pattern),
            "{name}/in"
        );
    }
    assert!(!Once::Pattern.is_private() && Once::Holds.is_private());
}

/// [S102] On a disk that ignores case `~/.SSH` is `~/.ssh`; on another it is a folder of its own.
#[test]
fn a_key_place_is_known_by_what_it_is_on_the_disk() {
    let h = home();
    let other = h.home.join(".SSH");
    let folds = other.exists();
    if !folds {
        std::fs::create_dir(&other).unwrap();
    }
    assert_eq!(h.once(".SSH"), folds.then_some(Once::Keys));
    assert_eq!(is_under(&other, &h.home.join(".ssh")), folds);
}

#[test]
fn the_key_places_follow_the_moved_folders_and_the_system() {
    let home = Path::new("/h");
    let rows = |macos| key_places_in(home, Some(Path::new("/xc")), Some(Path::new("/xd")), macos);
    for (path, mac, linux) in [
        ("/h/.ssh", true, true),
        ("/h/.config/gh", true, true),
        ("/xc/gh", true, true),
        ("/xc/fish/config.fish", true, true),
        ("/h/.claude.json", true, true),
        ("/h/.zsh_history", true, true),
        ("/xd/opencode", true, true),
        ("/h/Library/Keychains", true, false),
        ("/h/Library/Mobile Documents", true, false),
        ("/h/.pki/nssdb", false, true),
        ("/xd/keyrings", false, true),
        ("/h/.local/share/kwalletd", false, true),
    ] {
        let has = |macos| rows(macos).contains(&PathBuf::from(path));
        assert_eq!((has(true), has(false)), (mac, linux), "{path}");
    }
}

/// R4: made for this account alone, taken again as it is, refused when anything is in it.
#[test]
fn the_empty_folder_is_made_once_and_refused_when_it_holds_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data/hae");
    let dir = make_no_project(&data).unwrap();
    assert_eq!(dir, data.join(NO_PROJECT));
    assert!(dir.join(".git").is_dir());
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(make_no_project(&data).unwrap(), dir);
    std::fs::write(dir.join(".DS_Store"), "x").unwrap();
    assert!(make_no_project(&data).is_ok(), "Finder's own file");
    for planted in ["AGENTS.md", ".hae", ".git/config"] {
        let path = dir.join(planted);
        std::fs::write(&path, "x").unwrap();
        let why = make_no_project(&data).unwrap_err();
        assert!(why.contains("is not empty: Haecceity keeps it"), "{why}");
        std::fs::remove_file(&path).unwrap();
    }
    assert!(!is_no_project(&dir), "another data folder's");
}

#[test]
fn the_empty_folder_is_never_a_link() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, project) = (tmp.path().join("hae"), tmp.path().join("project"));
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir(&data).unwrap();
    symlink(&project, data.join(NO_PROJECT)).unwrap();
    assert!(make_no_project(&data).is_err());
    std::fs::remove_file(data.join(NO_PROJECT)).unwrap();
    std::fs::create_dir(data.join(NO_PROJECT)).unwrap();
    symlink(project.join(".git"), data.join(NO_PROJECT).join(".git")).unwrap();
    assert!(make_no_project(&data).is_err());
}

/// SIDEBAR.md §3.1, D2: what the loader says of this account's own folder (the home is the temporary
/// one of `scripts/test-home.sh`).
#[test]
fn a_config_named_in_the_home_is_read_with_no_project() {
    assert!(std::env::var_os("HAE_TEST_REAL_HOME").is_some());
    let home = std::env::home_dir().unwrap();
    let named = home.join("named.jsonc");
    let asks = r#"{"model": "x/named", "team": {"repository": "https://example.invalid/t.git"},
        "lsp": {"enabled": true}, "knowledge": {"enabled": true}, "extensions": {"project": true}}"#;
    std::fs::write(&named, asks).unwrap();
    std::fs::write(home.join("hae.json"), r#"{"model": "x/of-the-home"}"#).unwrap();
    let folder = make_no_project(&hae_config::data_dir().unwrap()).unwrap();
    let load = |cwd: &Path| {
        hae_config::load(&hae_config::LoadOptions {
            cwd: cwd.to_owned(),
            env: [("HAE_CONFIG".to_owned(), named.display().to_string())].into(),
            ..Default::default()
        })
        .unwrap()
    };
    let loaded = load(&folder);
    assert!(
        loaded.no_project && loaded.warnings.is_empty(),
        "{:?}",
        loaded.warnings
    );
    let config = &loaded.config;
    assert_eq!(config.model.as_deref(), Some("x/named"));
    // What only a project has is off, whatever the person's files say.
    assert_eq!(config.team.repository, None);
    assert!(!config.lsp.enabled && !config.knowledge.enabled && !config.extensions.project);
    // The home as a project is as before.
    let loaded = load(&home);
    assert!(!loaded.no_project && loaded.config.extensions.project);
    assert_eq!(loaded.config.model.as_deref(), Some("x/of-the-home"));
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("inside the project"))
    );
}
