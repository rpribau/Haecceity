//! UI7a (UI.md §6.2): the committed web bundle `crates/hae-serve/web/` was built from the current `ui/`
//! sources, and is safe to serve under the server's CSP. Needs no Node. It proves the sources did not change since
//! the last build, not that the bundle came from them (the release rebuild in the container proves that).

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files `ui/vite.config.ts::sourceFiles` hashes, relative to `ui/`, sorted bytewise.
fn source_files(ui: &Path) -> Vec<String> {
    fn walk(ui: &Path, rel: &str, out: &mut Vec<String>) {
        let mut entries: Vec<_> = std::fs::read_dir(ui.join(rel))
            .unwrap()
            .map(|e| e.unwrap())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = format!("{rel}/{}", entry.file_name().to_str().unwrap());
            let kind = entry.file_type().unwrap();
            assert!(
                !kind.is_symlink(),
                "{path}: a symlink in ui/src is not allowed"
            );
            if kind.is_dir() {
                walk(ui, &path, out);
            } else if kind.is_file() {
                out.push(path);
            }
        }
    }
    let mut files: Vec<String> = [
        "index.html",
        "terminal.html",
        "package.json",
        "package-lock.json",
        "vite.config.ts",
        "tsconfig.json",
    ]
    .map(String::from)
    .to_vec();
    walk(ui, "src", &mut files);
    files.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    files
}

fn sources_sha256(ui: &Path) -> String {
    let mut hash = Sha256::new();
    for path in source_files(ui) {
        let bytes = std::fs::read(ui.join(&path)).unwrap();
        hash.update(path.as_bytes());
        hash.update([0u8]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn the_bundle_is_built_from_the_current_sources() {
    let build: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repo().join("crates/hae-serve/web/BUILD.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        build["sources_sha256"].as_str(),
        Some(sources_sha256(&repo().join("ui")).as_str()),
        "crates/hae-serve/web is stale: run ui/tools/build.sh (UI.md §6.2) and commit the result"
    );
    assert!(build["vite"].is_string());
}

/// UI.md §8: the notices served at `/licenses.txt` belong to this bundle: one block per entry of
/// `THIRD-PARTY.json`, in its order, each with a licence text (both files come from the same build,
/// which the staleness check above ties to the sources).
#[test]
fn row_licences_the_notices_cover_every_bundled_entry() {
    let web = repo().join("crates/hae-serve/web");
    let list: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(web.join("THIRD-PARTY.json")).unwrap())
            .unwrap();
    let notices = std::fs::read_to_string(web.join("THIRD-PARTY-NOTICES.txt")).unwrap();
    let mut from = 0;
    for entry in &list {
        let head = format!(
            "{} {} ({})\n",
            entry["name"].as_str().unwrap(),
            entry["version"].as_str().unwrap(),
            entry["license"].as_str().unwrap()
        );
        let at = notices[from..]
            .find(&head)
            .unwrap_or_else(|| panic!("no notice for {head:?} (in THIRD-PARTY.json order)"));
        from += at + head.len();
    }
    assert!(!list.is_empty());
}

#[test]
fn index_html_is_safe_under_the_csp_and_complete() {
    let web = repo().join("crates/hae-serve/web");
    for name in ["index.html", "terminal.html"] {
        document_is_safe(&web, name);
    }
    for file in ["THIRD-PARTY.json", "THIRD-PARTY-NOTICES.txt"] {
        assert!(web.join(file).is_file(), "{file} missing");
    }
}

fn document_is_safe(web: &Path, name: &str) {
    let html = std::fs::read_to_string(web.join(name)).unwrap();
    let lower = html.to_ascii_lowercase();
    for (at, _) in lower.match_indices("<script") {
        let tag = &lower[at..at + lower[at..].find('>').unwrap()];
        assert!(tag.contains(" src="), "inline <script> in {name}: {tag}");
    }
    assert!(!lower.contains("style="), "a style= attribute in {name}");
    assert!(!lower.contains("<style"), "a <style> element in {name}");
    let mut referenced = 0;
    for quote in ["src=\"", "href=\""] {
        for (at, _) in html.match_indices(quote) {
            let value = &html[at + quote.len()..];
            let value = &value[..value.find('"').unwrap()];
            if let Some(asset) = value.strip_prefix('/') {
                assert!(
                    web.join(asset).is_file(),
                    "{name} names a missing file: {value}"
                );
                referenced += 1;
            } else {
                assert!(
                    value.starts_with("data:"),
                    "{name} loads from elsewhere: {value}"
                );
            }
        }
    }
    assert!(referenced >= 2, "{name} references no script or stylesheet");
}

#[test]
fn the_bundle_stays_small() {
    fn size(dir: &Path) -> u64 {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() {
                    size(&e.path())
                } else {
                    e.metadata().unwrap().len()
                }
            })
            .sum()
    }
    let total = size(&repo().join("crates/hae-serve/web"));
    assert!(
        // 0.3.2: the terminal emulator's document is 0.36 MiB of it (TERMINAL-PANE.md).
        // 0.3.2: raised from 2 MiB; the settings rows of 0.3.2 needed it.
        // 2.25 MiB since SB0: the owner lets it grow for the projects in the sidebar (SIDEBAR.md Q8).
        total <= 2304 * 1024,
        "web bundle is {total} bytes (limit 2.25 MiB)"
    );
}
