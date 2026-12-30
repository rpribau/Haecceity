//! T148 (the last security retest of 0.3.2): fix-T146's guard of a folder and judge of a project by
//! spellings its own tests (`t146_places.rs`) do not try, and its list of key places against more of
//! what a Mac and a Linux home hold. Every home is a temporary one; the only real places named are the
//! system's own folders, which are only looked up.

use std::path::PathBuf;

use hae_config::places::{Once, key_places_in, once_in};
use hae_config::projects::Judge;

fn home() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap().join("ana");
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/id_t148"), "FAKE-T148-KEY, not a key\n").unwrap();
    (tmp, home)
}

/// Held (T146-001 by other spellings): the folders that hold the home are above it, and the home and
/// its keys are what they are, by a path by inode (`/.vol`), another case, a trailing `/.`, the data
/// volume's firmlink in lower case, and a link to the root (`/Volumes/<the boot disk>`).
#[cfg(target_os = "macos")]
#[test]
fn t148_the_home_and_what_holds_it_are_known_by_every_spelling() {
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    let (_tmp, home) = home();
    let places = key_places_in(&home, None, None, true);
    let judge = Judge::of(&home, &places, &[]);
    let vol = |p: &Path| {
        let m = std::fs::metadata(p).unwrap();
        PathBuf::from(format!("/.vol/{}/{}", m.dev(), m.ino()))
    };
    let parent = home.parent().unwrap().to_owned();
    let upper = PathBuf::from(home.display().to_string().to_uppercase());
    let mut cases: Vec<(PathBuf, Once)> = vec![
        (vol(&home), Once::Home),
        (vol(&home.join(".ssh")), Once::Keys),
        (vol(&parent), Once::Holds),
        (vol(Path::new("/System/Volumes/Data")), Once::Holds),
        (upper.clone(), Once::Home),
        (upper.join(".SSH"), Once::Keys),
        (home.join("."), Once::Home),
        (home.join(".ssh/."), Once::Keys),
        (PathBuf::from("/system/volumes/data"), Once::Holds),
        (PathBuf::from("/System/Volumes/Data/."), Once::Holds),
        (PathBuf::from("/System/Volumes/Data/private"), Once::Holds),
    ];
    // The boot disk is also a link to `/` in `/Volumes`.
    for entry in std::fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten()
    {
        if std::fs::read_link(entry.path()).is_ok_and(|to| to == Path::new("/")) {
            cases.push((entry.path(), Once::Holds));
        }
    }
    let mut wrong = Vec::new();
    for (dir, want) in &cases {
        if !dir.exists() {
            continue;
        }
        let once = once_in(dir, &home, &places);
        if once != Some(*want) {
            wrong.push(format!("{}: once is {once:?}, not {want:?}", dir.display()));
        }
        if let Ok(root) = judge.judge(dir) {
            wrong.push(format!("{}: a project ({})", dir.display(), root.display()));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// T148-002: places of a Mac and a Linux home that hold a sign-in, a token, a wallet's keys or an
/// agent's key, which `key_places` does not name (T146-002 added fifteen; this is the same class).
/// Each is offered "for this chat" and can be a project.
#[test]
fn t148_002_more_key_places_of_a_real_home_are_known() {
    let (_tmp, home) = home();
    let macos = cfg!(target_os = "macos");
    let mut missed: Vec<(&str, &str)> = vec![
        // Tokens of command-line tools, in plain text.
        (".config/configstore", "firebase-tools.json"),
        (".cache/huggingface", "token"),
        (".huggingface", "token"),
        (".kaggle", "kaggle.json"),
        (".pulumi", "credentials.json"),
        (".railway", "config.json"),
        (".doppler", ".doppler.yaml"),
        (".config/ngrok", "ngrok.yml"),
        // Wallets: their keys are the money.
        (".config/solana", "id.json"),
        (".ethereum/keystore", "UTC--t148"),
        (".bitcoin", "wallet.dat"),
        (".electrum/wallets", "default_wallet"),
        // Other agents' keys, as `.claude`, `.codex` and `.gemini` are.
        (".copilot", "config.json"),
        (".cursor", "mcp.json"),
        (".continue", "config.json"),
        (".config/goose", "config.yaml"),
        (".config/aichat", "config.yaml"),
    ];
    if macos {
        missed.extend([
            // Messengers' sign-ins (a session, not a password).
            (
                "Library/Application Support/Telegram Desktop/tdata",
                "key_datas",
            ),
            ("Library/Application Support/Signal", "config.json"),
            ("Library/Application Support/Slack", "Cookies"),
            (
                "Library/Application Support/discord/Local Storage",
                "leveldb",
            ),
            ("Library/Application Support/Exodus", "exodus.wallet"),
            ("Library/Application Support/io.datasette.llm", "keys.json"),
            ("Library/Application Support/com.vercel.cli", "auth.json"),
            ("Library/Application Support/ngrok", "ngrok.yml"),
            ("Library/Preferences/netlify", "config.json"),
        ]);
    } else {
        missed.extend([
            (".local/share/TelegramDesktop/tdata", "key_datas"),
            (".config/Signal", "config.json"),
            (".config/Slack", "Cookies"),
            (".config/discord/Local Storage", "leveldb"),
            (".config/Exodus", "exodus.wallet"),
            (".config/io.datasette.llm", "keys.json"),
            (".local/share/com.vercel.cli", "auth.json"),
        ]);
    }
    for (dir, file) in &missed {
        std::fs::create_dir_all(home.join(dir)).unwrap();
        std::fs::write(home.join(dir).join(file), "FAKE-T148-TOKEN\n").unwrap();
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
