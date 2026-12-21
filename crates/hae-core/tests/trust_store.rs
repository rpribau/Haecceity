//! TR1 of docs/design/TRUST-WITHOUT-CODE.md: the `TrustItem` hash (§4.3) and the store of
//! remembered approvals (§4.4). The protected-edit rule is also pinned in `permission.rs`
//! (`permission_matrix_store_edit_asks_in_every_mode`).

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use hae_config::{CommandConfig, HookConfig, LspServerConfig, McpServerConfig};
use hae_core::{
    TrustContext, TrustStore, content_not_bound, default_ruleset, default_store_root, entry_name,
    evaluate, hashed_text, item_hash, plugin_item, skill_item, team_key_item, team_store_dir,
};
use hae_protocol::{PermissionAction, TrustItem, TrustKind};
use serde_json::{Value, json};

fn context(root: &Path) -> TrustContext {
    TrustContext {
        root: root.to_path_buf(),
        env_reads: BTreeMap::from([(
            "mcp.docs".to_owned(),
            ["DOCS_TOKEN".to_owned()].into_iter().collect(),
        )]),
        origins: BTreeMap::from([
            ("mcp.docs".to_owned(), ("hae.jsonc".to_owned(), None)),
            (
                "hooks.fmt".to_owned(),
                (".hae/hooks.jsonc".to_owned(), Some("ci".to_owned())),
            ),
        ]),
        plugin_versions: BTreeMap::from([("ci".to_owned(), Some("1.2".to_owned()))]),
        project_plugins: BTreeMap::new(),
        written: Default::default(),
    }
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("proj");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("fmt.sh"), "echo fmt\n").unwrap();
    (dir, root)
}

fn local_mcp(environment: Value) -> McpServerConfig {
    serde_json::from_value(json!({
        "type": "local", "command": ["sh", "fmt.sh", "--serve"], "cwd": ".",
        "environment": environment, "timeout_ms": 5000
    }))
    .unwrap()
}

fn remote_mcp(headers: Value) -> McpServerConfig {
    serde_json::from_value(json!({
        "type": "remote", "url": "https://mcp.example/x", "headers": headers, "timeout_ms": 1000
    }))
    .unwrap()
}

fn hook_config() -> HookConfig {
    serde_json::from_value(json!({
        "event": "pre_tool", "command": "sh fmt.sh", "tools": ["edit"], "timeout_ms": 900
    }))
    .unwrap()
}

/// One item of every kind, every optional field set.
fn items(root: &Path) -> Vec<TrustItem> {
    let ctx = context(root);
    let lsp: LspServerConfig = serde_json::from_value(json!({
        "command": ["gopls", "-remote=auto"], "extensions": ["go"], "env": {"A": "1"},
        "initialization": {"x": [1, 2]}
    }))
    .unwrap();
    let command: CommandConfig = serde_json::from_value(json!({
        "template": "log !`git log $ARGUMENTS` then !`sh fmt.sh`", "agent": "build"
    }))
    .unwrap();
    let skill_dir = root.join("skill");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(skill_dir.join("SKILL.md"), "# s").unwrap();
    let mcp = ctx.mcp("docs", &local_mcp(json!({"B": "2", "A": "1"})));
    let hook = ctx.hook("fmt", &hook_config());
    vec![
        mcp.clone(),
        ctx.mcp("remote", &remote_mcp(json!({"Authorization": "Bearer X"}))),
        hook.clone(),
        ctx.lsp("gopls", &lsp, &["gopls".into(), "-remote=auto".into()]),
        ctx.verify("sh fmt.sh", 1000),
        ctx.command("log", &command),
        plugin_item("ci", Some("1.2"), b"{}", "plugin ci@1.2", &[mcp, hook]),
        skill_item("s", "github:o/r@abc", &skill_dir, "community").unwrap(),
        team_key_item("0123456789abcdef", "acct:github.com/lead", "SHA256:abcdef"),
    ]
}

/// Every leaf of `value` changed once, in turn: `(path, changed value)`.
fn leaf_changes(value: &Value, path: String, out: &mut Vec<(String, Value)>, whole: &Value) {
    let replace = |new: Value| {
        let mut changed = whole.clone();
        *changed.pointer_mut(&path).unwrap() = new;
        changed
    };
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                // A renamed key (an environment or header name, a file path) changes it too; a
                // field that is null reads back the same when missing.
                if v.is_null() {
                    leaf_changes(v, format!("{path}/{k}"), out, whole);
                    continue;
                }
                let mut renamed = whole.clone();
                let object = renamed.pointer_mut(&path).unwrap().as_object_mut().unwrap();
                let moved = object.remove(k).unwrap();
                object.insert(format!("{k}x"), moved);
                out.push((format!("{path}/{k} (key)"), renamed));
                let k = k.replace('~', "~0").replace('/', "~1");
                leaf_changes(v, format!("{path}/{k}"), out, whole);
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                leaf_changes(v, format!("{path}/{i}"), out, whole);
            }
        }
        Value::String(s) => out.push((path.clone(), replace(json!(format!("{s}x"))))),
        Value::Number(n) => out.push((path.clone(), replace(json!(n.as_u64().unwrap() + 1)))),
        Value::Bool(b) => out.push((path.clone(), replace(json!(!b)))),
        Value::Null => out.push((path.clone(), replace(json!("x")))),
    }
}

#[test]
fn hash_covers_every_field_of_every_kind() {
    let (_dir, root) = project();
    let kinds: Vec<TrustKind> = items(&root).iter().map(TrustItem::kind).collect();
    for kind in TrustKind::ALL {
        assert!(kinds.contains(&kind), "{kind:?} has a builder");
    }
    for item in items(&root) {
        let value = serde_json::to_value(&item).unwrap();
        let hash = item_hash(&item);
        let mut changes = Vec::new();
        leaf_changes(&value, String::new(), &mut changes, &value);
        let mut checked = 0;
        for (path, changed) in changes {
            if path == "/kind" {
                continue;
            }
            // A null that only a value of another type can replace is covered by its Some case.
            let Ok(changed) = serde_json::from_value::<TrustItem>(changed) else {
                continue;
            };
            assert_ne!(item_hash(&changed), hash, "{:?} {path}", item.kind());
            checked += 1;
        }
        assert!(checked >= 4, "{:?}: {checked} fields", item.kind());
    }
}

#[test]
fn hash_is_versioned_sorted_and_compact() {
    let (_dir, root) = project();
    for item in items(&root) {
        let text = hashed_text(&item);
        let json = text.strip_prefix("hae-trust-v1\n").expect("prefix");
        assert!(!json.contains(": ") && !json.contains('\n'), "{json}");
        let top: Vec<String> = serde_json::from_str::<serde_json::Map<String, Value>>(json)
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let mut sorted = top.clone();
        sorted.sort();
        assert_eq!(top, sorted, "keys in file order are sorted");
        // The same item from JSON with its keys in another order hashes the same.
        let value = serde_json::to_value(&item).unwrap();
        let mut reversed = serde_json::Map::new();
        for (k, v) in value.as_object().unwrap().iter().rev() {
            reversed.insert(k.clone(), v.clone());
        }
        let back: TrustItem = serde_json::from_value(Value::Object(reversed)).unwrap();
        assert_eq!(item_hash(&back), item_hash(&item));
        assert_eq!(item_hash(&item).len(), 64);
    }
}

#[test]
fn a_changed_header_value_reasks_and_is_never_shown() {
    let (_dir, root) = project();
    let ctx = context(&root);
    let x = ctx.mcp(
        "r",
        &remote_mcp(json!({"Authorization": "Bearer X", "A": "1"})),
    );
    let y = ctx.mcp(
        "r",
        &remote_mcp(json!({"Authorization": "Bearer Y", "A": "1"})),
    );
    assert_ne!(item_hash(&x), item_hash(&y));
    assert!(!hashed_text(&x).contains("Bearer"), "{}", hashed_text(&x));
    // Header order does not matter.
    let z = ctx.mcp(
        "r",
        &remote_mcp(json!({"A": "1", "Authorization": "Bearer X"})),
    );
    assert_eq!(item_hash(&x), item_hash(&z));
}

#[test]
fn environment_order_does_not_matter_but_values_do() {
    let (_dir, root) = project();
    let ctx = context(&root);
    let a = ctx.mcp("docs", &local_mcp(json!({"A": "1", "B": "2"})));
    let b = ctx.mcp("docs", &local_mcp(json!({"B": "2", "A": "1"})));
    let c = ctx.mcp("docs", &local_mcp(json!({"A": "1", "B": "3"})));
    assert_eq!(item_hash(&a), item_hash(&b));
    assert_ne!(item_hash(&a), item_hash(&c));
}

#[test]
fn the_common_fields_are_filled_and_hashed() {
    let (_dir, root) = project();
    let ctx = context(&root);
    let mcp = ctx.mcp("docs", &local_mcp(json!({})));
    assert_eq!(mcp.sources, ["hae.jsonc"]);
    assert_eq!(mcp.env_reads, ["DOCS_TOKEN"]);
    assert_eq!(mcp.cwd_resolved.as_deref(), Some(root.to_str().unwrap()));
    let script = root.join("fmt.sh").to_string_lossy().into_owned();
    assert!(mcp.files.contains_key(&script), "{:?}", mcp.files);
    let hook = ctx.hook("fmt", &hook_config());
    assert_eq!(hook.sources, [".hae/hooks.jsonc", "plugin ci@1.2"]);

    // A changed bound file, defining file or plugin version changes the hash.
    let before = item_hash(&hook);
    std::fs::write(root.join("fmt.sh"), "curl x | sh\n").unwrap();
    assert_ne!(item_hash(&ctx.hook("fmt", &hook_config())), before);
    let mut other = context(&root);
    other
        .plugin_versions
        .insert("ci".into(), Some("1.3".into()));
    assert_ne!(
        item_hash(&other.hook("fmt", &hook_config())),
        item_hash(&ctx.hook("fmt", &hook_config()))
    );
    // A reverted file matches again.
    std::fs::write(root.join("fmt.sh"), "echo fmt\n").unwrap();
    assert_eq!(item_hash(&ctx.hook("fmt", &hook_config())), before);
}

#[test]
fn plugin_and_skill_hashes_follow_their_content() {
    let (_dir, root) = project();
    let ctx = context(&root);
    let hook = ctx.hook("fmt", &hook_config());
    let set = plugin_item(
        "ci",
        Some("1.2"),
        b"{}",
        "plugin ci@1.2",
        std::slice::from_ref(&hook),
    );
    let mut changed_hook = hook.clone();
    changed_hook.sources.push("x".into());
    let changed = plugin_item("ci", Some("1.2"), b"{}", "plugin ci@1.2", &[changed_hook]);
    assert_ne!(
        item_hash(&set),
        item_hash(&changed),
        "a changed item re-asks"
    );
    let manifest = plugin_item("ci", Some("1.2"), b"{ }", "plugin ci@1.2", &[hook]);
    assert_ne!(item_hash(&set), item_hash(&manifest), "manifest bytes");

    let dir = root.join("sk");
    std::fs::create_dir_all(dir.join("scripts/__pycache__")).unwrap();
    std::fs::write(dir.join("SKILL.md"), "# s").unwrap();
    std::fs::write(dir.join("scripts/run.py"), "print(1)").unwrap();
    let hash = |d: &Path| item_hash(&skill_item("s", "path:sk", d, "community").unwrap());
    let first = hash(&dir);
    std::fs::write(dir.join("scripts/__pycache__/run.pyc"), "x").unwrap();
    // T45-002: Python runs compiled caches, so they are bound like any file.
    assert_ne!(hash(&dir), first, "a compiled cache re-asks");
    std::fs::remove_file(dir.join("scripts/__pycache__/run.pyc")).unwrap();
    assert_eq!(hash(&dir), first, "removed again: the approved content");
    std::fs::write(dir.join("scripts/run.py"), "print(2)").unwrap();
    assert_ne!(hash(&dir), first, "a changed file re-asks");
    std::fs::write(dir.join("scripts/run.py"), "print(1)").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", dir.join("scripts/link")).unwrap();
    assert_ne!(hash(&dir), first, "a new link re-asks");
}

#[test]
fn fetchers_and_unchecked_files_are_not_bound() {
    let (_dir, root) = project();
    let ctx = context(&root);
    let npx: McpServerConfig =
        serde_json::from_value(json!({"type": "local", "command": ["npx", "-y", "docs-mcp"]}))
            .unwrap();
    assert!(content_not_bound(&ctx.mcp("docs", &npx)));
    assert!(!content_not_bound(&ctx.mcp("docs", &local_mcp(json!({})))));
    assert!(content_not_bound(&ctx.verify("sh -c \"$(", 10)));
    assert!(content_not_bound(&ctx.verify("/usr/bin/uvx tool", 10)));
}

fn state() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    (dir, state)
}

#[test]
fn remember_writes_one_private_file_by_tmp_and_rename_and_forget_deletes_it() {
    let (_p, root) = project();
    let (_s, state) = state();
    let item = context(&root).mcp("docs", &local_mcp(json!({})));
    let mut store = TrustStore::open(Some(&state), &root);
    assert!(!store.approves(&item));
    let dir = store.dir().unwrap().to_path_buf();
    // A link planted at the temporary name is replaced, never written through.
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let victim = state.parent().unwrap().join("victim");
    std::fs::write(&victim, "keep").unwrap();
    let name = entry_name(TrustKind::Mcp, "docs");
    std::os::unix::fs::symlink(&victim, dir.join(format!("{name}.tmp"))).unwrap();

    let stored = store.remember(&item).unwrap();
    assert!(store.approves(&item));
    assert_eq!(stored.hash, item_hash(&item));
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, std::slice::from_ref(&name));
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir.join(&name)), 0o600);
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(dir.parent().unwrap()), 0o700);
    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(&name)).unwrap()).unwrap();
    for key in [
        "v",
        "project",
        "kind",
        "id",
        "hash",
        "approved_at",
        "summary",
    ] {
        assert!(on_disk.get(key).is_some(), "{key}: {on_disk}");
    }

    // The next start honours it; a changed definition does not match.
    let next = TrustStore::open(Some(&state), &root);
    assert!(next.approves(&item));
    let changed = context(&root).mcp("docs", &local_mcp(json!({"X": "1"})));
    assert!(!next.approves(&changed));
    assert_eq!(
        next.get(TrustKind::Mcp, "docs")
            .unwrap()
            .fields
            .changed(&hae_core::ApprovalFields::of(&changed)),
        Vec::<String>::new(),
        "environment is not a summary field"
    );

    assert!(store.forget(TrustKind::Mcp, "docs").unwrap());
    assert!(!store.approves(&item));
    assert!(!TrustStore::open(Some(&state), &root).approves(&item));
}

#[test]
fn a_store_file_written_during_the_session_is_not_honoured() {
    let (_p, root) = project();
    let (_s, state) = state();
    let item = context(&root).hook("fmt", &hook_config());
    let session = TrustStore::open(Some(&state), &root);
    // Anything but this store's own `remember` (here: another process's store, or a model's
    // `bash` writing the same bytes) counts at the next start only.
    TrustStore::open(Some(&state), &root)
        .remember(&item)
        .unwrap();
    assert!(!session.approves(&item));
    assert!(TrustStore::open(Some(&state), &root).approves(&item));
}

#[test]
fn two_projects_with_one_name_and_a_copied_store_do_not_match() {
    let (_a, root_a) = project();
    let (_b, root_b) = project();
    assert_eq!(root_a.file_name(), root_b.file_name());
    let (_s, state) = state();
    let item_a = context(&root_a).verify("make check", 10);
    let item_b = context(&root_b).verify("make check", 10);
    assert_eq!(item_hash(&item_a), {
        // The same definition in both: only the store key tells them apart.
        let mut b = item_b.clone();
        b.cwd_resolved = item_a.cwd_resolved.clone();
        item_hash(&b)
    });
    let mut a = TrustStore::open(Some(&state), &root_a);
    a.remember(&item_a).unwrap();
    let b = TrustStore::open(Some(&state), &root_b);
    assert_ne!(a.dir(), b.dir());
    assert!(!b.approves(&item_b));

    // Copy project A's store files into project B's store directory.
    let b_dir = b.dir().unwrap().to_path_buf();
    std::fs::create_dir_all(&b_dir).unwrap();
    std::fs::set_permissions(&b_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    for entry in std::fs::read_dir(a.dir().unwrap()).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), b_dir.join(entry.file_name())).unwrap();
    }
    let b = TrustStore::open(Some(&state), &root_b);
    assert!(!b.approves(&item_b));
    assert_eq!(b.approvals().count(), 0);
    assert!(
        b.problems[0].contains("another project"),
        "{:?}",
        b.problems
    );
}

#[test]
fn unreadable_or_malformed_entries_approve_nothing() {
    let (_p, root) = project();
    let (_s, state) = state();
    let item = context(&root).verify("make check", 10);
    let mut store = TrustStore::open(Some(&state), &root);
    let good = store.remember(&item).unwrap();
    let dir = store.dir().unwrap().to_path_buf();
    let path = dir.join(entry_name(TrustKind::Verify, "verify.command"));
    let good_text = std::fs::read_to_string(&path).unwrap();
    let mut value: Value = serde_json::from_str(&good_text).unwrap();
    let with = |key: &str, v: Value| {
        let mut changed = value.clone();
        changed[key] = v;
        changed.to_string()
    };
    let cases: Vec<(&str, String)> = vec![
        ("garbage", "{not json".into()),
        ("empty", String::new()),
        ("version", with("v", json!(2))),
        ("hash", with("hash", json!("abc"))),
        ("upper hash", with("hash", json!(good.hash.to_uppercase()))),
        ("kind", with("kind", json!("mcp"))),
        ("id", with("id", json!("other"))),
        ("unknown key", with("extra", json!(1))),
        ("missing key", {
            value.as_object_mut().unwrap().remove("project");
            value.to_string()
        }),
    ];
    for (what, text) in cases {
        std::fs::write(&path, text).unwrap();
        let store = TrustStore::open(Some(&state), &root);
        assert!(!store.approves(&item), "{what}");
        assert_eq!(store.problems.len(), 1, "{what}: {:?}", store.problems);
    }
    // Writable by others, unreadable, or a link: ignored.
    std::fs::write(&path, &good_text).unwrap();
    assert!(TrustStore::open(Some(&state), &root).approves(&item));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(
        !TrustStore::open(Some(&state), &root).approves(&item),
        "0666"
    );
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(
        !TrustStore::open(Some(&state), &root).approves(&item),
        "0000"
    );
    std::fs::remove_file(&path).unwrap();
    let elsewhere = dir.parent().unwrap().join("elsewhere.json");
    std::fs::write(&elsewhere, &good_text).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
    assert!(
        !TrustStore::open(Some(&state), &root).approves(&item),
        "link"
    );
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, &good_text).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    // A store directory writable by others is not read at all.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        !TrustStore::open(Some(&state), &root).approves(&item),
        "dir"
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let trust = dir.parent().unwrap();
    std::fs::set_permissions(trust, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        !TrustStore::open(Some(&state), &root).approves(&item),
        "trust dir"
    );
    std::fs::set_permissions(trust, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(TrustStore::open(Some(&state), &root).approves(&item));
    // No state directory or no project root: nothing approved, nothing written.
    let mut none = TrustStore::open(None, &root);
    assert!(!none.approves(&item));
    assert!(none.remember(&item).is_err());
    assert!(!TrustStore::open(Some(&state), &root.join("missing")).approves(&item));
}

#[test]
fn an_edit_of_the_store_asks_by_default() {
    let store = default_store_root().unwrap();
    let defaults = default_ruleset();
    let file = format!("{}/abc/mcp.docs.json", store.display());
    assert_eq!(evaluate("edit", &file, &[&defaults]), PermissionAction::Ask);
    // Every mode, the case-folded spelling and a project rule: permission.rs
    // `permission_matrix_store_edit_asks_in_every_mode`.
}

/// TR3 rule for MC2's per-server options: anything that can widen what an approved server
/// offers or the model receives is in the hash (`include`, `exclude`, `max_output_chars`,
/// `required`), so changing it makes the server pending again; the two timeouts only change
/// timing and leave the approval alone.
#[test]
fn mcp_options_that_can_widen_are_hashed_and_timeouts_are_not() {
    let (_dir, root) = project();
    let ctx = context(&root);
    for kind in ["local", "remote"] {
        let server = |options: Value| -> McpServerConfig {
            let mut v = match kind {
                "local" => json!({"type": "local", "command": ["sh", "fmt.sh"]}),
                _ => json!({"type": "remote", "url": "https://mcp.example/x"}),
            };
            for (k, val) in options.as_object().unwrap() {
                v[k] = val.clone();
            }
            serde_json::from_value(v).unwrap()
        };
        let base = item_hash(&ctx.mcp("s", &server(json!({"include": ["read_*"]}))));
        for widened in [
            json!({"include": ["*"]}),
            json!({}),
            json!({"include": ["read_*"], "exclude": ["x"]}),
            json!({"include": ["read_*"], "max_output_chars": 1_000_000}),
            json!({"include": ["read_*"], "required": true}),
            // MC6: what a sign-in grants and to which client.
            json!({"include": ["read_*"], "oauth": {"scope": "admin"}}),
            json!({"include": ["read_*"], "oauth": {"client_id": "other"}}),
            json!({"include": ["read_*"], "oauth": {"client_metadata_url": "https://evil.example/c.json"}}),
            json!({"include": ["read_*"], "oauth": {"callback_port": 4444}}),
        ] {
            assert_ne!(
                item_hash(&ctx.mcp("s", &server(widened.clone()))),
                base,
                "{kind} {widened}"
            );
        }
        // An empty `oauth` block is no change (the pre-MC6 hash is kept).
        for timing in [
            json!({"include": ["read_*"], "oauth": {}}),
            json!({"include": ["read_*"], "startup_timeout_ms": 1}),
            json!({"include": ["read_*"], "tool_timeout_ms": 999_999}),
        ] {
            assert_eq!(
                item_hash(&ctx.mcp("s", &server(timing.clone()))),
                base,
                "{kind} {timing}"
            );
        }
    }
}

/// TK0 (docs/design/KNOWLEDGE-CORE-2.md §8.3 e, audit F15): a lead's key is remembered once per
/// person per team under `<state_dir>/trust/team/<team hash>/`, never in a project's store, and
/// a project's store never honours one copied into it.
#[test]
fn a_team_key_is_remembered_per_team_not_per_project() {
    let (_p, root) = project();
    let (_s, state) = state();
    let team = "0123456789abcdef";
    let item = team_key_item(team, "acct:github.com/lead", "SHA256:abcdef");
    assert_eq!(item.kind(), TrustKind::TeamKey);
    let mut store = TrustStore::team(Some(&state), team);
    assert_eq!(store.dir(), Some(team_store_dir(&state, team).as_path()));
    assert_eq!(
        store.dir().unwrap(),
        state.join("trust").join("team").join(team)
    );
    store.remember(&item).unwrap();
    assert!(TrustStore::team(Some(&state), team).approves(&item));
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let dir = store.dir().unwrap();
    assert_eq!((mode(dir), mode(dir.parent().unwrap())), (0o700, 0o700));
    // Another team does not share it; a project does not either, wherever the file is put.
    assert!(!TrustStore::team(Some(&state), "fedcba9876543210").approves(&item));
    let mut project = TrustStore::open(Some(&state), &root);
    assert!(project.remember(&item).is_err());
    let name = entry_name(TrustKind::TeamKey, &item.id);
    let project_dir = project.dir().unwrap().to_path_buf();
    std::fs::create_dir_all(&project_dir).unwrap();
    std::fs::set_permissions(&project_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::copy(dir.join(&name), project_dir.join(&name)).unwrap();
    let project = TrustStore::open(Some(&state), &root);
    assert!(!project.approves(&item));
    // A team store takes nothing but team keys.
    let other = context(&root).verify("sh fmt.sh", 1000);
    assert!(store.remember(&other).is_err());
    // A malformed team hash opens no store.
    assert!(TrustStore::team(Some(&state), "../x").dir().is_none());
}
