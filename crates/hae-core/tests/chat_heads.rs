//! SB3 (SIDEBAR.md §5.2, §4, §5.4): the one read of the chat files, and a chat that changes project.

use std::path::{Path, PathBuf};

use hae_core::{ChatHeads, CoreError, Session, SessionStore};
use hae_protocol::Message;
use serde_json::Value;

fn store() -> (tempfile::TempDir, SessionStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore {
        dir: dir.path().join("sessions"),
    };
    (dir, store)
}

fn chat(id: &str, project: &str, at: u64, messages: Vec<Message>) -> Session {
    Session {
        id: id.into(),
        project: Some(project.into()),
        created_at: at,
        updated_at: at,
        messages,
        ..Session::default()
    }
}

fn titles(heads: &ChatHeads, store: &SessionStore) -> Vec<(String, String)> {
    (heads.list(store).unwrap().into_iter())
        .map(|h| (h.id, h.title.unwrap_or_default()))
        .collect()
}

/// `from` becomes `to` (as long) in the file, which keeps its time: only a read can tell.
fn swap_unseen(store: &SessionStore, id: &str, from: &str, to: &str) {
    let path = store.dir.join(format!("{id}.json"));
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from) && from.len() == to.len());
    std::fs::write(&path, text.replace(from, to)).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(time).unwrap();
}

fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect()
}

#[test]
fn the_chat_files_are_read_once() {
    let (_dir, store) = store();
    let heads = ChatHeads::default();
    assert!(heads.list(&store).unwrap().is_empty(), "no folder yet");
    store
        .save(&chat("a", "/p", 1, vec![Message::user("one")]))
        .unwrap();
    store
        .save(&chat("b", "/q", 2, vec![Message::user("two")]))
        .unwrap();
    // What is no chat, or cannot be read, is left out.
    std::fs::write(store.dir.join("c.json"), "{").unwrap();
    std::fs::copy(store.dir.join("a.json"), store.dir.join("d.json")).unwrap();
    std::os::unix::fs::symlink(store.dir.join("a.json"), store.dir.join("e.json")).unwrap();
    let want = pairs(&[("b", "two"), ("a", "one")]);
    assert_eq!(titles(&heads, &store), want, "newest first");
    swap_unseen(&store, "a", "one", "ONE");
    assert_eq!(titles(&heads, &store), want, "not read again");
}

#[test]
fn a_changed_file_alone_is_read_again() {
    let (_dir, store) = store();
    let heads = ChatHeads::default();
    let mut b = chat("b", "/p", 2, vec![Message::user("two")]);
    store
        .save(&chat("a", "/p", 1, vec![Message::user("one")]))
        .unwrap();
    store.save(&b).unwrap();
    heads.list(&store).unwrap();
    swap_unseen(&store, "a", "one", "ONE");
    b.title = Some("named".into());
    store.save(&b).unwrap();
    assert_eq!(
        titles(&heads, &store),
        pairs(&[("b", "named"), ("a", "one")])
    );
    std::fs::remove_file(store.dir.join("b.json")).unwrap();
    assert_eq!(titles(&heads, &store), pairs(&[("a", "one")]));
}

#[test]
fn a_chat_changes_its_project_and_nothing_else() {
    let (_dir, store) = store();
    let messages = vec![Message::user("look in ~/invoices"), Message::user("again")];
    store
        .save(&chat("a", "/none", 7, messages.clone()))
        .unwrap();
    // A key this build does not know.
    let path = store.dir.join("a.json");
    let read = || -> Value { serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap() };
    let mut file = read();
    file["later"] = 1.into();
    std::fs::write(&path, file.to_string()).unwrap();
    let none = [PathBuf::from("/none")];
    let to = Path::new("/work/notes");
    let wrong = store.refile("a", &["/other".into()], to, None);
    assert!(matches!(wrong, Err(CoreError::SessionNotFound(_))));
    assert_eq!(read(), file);
    store
        .refile("a", &none, to, Some(("notes", "~/notes")))
        .unwrap();
    file["project"] = "/work/notes".into();
    file["moved"] = serde_json::json!({"after": 2, "name": "notes", "path": "~/notes"});
    assert_eq!(read(), file);
    assert_eq!(store.load("a").unwrap().messages, messages);
    // Once.
    let again = store.refile("a", &[to.into()], Path::new("/x"), Some(("x", "/x")));
    assert!(matches!(again, Err(CoreError::SessionNotFound(_))));
    assert_eq!(read(), file);
    // The folder that was found again keeps the line.
    store
        .refile("a", &[to.into()], Path::new("/found"), None)
        .unwrap();
    file["project"] = "/found".into();
    assert_eq!(read(), file);
}
