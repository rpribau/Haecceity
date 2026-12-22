//! FR5: the model key file (`hae_config::keys`). Every test works in its own temporary folder;
//! planted keys are `planted-key-…` (`[P11]`).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use hae_config::keys::{self, KeyFileError, Secret};

const PLANTED: &str = "planted-key-fr5x0042abc";
const ORIGIN: &str = "https://api.openai.com";

fn secret(text: &str) -> Secret {
    Secret::new(text.to_owned())
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

fn save(data: &Path, id: &str, key: &str) -> Result<std::path::PathBuf, KeyFileError> {
    keys::save(data, &[], id, &secret(key), ORIGIN, 1_766_300_000)
}

#[test]
fn save_then_load() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    let file = save(&data, "openai", PLANTED).unwrap();
    assert_eq!(file, data.join("model-keys/keys.json"));
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&data.join("model-keys")), 0o700);
    save(&data, "anthropic", "planted-key-second01").unwrap();
    let (stored, warnings) = keys::load(&data, &[]);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(stored.len(), 2);
    let openai = &stored["openai"];
    assert_eq!(openai.key.expose(), PLANTED);
    assert_eq!(openai.host, ORIGIN);
    assert_eq!(openai.saved_at, 1_766_300_000);
    // Replacing is rotating.
    save(&data, "openai", "planted-key-rotated9").unwrap();
    assert_eq!(
        keys::load(&data, &[]).0["openai"].key.expose(),
        "planted-key-rotated9"
    );
    // No temporary file is left behind.
    let names: Vec<String> = fs::read_dir(data.join("model-keys"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
}

#[test]
fn the_temporary_file_is_0600_before_its_first_byte() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    let mut seen = Vec::new();
    keys::save_observed(
        &data,
        &[],
        "openai",
        &secret(PLANTED),
        ORIGIN,
        1,
        &mut |tmp| {
            let meta = fs::symlink_metadata(tmp).unwrap();
            seen.push((meta.permissions().mode() & 0o777, meta.len()));
            assert!(tmp.parent().unwrap().ends_with("model-keys"));
        },
    )
    .unwrap();
    assert_eq!(seen, vec![(0o600, 0)]);
}

#[test]
fn a_missing_file_is_no_keys_and_no_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let (stored, warnings) = keys::load(tmp.path(), &[]);
    assert!(stored.is_empty() && warnings.is_empty());
}

/// One way to spoil a good key file.
type Spoil = Box<dyn Fn(&Path)>;

/// Each bad file gives no keys and one warning that names the path and never the content.
#[test]
fn a_bad_file_gives_no_keys_and_a_warning_without_content() {
    let good = format!(
        r#"{{"v":1,"keys":{{"openai":{{"key":"{PLANTED}","host":"{ORIGIN}","saved_at":1}}}}}}"#
    );
    let cases: Vec<(&str, Spoil)> = vec![
        (
            "0644",
            Box::new(|f: &Path| fs::set_permissions(f, fs::Permissions::from_mode(0o644)).unwrap()),
        ),
        (
            "link",
            Box::new(|f: &Path| {
                let real = f.with_file_name("real.json");
                fs::rename(f, &real).unwrap();
                std::os::unix::fs::symlink(&real, f).unwrap();
            }),
        ),
        (
            "directory",
            Box::new(|f: &Path| {
                fs::remove_file(f).unwrap();
                fs::create_dir(f).unwrap();
            }),
        ),
        (
            "100 KiB",
            Box::new(|f: &Path| {
                let big = format!(
                    "{{\"v\":1,\"pad\":\"{PLANTED}{}\"}}",
                    "x".repeat(100 * 1024)
                );
                fs::write(f, big).unwrap();
            }),
        ),
        (
            "bad JSON",
            Box::new(|f: &Path| {
                fs::write(
                    f,
                    format!("{{\"v\":1,\"keys\":{{\"openai\":{{\"key\":7,\"host\":\"{PLANTED}\""),
                )
                .unwrap()
            }),
        ),
        (
            "wrong type",
            Box::new(|f: &Path| fs::write(f, format!("{{\"v\":\"{PLANTED}\"}}")).unwrap()),
        ),
        (
            "v 2",
            Box::new(|f: &Path| {
                let text = fs::read_to_string(f).unwrap().replace("\"v\":1", "\"v\":2");
                fs::write(f, text).unwrap();
            }),
        ),
    ];
    for (name, spoil) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("model-keys");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let file = dir.join("keys.json");
        fs::write(&file, &good).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            keys::load(tmp.path(), &[]).0.len(),
            1,
            "{name}: the good file loads"
        );
        spoil(&file);
        let (stored, warnings) = keys::load(tmp.path(), &[]);
        assert!(stored.is_empty(), "{name}");
        assert_eq!(warnings.len(), 1, "{name}: {warnings:?}");
        assert!(
            warnings[0].contains(&file.display().to_string()),
            "{name}: {warnings:?}"
        );
        assert!(!warnings[0].contains("planted"), "{name}: {warnings:?}");
    }
}

#[test]
fn save_refuses_a_link_and_a_group_writable_folder_and_changes_nothing() {
    // The file is a link.
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    save(&data, "openai", PLANTED).unwrap();
    let file = keys::path(&data);
    let elsewhere = tmp.path().join("elsewhere.json");
    fs::write(&elsewhere, "untouched").unwrap();
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
    assert_eq!(
        save(&data, "openai", "planted-key-other01"),
        Err(KeyFileError::FileIsLink)
    );
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "untouched");
    assert!(
        fs::symlink_metadata(&file)
            .unwrap()
            .file_type()
            .is_symlink()
    );

    // The folder is a link.
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    fs::create_dir_all(&data).unwrap();
    let target = tmp.path().join("target");
    fs::create_dir(&target).unwrap();
    std::os::unix::fs::symlink(&target, data.join("model-keys")).unwrap();
    assert_eq!(
        save(&data, "openai", PLANTED),
        Err(KeyFileError::FolderIsLink)
    );
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);

    // The folder is group-writable.
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    save(&data, "openai", PLANTED).unwrap();
    let before = fs::read(keys::path(&data)).unwrap();
    fs::set_permissions(data.join("model-keys"), fs::Permissions::from_mode(0o770)).unwrap();
    assert_eq!(
        save(&data, "openai", "planted-key-other01"),
        Err(KeyFileError::FolderWritable)
    );
    assert_eq!(fs::read(keys::path(&data)).unwrap(), before);
}

#[test]
fn save_never_overwrites_what_it_could_not_read() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    save(&data, "openai", PLANTED).unwrap();
    fs::write(keys::path(&data), "not json").unwrap();
    assert_eq!(
        save(&data, "anthropic", "planted-key-other01"),
        Err(KeyFileError::Unreadable)
    );
    assert_eq!(fs::read_to_string(keys::path(&data)).unwrap(), "not json");
}

/// `[P2]` A key folder inside the project or the working directory is never written or read.
#[test]
fn a_key_folder_inside_the_project_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("repo");
    let data = project.join(".data/hae");
    fs::create_dir_all(&project).unwrap();
    let refused = keys::save(&data, &[&project], "openai", &secret(PLANTED), ORIGIN, 1);
    assert_eq!(refused, Err(KeyFileError::InProject));
    assert!(!data.join("model-keys").exists());
    // A file the repository supplies is not used.
    keys::save(&data, &[], "openai", &secret(PLANTED), ORIGIN, 1).unwrap();
    let (stored, warnings) = keys::load(&data, &[&project]);
    assert!(stored.is_empty());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    // Outside the project it is used.
    let (stored, _) = keys::load(&data, &[&tmp.path().join("other")]);
    assert_eq!(stored.len(), 1);
}

#[test]
fn removing_the_last_entry_removes_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    assert_eq!(keys::remove(&data, &[], "openai"), Ok(false));
    save(&data, "openai", PLANTED).unwrap();
    save(&data, "anthropic", "planted-key-second01").unwrap();
    assert_eq!(keys::remove(&data, &[], "openai"), Ok(true));
    assert_eq!(keys::remove(&data, &[], "openai"), Ok(false));
    assert!(keys::path(&data).exists());
    assert_eq!(keys::remove(&data, &[], "anthropic"), Ok(true));
    assert!(!keys::path(&data).exists());
}

/// T56-008: a FIFO at `keys.json` is refused at once; opening it would block until a writer comes.
#[test]
fn a_fifo_key_file_is_refused_without_blocking() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    fs::create_dir_all(data.join("model-keys")).unwrap();
    fs::set_permissions(data.join("model-keys"), fs::Permissions::from_mode(0o700)).unwrap();
    let fifo = data.join("model-keys/keys.json");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let path = data.clone();
    std::thread::spawn(move || {
        let loaded = keys::load(&path, &[]);
        let removed = keys::remove(&path, &[], "openai");
        let saved = save(&path, "openai", PLANTED);
        let _ = tx.send((loaded, removed, saved));
    });
    let (loaded, removed, saved) = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("a FIFO key file blocked the key file");
    assert!(loaded.0.is_empty());
    assert_eq!(loaded.1.len(), 1, "{:?}", loaded.1);
    assert!(loaded.1[0].ends_with("it is not a regular file; no stored key is used"));
    assert_eq!(removed, Err(KeyFileError::NotAFile));
    assert_eq!(saved, Err(KeyFileError::NotAFile));
}

/// T56-009: a crashed first save leaves a temporary file and no key file; `remove` cleans it.
#[test]
fn remove_cleans_a_stale_temporary_file_without_a_key_file() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    save(&data, "openai", PLANTED).unwrap();
    fs::remove_file(keys::path(&data)).unwrap();
    let stale = data.join("model-keys/keys.json.4242.deadbeef.tmp");
    fs::write(&stale, PLANTED).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
    fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert_eq!(keys::remove(&data, &[], "openai"), Ok(false));
    assert!(!stale.exists(), "the stale temporary file keeps the key");
    assert!(!keys::path(&data).exists());
}

#[test]
fn a_stale_temporary_file_is_removed_by_the_next_save() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    save(&data, "openai", PLANTED).unwrap();
    let stale = data.join("model-keys/keys.json.1.deadbeef.tmp");
    fs::write(&stale, PLANTED).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(120);
    fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let fresh = data.join("model-keys/keys.json.2.cafebabe.tmp");
    fs::write(&fresh, "x").unwrap();
    save(&data, "openai", PLANTED).unwrap();
    assert!(!stale.exists());
    assert!(fresh.exists(), "a save in progress elsewhere is left alone");
}

#[test]
fn two_saves_at_once_keep_both_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    let threads: Vec<_> = (0..8)
        .map(|i| {
            let data = data.clone();
            std::thread::spawn(move || save(&data, &format!("p{i}"), PLANTED).unwrap())
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(keys::load(&data, &[]).0.len(), 8);
}

#[test]
fn a_bad_provider_name_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    for id in ["", "a b", "../x", &"x".repeat(65)] {
        assert_eq!(
            save(tmp.path(), id, PLANTED),
            Err(KeyFileError::BadProvider),
            "{id}"
        );
    }
}

#[test]
fn the_debug_of_a_secret_and_a_stored_key_holds_no_character_of_it() {
    let s = secret(PLANTED);
    assert_eq!(format!("{s:?}"), "Secret(<redacted>)");
    let tmp = tempfile::tempdir().unwrap();
    save(tmp.path(), "openai", PLANTED).unwrap();
    let all = format!("{:?}", keys::load(tmp.path(), &[]));
    assert!(!all.contains("planted") && !all.contains("fr5x"), "{all}");
}

#[test]
fn check_text_cases() {
    assert!(keys::check_text(PLANTED).is_ok());
    assert!(keys::check_text(&"k".repeat(512)).is_ok());
    for bad in [
        "short",
        "",
        "has space1",
        "tab\tinside",
        "nl\ninside1",
        "ünïcödé-key",
        &"k".repeat(513),
    ] {
        let err = keys::check_text(bad).unwrap_err();
        assert!(!err.contains(bad) || bad.is_empty(), "{err}");
    }
}

/// T56-012: a key folder inside any git work tree is never saved to or read, whatever the project
/// is (a home folder that is a repository included); outside one it is used.
#[test]
fn a_key_folder_inside_a_git_work_tree_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("dotfiles");
    let data = repo.join(".local/share/hae");
    fs::create_dir_all(repo.join(".git")).unwrap();
    // No project given: the walk up from the folder alone refuses.
    assert_eq!(save(&data, "openai", PLANTED), Err(KeyFileError::InProject));
    assert!(!data.join("model-keys").exists());
    // A key file already there (planted, or saved before it was a repository) is not used.
    let outside = tmp.path().join("hae");
    save(&outside, "openai", PLANTED).unwrap();
    fs::create_dir_all(data.join("model-keys")).unwrap();
    fs::copy(keys::path(&outside), keys::path(&data)).unwrap();
    let (stored, warnings) = keys::load(&data, &[]);
    assert!(stored.is_empty());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    // A link into the repository is followed before the check.
    std::os::unix::fs::symlink(&repo, tmp.path().join("via")).unwrap();
    assert_eq!(
        save(&tmp.path().join("via/x"), "openai", PLANTED),
        Err(KeyFileError::InProject)
    );
    // `.git` as a file (a worktree or submodule) counts too.
    let wt = tmp.path().join("wt");
    fs::create_dir_all(&wt).unwrap();
    fs::write(wt.join(".git"), "gitdir: /x").unwrap();
    assert_eq!(
        save(&wt.join("hae"), "openai", PLANTED),
        Err(KeyFileError::InProject)
    );
}

/// T56-013: a `.lock` that is a link or a FIFO is refused without a wait or a follow, and a lock
/// another process holds gives "busy" after a limit.
#[test]
fn the_lock_file_follows_no_link_and_waits_a_limited_time() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("hae");
    save(&data, "nvidia", PLANTED).unwrap();
    let lock = data.join("model-keys/.lock");
    let target = tmp.path().join("outside-made-by-hae");
    fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink(&target, &lock).unwrap();
    assert_eq!(
        save(&data, "openai", PLANTED),
        Err(KeyFileError::LockNotAFile)
    );
    assert!(!target.exists(), "a link was followed");
    fs::remove_file(&lock).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&lock)
            .status()
            .unwrap()
            .success()
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let path = data.clone();
    std::thread::spawn(move || {
        let _ = tx.send((
            keys::remove(&path, &[], "nvidia"),
            save(&path, "openai", PLANTED),
        ));
    });
    let (removed, saved) = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("a FIFO lock blocked the key file");
    assert_eq!(removed, Err(KeyFileError::LockNotAFile));
    assert_eq!(saved, Err(KeyFileError::LockNotAFile));
    fs::remove_file(&lock).unwrap();
    // A regular lock held by someone else: an error after the limit, not a hang.
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock)
        .unwrap();
    held.lock().unwrap();
    let started = std::time::Instant::now();
    assert_eq!(save(&data, "openai", PLANTED), Err(KeyFileError::Busy));
    assert!(started.elapsed() < std::time::Duration::from_secs(9));
    drop(held);
    save(&data, "openai", PLANTED).unwrap();
}
