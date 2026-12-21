//! Built-in server table, the merge with configured servers, and `PATH` lookup.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::LspServerConfig;

/// `(id, command, extensions)`; used only when the program is on `PATH`.
const BUILT_IN: &[(&str, &[&str], &[&str])] = &[
    ("rust-analyzer", &["rust-analyzer"], &["rs"]),
    (
        "clangd",
        &["clangd"],
        &["c", "h", "cc", "cpp", "cxx", "hpp", "hh"],
    ),
    (
        "pyright",
        &["pyright-langserver", "--stdio"],
        &["py", "pyi"],
    ),
    (
        "typescript",
        &["typescript-language-server", "--stdio"],
        &["ts", "tsx", "js", "jsx", "mjs", "cjs"],
    ),
    ("gopls", &["gopls"], &["go"]),
];

/// One server after merging the built-in table with the configuration.
#[derive(Debug, Clone)]
pub(crate) struct ServerSpec {
    pub enabled: bool,
    /// Empty for a non-built-in id configured without a command.
    pub command: Vec<String>,
    pub extensions: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub initialization: Option<serde_json::Value>,
    /// The command came from the configuration (started even when not found on `PATH`).
    pub configured_command: bool,
    /// The configuration sets a command, extensions, env or initialization options, so the start
    /// is asked through `approve` (core asks for project servers only, T27-001).
    pub configured: bool,
}

pub(crate) fn resolve(
    configured: &BTreeMap<String, LspServerConfig>,
) -> BTreeMap<String, ServerSpec> {
    let mut specs: BTreeMap<String, ServerSpec> = BUILT_IN
        .iter()
        .map(|(id, command, extensions)| {
            let spec = ServerSpec {
                enabled: true,
                command: command.iter().map(|s| s.to_string()).collect(),
                extensions: extensions.iter().map(|s| s.to_string()).collect(),
                env: BTreeMap::new(),
                initialization: None,
                configured_command: false,
                configured: false,
            };
            (id.to_string(), spec)
        })
        .collect();
    for (id, config) in configured {
        let spec = specs.entry(id.clone()).or_insert_with(|| ServerSpec {
            enabled: true,
            command: Vec::new(),
            extensions: Vec::new(),
            env: BTreeMap::new(),
            initialization: None,
            configured_command: false,
            configured: false,
        });
        spec.enabled = config.enabled;
        spec.configured = config.command.is_some()
            || config.extensions.is_some()
            || !config.env.is_empty()
            || config.initialization.is_some();
        if let Some(command) = &config.command {
            spec.command = command.clone();
            spec.configured_command = true;
        }
        if let Some(extensions) = &config.extensions {
            spec.extensions = extensions.clone();
        }
        spec.env = config.env.clone();
        spec.initialization = config.initialization.clone();
    }
    specs
}

/// `program` itself when it contains a `/`, else the first regular file named `program` in a
/// `PATH` directory.
pub(crate) fn find_program(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return Path::new(program).is_file().then(|| program.into());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|p| p.is_file())
}

/// Whether `path`, the `PATH` hit for `program`, can run. A rustup proxy (`~/.cargo/bin/rust-analyzer`
/// is a symlink or a hard link to `rustup`) runs only when a toolchain has the component. Checked on
/// disk, so no process starts.
// shortcut: any installed toolchain counts, where `rustup which` checks only the default one; upgrade to
// `rustup which` if that ever matters.
pub(crate) fn runnable(program: &str, path: &Path, rustup_home: &Path) -> bool {
    let proxy = std::fs::canonicalize(path)
        .is_ok_and(|p| p.file_name().is_some_and(|name| name == "rustup"))
        || same_file(path, &path.with_file_name("rustup"));
    !proxy
        || std::fs::read_dir(rustup_home.join("toolchains"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|toolchain| toolchain.path().join("bin").join(program).is_file())
}

/// `canonicalize` follows only symlinks, so a hard-linked proxy needs the inode comparison.
#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_: &Path, _: &Path) -> bool {
    false
}

/// `RUSTUP_HOME`, or `~/.rustup`.
pub(crate) fn rustup_home() -> PathBuf {
    std::env::var_os("RUSTUP_HOME").map_or_else(
        || {
            std::env::var_os("HOME").map_or_else(
                || PathBuf::from(".rustup"),
                |h| PathBuf::from(h).join(".rustup"),
            )
        },
        PathBuf::from,
    )
}

/// LSP `languageId` for a file extension; an unknown extension is its own id.
pub(crate) fn language_id(extension: &str) -> &str {
    match extension {
        "rs" => "rust",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "py" | "pyi" => "python",
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "go" => "go",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_overrides_and_adds_servers() {
        let mut configured = BTreeMap::new();
        configured.insert(
            "clangd".to_string(),
            LspServerConfig {
                enabled: false,
                ..Default::default()
            },
        );
        configured.insert(
            "rust-analyzer".to_string(),
            LspServerConfig {
                command: Some(vec!["/opt/ra".into()]),
                ..Default::default()
            },
        );
        configured.insert(
            "zig".to_string(),
            LspServerConfig {
                command: Some(vec!["zls".into()]),
                extensions: Some(vec!["zig".into()]),
                ..Default::default()
            },
        );
        let specs = resolve(&configured);
        assert!(!specs["clangd"].enabled);
        assert!(!specs["clangd"].configured_command);
        assert_eq!(specs["rust-analyzer"].command, ["/opt/ra"]);
        assert_eq!(specs["rust-analyzer"].extensions, ["rs"]);
        assert!(specs["rust-analyzer"].configured_command);
        assert_eq!(specs["zig"].extensions, ["zig"]);
        assert_eq!(specs["pyright"].command, ["pyright-langserver", "--stdio"]);
        assert!(!specs["gopls"].configured_command);
        assert!(!specs["clangd"].configured && specs["zig"].configured);
    }

    #[test]
    fn program_lookup() {
        assert!(find_program("sh").is_some());
        assert!(find_program("/bin/sh").is_some());
        assert!(find_program("hae-no-such-program-xyz").is_none());
        assert!(find_program("/nonexistent/sh").is_none());
    }

    #[test]
    fn a_rustup_proxy_runs_only_with_a_toolchain_that_has_the_component() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("rustup"), "").unwrap();
        let proxy = bin.join("rust-analyzer");
        std::os::unix::fs::symlink("rustup", &proxy).unwrap();
        assert!(!runnable("rust-analyzer", &proxy, &home));
        std::fs::create_dir_all(home.join("toolchains/stable/bin")).unwrap();
        std::fs::write(home.join("toolchains/stable/bin/rust-analyzer"), "").unwrap();
        assert!(runnable("rust-analyzer", &proxy, &home));
        // A real binary of that name is not a proxy: it runs as it is.
        let real = dir.path().join("real/rust-analyzer");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, "").unwrap();
        assert!(runnable("rust-analyzer", &real, &dir.path().join("none")));
    }
}
