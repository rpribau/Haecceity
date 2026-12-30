//! T146-002: the key places are one list (`places::key_places_in`), and this is its account: every
//! row with why it is there. A row added, moved or dropped fails here until this table says so.

use std::collections::BTreeSet;
use std::path::Path;

use hae_config::places::key_places_in;

/// (systems: both, mac, linux; path under the home; why)
const ROWS: &[(&str, &str, &str)] = &[
    ("both", ".ssh", "private keys, and who may log in"),
    ("both", ".aws", "cloud credentials"),
    ("both", ".gnupg", "private keys"),
    ("both", ".kube", "cluster credentials"),
    ("both", ".docker", "registry sign-ins"),
    ("both", ".azure", "cloud sign-in"),
    ("both", ".password-store", "password store"),
    ("both", ".netrc", "passwords in plain text"),
    ("both", ".npmrc", "registry token"),
    ("both", ".pypirc", "registry token"),
    ("both", ".git-credentials", "forge passwords"),
    ("both", ".cargo/credentials.toml", "registry token"),
    ("both", ".zshrc", "code the shell runs at its start"),
    ("both", ".zshenv", "code the shell runs at its start"),
    ("both", ".zprofile", "code the shell runs at its start"),
    ("both", ".zlogin", "code the shell runs at its start"),
    ("both", ".bashrc", "code the shell runs at its start"),
    ("both", ".bash_profile", "code the shell runs at its start"),
    ("both", ".bash_login", "code the shell runs at its start"),
    ("both", ".profile", "code the shell runs at its start"),
    ("both", ".pgpass", "database passwords"),
    ("both", ".my.cnf", "database password"),
    ("both", ".vault-token", "secret store token"),
    ("both", ".boto", "cloud credentials"),
    ("both", ".s3cfg", "cloud credentials"),
    (
        "both",
        ".terraform.d/credentials.tfrc.json",
        "service token",
    ),
    ("both", ".gem/credentials", "registry token"),
    ("both", ".composer/auth.json", "registry token"),
    ("both", ".m2/settings.xml", "repository passwords"),
    ("both", ".gradle/gradle.properties", "repository passwords"),
    ("both", ".bash_history", "the shell's history"),
    ("both", ".zsh_history", "the shell's history"),
    (
        "both",
        ".zsh_sessions",
        "the shell's history, one file a window",
    ),
    ("both", ".oci", "cloud credentials"),
    ("both", ".claude", "another agent's sign-in and chats"),
    ("both", ".claude.json", "another agent's sign-in"),
    ("both", ".codex", "another agent's sign-in and chats"),
    ("both", ".hermes", "another agent's sign-in and chats"),
    ("both", ".gemini", "another agent's sign-in"),
    ("both", ".ollama", "its private key"),
    ("both", ".fly", "service token"),
    ("both", ".supabase", "service token"),
    ("both", ".config/gcloud", "cloud credentials"),
    ("both", ".config/gh", "forge token"),
    ("both", ".config/hub", "forge token"),
    ("both", ".config/tea", "forge token"),
    ("both", ".config/glab-cli", "forge token"),
    ("both", ".config/github-copilot", "another agent's token"),
    ("both", ".config/hcloud", "cloud token"),
    ("both", ".config/stripe", "service key"),
    ("both", ".config/op", "password manager"),
    (
        "both",
        ".config/fish/config.fish",
        "code the shell runs at its start",
    ),
    (
        "both",
        ".config/fish/conf.d",
        "code the shell runs at its start",
    ),
    (
        "both",
        ".config/fish/functions",
        "code the shell runs when a name is typed",
    ),
    ("both", ".config/git/credentials", "forge passwords"),
    ("both", ".config/rclone", "cloud credentials"),
    ("both", ".config/sops", "private keys"),
    ("both", ".config/doctl", "cloud token"),
    (
        "both",
        ".config/opencode",
        "another agent's settings and keys",
    ),
    (
        "both",
        ".local/share/opencode",
        "another agent's sign-in and chats",
    ),
    ("both", ".local/share/fish", "the shell's history"),
    ("mac", "Library/Keychains", "passwords and keys"),
    ("mac", "Library/Cookies", "sign-ins"),
    ("mac", "Library/HTTPStorages", "every program's cookies"),
    ("mac", "Library/Accounts", "account sign-ins"),
    ("mac", "Library/Mail", "private mail"),
    ("mac", "Library/Messages", "private messages"),
    ("mac", "Library/Group Containers", "programs' private data"),
    ("mac", "Library/Containers", "programs' private data"),
    (
        "mac",
        "Library/Application Support/com.apple.TCC",
        "the system's permissions",
    ),
    ("mac", "Library/Application Support/tea", "forge token"),
    (
        "mac",
        "Library/Application Support/Bitwarden",
        "password vault",
    ),
    ("mac", "Library/Mobile Documents", "private cloud files"),
    ("linux", ".local/share/keyrings", "passwords and keys"),
    ("linux", ".local/share/kwalletd", "passwords and keys"),
    ("linux", ".pki/nssdb", "certificates and their keys"),
    ("linux", ".config/Bitwarden", "password vault"),
    ("linux", ".config/1Password", "password vault"),
    (
        "linux",
        ".config/autostart",
        "code the desktop runs at login",
    ),
    (
        "linux",
        ".config/systemd/user",
        "code systemd runs at login",
    ),
    ("both", ".bash_aliases", "code the shell runs at its start"),
    ("both", ".bashrc.d", "code the shell runs at its start"),
    (
        "both",
        ".oh-my-zsh/custom",
        "code the shell runs at its start",
    ),
    ("both", ".config/zsh", "code the shell runs at its start"),
    ("both", ".bash_logout", "code the shell runs at its end"),
    ("both", ".zlogout", "code the shell runs at its end"),
    (
        "both",
        ".config/configstore",
        "a service's token in plain text",
    ),
    (
        "both",
        ".cache/huggingface",
        "a service's token in plain text",
    ),
    ("both", ".huggingface", "a service's token in plain text"),
    ("both", ".kaggle", "a service's token in plain text"),
    ("both", ".pulumi", "a service's token in plain text"),
    ("both", ".railway", "a service's token in plain text"),
    ("both", ".doppler", "a service's token in plain text"),
    ("both", ".config/ngrok", "a service's token in plain text"),
    ("both", ".config/solana", "a wallet's keys"),
    ("both", ".ethereum/keystore", "a wallet's keys"),
    ("both", ".bitcoin", "a wallet's keys"),
    ("both", ".electrum/wallets", "a wallet's keys"),
    ("both", ".copilot", "another agent's keys"),
    ("both", ".cursor", "another agent's keys"),
    ("both", ".continue", "another agent's keys"),
    ("both", ".config/goose", "another agent's keys"),
    ("both", ".config/aichat", "another agent's keys"),
    (
        "mac",
        "Library/Application Support/Telegram Desktop/tdata",
        "a messenger's sign-in",
    ),
    (
        "mac",
        "Library/Application Support/Signal",
        "a messenger's sign-in",
    ),
    (
        "mac",
        "Library/Application Support/Slack",
        "a messenger's sign-in",
    ),
    (
        "mac",
        "Library/Application Support/discord/Local Storage",
        "a messenger's sign-in",
    ),
    (
        "mac",
        "Library/Application Support/Exodus",
        "a wallet's keys",
    ),
    (
        "mac",
        "Library/Application Support/io.datasette.llm",
        "another agent's keys",
    ),
    (
        "mac",
        "Library/Application Support/com.vercel.cli",
        "a service's token",
    ),
    (
        "mac",
        "Library/Application Support/ngrok",
        "a service's token",
    ),
    ("mac", "Library/Preferences/netlify", "a service's token"),
    (
        "linux",
        ".local/share/TelegramDesktop/tdata",
        "a messenger's sign-in",
    ),
    ("linux", ".config/Signal", "a messenger's sign-in"),
    ("linux", ".config/Slack", "a messenger's sign-in"),
    (
        "linux",
        ".config/discord/Local Storage",
        "a messenger's sign-in",
    ),
    ("linux", ".config/Exodus", "a wallet's keys"),
    ("linux", ".config/io.datasette.llm", "another agent's keys"),
    ("linux", ".local/share/com.vercel.cli", "a service's token"),
];

#[test]
fn every_key_place_is_named_with_its_reason() {
    let home = Path::new("/home/t146");
    for (macos, system) in [(true, "mac"), (false, "linux")] {
        let listed: BTreeSet<_> = (key_places_in(home, None, None, macos).into_iter()).collect();
        let named: BTreeSet<_> = (ROWS.iter())
            .filter(|(on, _, why)| (*on == "both" || *on == system) && !why.is_empty())
            .map(|(_, path, _)| home.join(path))
            .collect();
        assert_eq!(listed, named, "{system}");
    }
}
