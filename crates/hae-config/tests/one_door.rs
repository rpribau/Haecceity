//! fix-T91r: the guard of the one door. A reader whose bytes may reach a model, a provider, a
//! child or a front end, and whose path a model, a project, a plugin or a skill can steer, opens
//! through `hae_config::opened` (`open_judged`, `read_in`, `read_judged`, `read_no_link`,
//! `read_layer`), or through the `read` and `grep` tools, whose ask the full credential gate
//! judges on the opened object. Every other call of `read_to_string`, `fs::read(`, `File::open`
//! or `OpenOptions` in the non-test code of the engine's crates is in the table below, file by
//! file, with how many there are and why none of them is such a reader. A new call fails this
//! test: move it to the door, or add it here with its reason for a reviewer to check.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `(file, calls, why)`. The reviewed table (docs/design/notes/fix-T91r.md).
const ALLOWED: &[(&str, usize, &str)] = &[
    // hae-config
    (
        "crates/hae-config/src/tree.rs",
        1,
        "`/proc/<pid>/stat`, the kernel's own record of a process (T114); no project or config file",
    ),
    (
        "crates/hae-config/src/child.rs",
        5,
        "a worktree's `gitdir` (names a folder, no content sent), the first bytes of an outside program (a decision, nothing sent), the engine's own git-attributes file in its state folder (compared, never sent) and the person's own global git attributes (`core.attributesFile` of the person's config, read with `GIT_DIR=/nonexistent`, so no project's; handed to git children as attributes, never to a model)",
    ),
    (
        "crates/hae-config/src/forge_ca.rs",
        4,
        "writes of the person's forge CA copy (O_NOFOLLOW, 0600)",
    ),
    (
        "crates/hae-config/src/keys.rs",
        7,
        "the model key file itself (the engine's own, `read_private`: no link, regular, device and inode checked) and its writes",
    ),
    (
        "crates/hae-config/src/mcp_write.rs",
        6,
        "the person's `<config>/mcp.json` read to be rewritten by the person's own command or page, and its writes",
    ),
    (
        "crates/hae-config/src/secrets.rs",
        4,
        "the secret folder's writes (ST7a); its reads go through `keys::read_private`",
    ),
    (
        "crates/hae-config/src/settings_log.rs",
        3,
        "the settings page's own log (the engine's state folder)",
    ),
    (
        "crates/hae-config/src/skills.rs",
        2,
        "the skill store's `lock.json` files (the engine's data folder, a credential-free `no_write` row): names and hashes, never sent as they are",
    ),
    (
        "crates/hae-config/src/write.rs",
        3,
        "the person's settings file read to be rewritten by the person's own command or page, and its writes",
    ),
    ("crates/hae-config/src/opened.rs", 0, "the door"),
    // hae-core
    (
        "crates/hae-core/src/blobs.rs",
        4,
        "the pictures folder (the engine's own, a credential row, which the door refuses to every reader): one read by the hash of a picture the engine judged and wrote, no link followed, a regular file, sniffed again; and its write (each `OpenOptions` counts twice, with its `OpenOptionsExt`)",
    ),
    (
        "crates/hae-core/src/chat_forget.rs",
        5,
        "the chats folder (the engine's own, a credential row): forget and its rewrite",
    ),
    (
        "crates/hae-core/src/chat_prov.rs",
        3,
        "the chats folder's provenance file (the engine's own, a credential row)",
    ),
    (
        "crates/hae-core/src/checkpoints.rs",
        4,
        "the checkpoints folder (REWIND.md R5; the engine's own, a credential row, which the door refuses to every reader): one read by a name the engine wrote, no link followed, a regular file, a copy checked against its hash; its bytes go back into the file they came from and to nobody else; and one append to its index (each `OpenOptions` counts, and `OpenOptionsExt`)",
    ),
    (
        "crates/hae-core/src/commands/config.rs",
        1,
        "the sign-in records read to mask their values (never sent)",
    ),
    (
        "crates/hae-core/src/commands/export.rs",
        1,
        "a write of the person's `/export`",
    ),
    (
        "crates/hae-core/src/commands/mcp.rs",
        9,
        "the engine's provenance, state and catalog key files, `/dev/urandom`, and the person's `<config>/mcp.json` for `/mcp` (the person's own command)",
    ),
    (
        "crates/hae-core/src/commands/memory.rs",
        1,
        "the memory folder's sizes for `/memory` (a count, never the text)",
    ),
    (
        "crates/hae-core/src/commands/ontology.rs",
        1,
        "the knowledge folder's proposals (the engine's own, a credential row)",
    ),
    (
        "crates/hae-core/src/hooks.rs",
        2,
        "test code below an indented `#[cfg(test)]`",
    ),
    (
        "crates/hae-core/src/isolation.rs",
        1,
        "one of the kernel's own settings under `/proc/sys` (Linux: whether the isolation can be built), never sent",
    ),
    (
        "crates/hae-core/src/knowledge.rs",
        3,
        "the knowledge folder's notice files and a trace file (the engine's own)",
    ),
    (
        "crates/hae-core/src/ledger.rs",
        1,
        "a write of the engine's ledger",
    ),
    (
        "crates/hae-core/src/notes.rs",
        5,
        "the chats folder's notes file (the engine's own, a credential row)",
    ),
    (
        "crates/hae-core/src/permission.rs",
        3,
        "the person's layer files scanned for a written key (a decision, never sent: T90-003), the engine's own list of files written unasked (its state folder: names and times) and an approved bound file hashed (a hash only)",
    ),
    (
        "crates/hae-core/src/run.rs",
        1,
        "the engine's learned limits file",
    ),
    (
        "crates/hae-core/src/session.rs",
        7,
        "the sessions folder (the engine's own, a credential row); one of them opens a file or folder only to sync it (REWIND.md §5.5), nothing is read; three are the one read of `retitle` (PG2: a person's new title for a closed chat; no link followed, a regular file, the id and the project checked), whose text goes back into the same file and to nobody else, and of `ChatHeads` and `refile` (SB3: a chat's title, times and project for the person's list, and its move to another project) (`OpenOptions` counts twice, with its `OpenOptionsExt`)",
    ),
    (
        "crates/hae-core/src/staging.rs",
        2,
        "the engine's staging file",
    ),
    (
        "crates/hae-core/src/team.rs",
        7,
        "a team clone's files (checked out with core.symlinks=false, below a `no_write` row; its withdrawals too, T65-002), its publishing key (a credential row) and the engine's own team folder: `engine.json` (read again under its lock, T102-001) and the kept forge writes with their send lock (T102-005)",
    ),
    (
        "crates/hae-core/src/trace.rs",
        3,
        "the engine's own trace files",
    ),
    (
        "crates/hae-core/src/trust_state.rs",
        1,
        "the trust store's manifest (the engine's own)",
    ),
    (
        "crates/hae-core/src/trust_store.rs",
        6,
        "hashes of approved items and the trust store's own records (a hash, or the person's ask screen)",
    ),
    // the rest of the engine
    (
        "crates/hae-forge/src/auth.rs",
        7,
        "the forge sign-in folder (the engine's own, a credential row)",
    ),
    (
        "crates/hae-forge/src/host.rs",
        1,
        "the person's CA file for a forge host (sent nowhere)",
    ),
    ("crates/hae-forge/src/rest.rs", 1, "the engine's REST cache"),
    (
        "crates/hae-host/src/catalog.rs",
        3,
        "the engine's catalog provenance file",
    ),
    (
        "crates/hae-serve/src/term/env.rs",
        1,
        "`/etc/shells`, the system's list of shells: decides which shell a terminal of the page starts, never sent (TM2)",
    ),
    (
        "crates/hae-serve/src/run.rs",
        2,
        "no read: the page `hae serve --open` hands to the browser, written new (0600) in the pairing folder, a credential row (T113-002; `OpenOptions` counts twice, with its `OpenOptionsExt`)",
    ),
    (
        "crates/hae-knowledge/src/extract/git.rs",
        1,
        "a worktree's `commondir` (a path, judged inside the repository before git runs)",
    ),
    (
        "crates/hae-knowledge/src/journal.rs",
        1,
        "the knowledge folder's journal (the engine's own, a credential row)",
    ),
    (
        "crates/hae-knowledge/src/registry.rs",
        7,
        "the knowledge registry and a repository's identity secret (the engine's own)",
    ),
    (
        "crates/hae-knowledge/src/safe_git.rs",
        5,
        "`.git`, `commondir`, `alternates`, `gitdir`: paths judged inside the project's repository before a git child (under the isolation) reads anything; the text is never sent",
    ),
    (
        "crates/hae-knowledge/src/sqlite/mod.rs",
        2,
        "a write of the knowledge store",
    ),
    (
        "crates/hae-mcp/src/auth.rs",
        3,
        "the MCP sign-in folder (the engine's own, a credential row)",
    ),
    (
        "crates/hae-net/src/cache.rs",
        5,
        "the web cache (the engine's own)",
    ),
    ("crates/hae-net/src/log.rs", 2, "a write of the web log"),
    (
        "crates/hae-provider/src/claude_code/setup.rs",
        3,
        "a child's pipe (2) and the system CA bundle",
    ),
    (
        "crates/hae-provider/src/claude_code/shape.rs",
        1,
        "a write of a debug log",
    ),
    (
        "crates/hae-provider/src/http.rs",
        1,
        "`SSL_CERT_FILE` from the environment (certificates, sent nowhere)",
    ),
    (
        "crates/hae-search/src/config.rs",
        1,
        "the search helper's own config",
    ),
    (
        "crates/hae-search/src/main.rs",
        3,
        "the search helper's own data",
    ),
    (
        "crates/hae-skills/src/store.rs",
        3,
        "the skill store's lock (the engine's own)",
    ),
    (
        "crates/hae-team/src/history.rs",
        1,
        "the engine's history cache",
    ),
    (
        "crates/hae-team/src/lib.rs",
        1,
        "a team clone's file (core.symlinks=false)",
    ),
    (
        "crates/hae-team/src/repo.rs",
        3,
        "the engine's askpass ticket",
    ),
    (
        "crates/hae-team/src/sign.rs",
        3,
        "the team's signing key (a credential row)",
    ),
    (
        "crates/hae-team/src/state.rs",
        1,
        "the team's state file (the engine's own)",
    ),
    (
        "crates/hae-tools/src/truncate.rs",
        3,
        "the spill files of the engine's own tool output",
    ),
    (
        "crates/hae-web/src/registry.rs",
        1,
        "the person's source registry in the config folder (a `no_write` row)",
    ),
    // the `hae` command: the person's own command line
    (
        "crates/hae/src/forge_cmd.rs",
        1,
        "`hae forge`: the person's CA file",
    ),
    (
        "crates/hae/src/main.rs",
        6,
        "`hae run --file`, a prompt file, a trace replay: paths the person types; a write of the person's log",
    ),
    (
        "crates/hae/src/mcp_cmd.rs",
        1,
        "`hae mcp import <file>`: the person's path",
    ),
    (
        "crates/hae/src/team_cmd.rs",
        2,
        "no read: `hae team export` writes the board where the person says, a new file, through no link (`OpenOptions` counts twice, with its `OpenOptionsExt`)",
    ),
    (
        "crates/hae/src/web_cmd.rs",
        3,
        "`hae web`: the person's registry file and its write",
    ),
    // hae-isolation
    (
        "crates/hae-isolation/src/linux/walk.rs",
        3,
        "the kernel's `status` and `stat` of a program under the policy (Linux: its umask, its parent), in the supervisor, never sent; and `/proc/<pid>/fdinfo/<n>` (T124-005, `holds_master`): the `tty-index` of a pseudo-terminal master, parsed to a number and compared; the path is built from the kernel's pid and descriptor numbers (never a name a command gives), and nothing of the text is kept, sent, logged or shown",
    ),
    (
        "crates/hae-isolation/src/linux/sessions.rs",
        2,
        "the kernel's `/proc/<pid>/comm` and `/proc/<pid>/net/unix` (Linux, T117-004: which program is a multiplexer, and the name of each socket it holds), in the supervisor: compared to refuse a call, never sent",
    ),
];

const CALLS: &[&str] = &["read_to_string", "fs::read(", "File::open", "OpenOptions"];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" && !name.ends_with("_tests") {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            out.push(path);
        }
    }
}

/// The calls in the non-test code of `text`: up to the first test module at the start of a line (a
/// test-only item above it hides nothing below it), comment lines left out.
fn calls(text: &str) -> usize {
    let end = ["#[cfg(test)]\nmod ", "#[cfg(test)]\n#[path"]
        .iter()
        .filter_map(|m| text.find(m))
        .min()
        .unwrap_or(text.len());
    text[..end]
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .map(|l| CALLS.iter().map(|c| l.matches(c).count()).sum::<usize>())
        .sum()
}

#[test]
fn every_file_read_outside_the_door_is_in_the_reviewed_table() {
    let root = workspace();
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for crate_dir in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        let name = crate_dir.file_name().to_string_lossy().into_owned();
        if name.starts_with("hae-fixture") {
            continue;
        }
        let mut files = Vec::new();
        sources(&crate_dir.path().join("src"), &mut files);
        for file in files {
            let n = calls(&std::fs::read_to_string(&file).unwrap());
            let rel = file
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if n > 0 {
                found.insert(rel, n);
            }
        }
    }
    assert!(
        found.len() > 20,
        "the guard found almost nothing: {found:?}"
    );
    let allowed: BTreeMap<&str, usize> = ALLOWED.iter().map(|(f, n, _)| (*f, *n)).collect();
    let mut wrong = Vec::new();
    for (file, n) in &found {
        match allowed.get(file.as_str()) {
            Some(a) if a == n => {}
            Some(a) => wrong.push(format!(
                "{file}: {n} calls, the table allows {a}: a new one goes through \
                 hae_config::opened, or the table's row is reviewed again"
            )),
            None => wrong.push(format!(
                "{file}: {n} calls and no row: read through hae_config::opened::open_judged, or \
                 add a row with its reason"
            )),
        }
    }
    for (file, a) in &allowed {
        if *a > 0 && !found.contains_key(*file) {
            wrong.push(format!(
                "{file}: in the table, no call left: remove the row"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// ATTACH-STEER-IMAGES.md R1: what a person attaches is opened by `hae_tools`' `open_for_person`
/// alone, so the engine's attachment code opens, reads and lists nothing itself.
#[test]
fn the_attachment_code_touches_no_file() {
    let src = workspace().join("crates/hae-core/src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    files.retain(|f| {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy();
        // REWIND.md R2: `hae_tools`' writer alone puts a file back.
        rel.starts_with("attach") || rel.starts_with("rewind/")
    });
    assert!(!files.is_empty(), "hae-core has no attach*.rs");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(calls(&text), 0, "{}", file.display());
        let own: Vec<&str> = (text.lines())
            .filter(|l| !l.trim_start().starts_with("//"))
            .filter(|l| {
                ["fs::", "read_dir", " File::"]
                    .iter()
                    .any(|c| l.contains(c))
            })
            .collect();
        assert!(own.is_empty(), "{}: {own:?}", file.display());
    }
}

#[test]
fn the_guard_counts_what_it_says() {
    let text = "fn a() { std::fs::read_to_string(p); std::fs::read(q); }\n// File::open(x)\n\
                #[cfg(test)]\nmod tests { fn b() { File::open(y); } }\n";
    assert_eq!(calls(text), 2);
    let below = format!("#[cfg(test)]\nfn only_a_test() {{}}\n{text}");
    assert_eq!(calls(&below), 2, "a test-only item hides nothing below it");
}
