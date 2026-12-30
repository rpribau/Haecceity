//! A chat with no folder (docs/design/SIDEBAR.md §3): the tools with the home as working folder. The
//! home is the temporary one of `scripts/test-home.sh`.

mod common;

use std::path::{Path, PathBuf};

use common::Fixture;
use hae_tools::builtin::{BashTool, EditTool, GlobTool, GrepTool, ListTool, ReadTool, WriteTool};
use hae_tools::{PermissionAsk, Tool, ToolError, ToolOutput};
use serde_json::{Value, json};

/// The home, with what a person has in it, and a chat with no folder there.
fn chat() -> (PathBuf, Fixture) {
    assert!(
        std::env::var_os("HAE_TEST_REAL_HOME").is_some(),
        "run by the runner"
    );
    let home = std::env::home_dir().unwrap().canonicalize().unwrap();
    for dir in ["Documents/invoices", ".ssh/old", ".config"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    put(&home.join("Documents/invoices/may.txt"), "total 12\n");
    put(&home.join("notes.txt"), "a line\n");
    let mut f = Fixture::new();
    f.ctx.cwd = home.clone();
    f.ctx.no_project = true;
    (home, f)
}

/// The tests share the home and run at once: a file that already says `text` is left alone (an edit
/// refuses one replaced under it), and another is replaced whole, never seen empty (T146-008).
fn put(path: &Path, text: &str) {
    if std::fs::read_to_string(path).is_ok_and(|now| now == text) {
        return;
    }
    let mut new = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut new, text.as_bytes()).unwrap();
    new.persist(path).unwrap();
}

fn folder_ask(f: &Fixture) -> PermissionAsk {
    let ask = f.gate.asks().into_iter().next().expect("an ask");
    assert_eq!(ask.permission, "external_directory", "{ask:?}");
    ask
}

async fn failed(f: &Fixture, tool: &dyn Tool, args: Value) -> String {
    match f.run(tool, args).await {
        Err(ToolError::Failed(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn every_folder_is_outside_in_a_chat_with_no_folder() {
    let (home, own) = chat();
    let invoices = home.join("Documents/invoices");
    let file = invoices.join("may.txt");
    let bash = BashTool;
    let read = json!({"filePath": file});
    let cases: [(&dyn Tool, Value); 8] = [
        (&ReadTool, read.clone()),
        (&ListTool, json!({"path": invoices})),
        (&GlobTool, json!({"path": invoices, "pattern": "*.txt"})),
        (&GrepTool, json!({"path": invoices, "pattern": "total"})),
        (
            &EditTool,
            json!({"filePath": file, "oldString": "total 12", "newString": "total 13"}),
        ),
        (
            &WriteTool,
            json!({"filePath": invoices.join("new.txt"), "content": "x"}),
        ),
        (
            &bash,
            json!({"command": "ls", "description": "d", "workdir": invoices}),
        ),
        // A path of the project's own folder, which holds nothing: outside as every other.
        (&ListTool, json!({"path": own.root})),
    ];
    for (tool, args) in cases {
        let (_, mut f) = chat();
        f.ctx.project_root = own.root.clone();
        // An edit wants the file read before.
        if tool.name() == "edit" {
            f.run(&ReadTool, read.clone()).await.unwrap();
            f.gate.asks.lock().unwrap().clear();
        }
        let done = f.run(tool, args.clone()).await;
        assert!(done.is_ok(), "{} {args}: {done:?}", tool.name());
        let ask = folder_ask(&f);
        assert!(ask.metadata.get("once").is_none(), "{ask:?}");
        assert_eq!(ask.always, ask.patterns, "for this chat is offered");
    }
}

#[tokio::test]
async fn for_this_chat_is_never_offered_for_the_home_or_a_key_place() {
    let (home, _) = chat();
    std::os::unix::fs::symlink(home.join(".ssh"), home.join("keys-link")).ok();
    for dir in ["*", "Doc?"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    let mut cases = vec![
        (PathBuf::from("/"), Some("holds")),
        (home.clone(), Some("home")),
        (home.join(".ssh"), Some("keys")),
        (home.join(".ssh/old"), Some("keys")),
        (home.join(".config"), Some("holds")),
        (home.join("keys-link"), Some("keys")),
        (home.join("*"), Some("pattern")),
        (home.join("Doc?"), Some("pattern")),
        (home.join("Documents"), None),
    ];
    if home.join(".SSH").exists() {
        cases.push((home.join(".SSH"), Some("keys")));
    }
    let bash = BashTool;
    for (dir, once) in cases {
        // In a project too (D9).
        for no_project in [true, false] {
            let (_, mut f) = chat();
            f.ctx.no_project = no_project;
            let args = json!({"command": "true", "description": "d", "workdir": dir});
            f.run(&bash, args).await.unwrap();
            let ask = folder_ask(&f);
            let said = ask.metadata.get("once").and_then(Value::as_str);
            assert_eq!(said, once, "{dir:?} {ask:?}");
            assert_eq!(ask.always.is_empty(), once.is_some(), "{dir:?} {ask:?}");
        }
    }
}

#[tokio::test]
async fn list_of_the_home_gives_one_level() {
    let (home, f) = chat();
    std::fs::create_dir_all(home.join("Music/album")).unwrap();
    std::fs::write(home.join("skip.log"), "").unwrap();
    std::fs::write(home.join(".gitignore"), "Music\n").unwrap();
    let listed = |out: ToolOutput| out.output;
    let out = listed(
        f.run(&ListTool, json!({"ignore": ["*.log"]}))
            .await
            .unwrap(),
    );
    // What its own ignore file names is there all the same.
    for name in ["  Documents/\n", "  Music/\n", "  notes.txt\n"] {
        assert!(out.contains(name), "{out}");
    }
    for not in ["invoices", "album", "may.txt", ".ssh", "skip.log"] {
        assert!(!out.contains(not), "{not}: {out}");
    }
    assert_eq!(folder_ask(&f).metadata["once"], "home");
    // A folder of it is listed as anywhere.
    let (_, f) = chat();
    let out = listed(
        f.run(&ListTool, json!({"path": "Documents"}))
            .await
            .unwrap(),
    );
    assert!(out.contains("may.txt"), "{out}");
}

#[tokio::test]
async fn a_search_of_the_home_is_refused_unasked() {
    let (home, f) = chat();
    std::os::unix::fs::symlink(&home, home.join("home-link")).ok();
    let spelled = |p: &str| home.join(p).to_string_lossy().into_owned();
    let roots = [
        None,
        Some(".".to_owned()),
        Some("Documents/..".to_owned()),
        Some("home-link".to_owned()),
        Some("/".to_owned()),
        Some(spelled("")),
        Some(spelled(".ssh")),
        Some(spelled(".config")),
    ];
    for root in roots {
        for tool in [&GlobTool as &dyn Tool, &GrepTool] {
            let mut args = json!({"pattern": "total"});
            if let Some(root) = &root {
                args["path"] = root.as_str().into();
            }
            let why = failed(&f, tool, args).await;
            assert!(
                why.starts_with("Name a folder:"),
                "{} {root:?}: {why}",
                tool.name()
            );
        }
    }
    assert!(f.gate.asks().is_empty(), "{:?}", f.gate.asks());
    // One file of the home is read by name, asked.
    let args = json!({"pattern": "line", "path": "notes.txt"});
    let out = f.run(&GrepTool, args).await.unwrap();
    assert!(out.output.contains("a line"), "{}", out.output);
    assert_eq!(folder_ask(&f).metadata["once"], "home");
}

#[tokio::test]
async fn a_missing_path_walks_nothing_with_no_folder() {
    let (_, mut f) = chat();
    let missing = json!({"filePath": "invoices/may.txt"});
    let why = failed(&f, &ReadTool, missing.clone()).await;
    assert!(!why.contains("Documents"), "{why}");
    // The same words with a project do name it.
    f.ctx.no_project = false;
    let why = failed(&f, &ReadTool, missing).await;
    assert!(why.contains("Documents/invoices/may.txt"), "{why}");
}

/// The folder it runs in is where it really is, and is on every command's ask.
#[tokio::test]
async fn a_commands_ask_names_its_folder() {
    let (home, f) = chat();
    let bash = BashTool;
    let args = json!({"command": "touch made-here", "description": "d"});
    f.run(&bash, args).await.unwrap();
    let asks = f.gate.asks();
    let ask = asks.iter().find(|a| a.permission == "bash").unwrap();
    assert_eq!(Path::new(ask.metadata["workdir"].as_str().unwrap()), home);
    assert!(home.join("made-here").exists());
}
