//! SB3 (SIDEBAR.md §5.1, §5.4, §11, R1, R2, R11): the list of projects and the one judge of a project
//! folder. The home is the temporary one of `scripts/test-home.sh`; no engine runs in this process.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use hae_config::places::key_places_in;
use hae_config::projects::{self, FILE, Judge, Refused, add, edit, found, is_id, judge, list};
use hae_protocol::wire::{PlaceEdit, PlacesRefusal};
use serde_json::{Value, json};

/// A state folder and a place for projects, both real paths.
struct Env {
    _tmp: tempfile::TempDir,
    state: PathBuf,
    code: PathBuf,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (state, code) = (root.join("state"), root.join("code"));
    std::fs::create_dir_all(&code).unwrap();
    Env {
        _tmp: tmp,
        state,
        code,
    }
}

impl Env {
    fn folder(&self, name: &str) -> PathBuf {
        let dir = self.code.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn add(&self, name: &str) -> String {
        add(&self.state, &self.folder(name), false).unwrap().0.id
    }

    /// The names on the list, in its order.
    fn shown(&self) -> Vec<String> {
        let all = list(&self.state).unwrap();
        (all.iter().filter(|p| !p.off).map(|p| p.name())).collect()
    }

    fn file(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.state.join(FILE)).unwrap()).unwrap()
    }
}

fn why<T: std::fmt::Debug>(result: Result<T, Refused>) -> PlacesRefusal {
    match result {
        Err(Refused::Why(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_home_a_key_place_and_haecceitys_own_folders_are_never_a_project() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap().join("ana");
    for dir in [
        ".ssh/old",
        ".config/gh",
        ".config/hae",
        ".local/share/hae/no-project",
        "browser/profile",
        "code/tamarind/src",
        "code/tamarind/.git",
        "code/plain",
        "code/Doc*",
    ] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    std::fs::write(home.join("code/file"), "").unwrap();
    for (to, link) in [
        ("", "code/home"),
        (".ssh", "code/keys"),
        ("browser", "code/web"),
        ("code/plain", "code/other"),
    ] {
        symlink(home.join(to), home.join(link)).unwrap();
    }
    let keys = key_places_in(&home, None, None, cfg!(target_os = "macos"));
    let own = [".config/hae", ".local/share/hae", "browser"].map(|d| home.join(d));
    let judge = Judge::of(&home, &keys, &own);
    use PlacesRefusal::*;
    for (dir, want) in [
        ("", Err(Home)),
        ("..", Err(Home)),
        ("/", Err(Home)),
        ("code/home", Err(Home)),
        (".ssh", Err(Keys)),
        (".ssh/old", Err(Keys)),
        (".config/gh", Err(Keys)),
        ("code/keys/old", Err(Keys)),
        ("code/../.ssh", Err(Keys)),
        // They hold one.
        (".config", Err(Keys)),
        (".local/share", Err(Keys)),
        // [S120]: the same answer whether it is there or not.
        (".aws", Err(Keys)),
        (".aws/sso", Err(Keys)),
        (".config/hae", Err(Protected)),
        (".config/hae/not-made", Err(Protected)),
        (".local/share/hae/no-project", Err(Protected)),
        ("browser/profile", Err(Protected)),
        ("code/web", Err(Protected)),
        ("code/not-made", Err(Gone)),
        ("code/file", Err(Gone)),
        ("code/plain", Ok("code/plain")),
        ("code/other", Ok("code/plain")),
        ("code/Doc*", Ok("code/Doc*")),
        ("code", Ok("code")),
        // The folder its engine takes for its project, which its chats name.
        ("code/tamarind", Ok("code/tamarind")),
        ("code/tamarind/src", Ok("code/tamarind")),
    ] {
        let want = want.map(|d: &str| home.join(d));
        assert_eq!(judge.judge(&home.join(dir)), want, "{dir}");
    }
    assert_eq!(judge.judge(Path::new("code/plain")), Err(Gone), "relative");
    // A home that is a repository would be the project of every folder in it that is none.
    std::fs::create_dir(home.join(".git")).unwrap();
    assert_eq!(judge.judge(&home.join("code/plain")), Err(Home));
    assert!(judge.judge(&home.join("code/tamarind")).is_ok());
}

/// [S114]: no engine installed its judge here, as in the window's process.
#[test]
fn the_judge_refuses_a_browsers_folder_in_a_process_with_no_engine() {
    let home = std::env::home_dir().unwrap();
    let browser = home.join(match cfg!(target_os = "macos") {
        true => "Library/Application Support/Google/Chrome/Default",
        false => ".mozilla/firefox",
    });
    std::fs::create_dir_all(&browser).unwrap();
    std::fs::create_dir_all(home.join("work")).unwrap();
    assert_eq!(judge(&browser), Err(PlacesRefusal::Protected));
    for own in [
        hae_config::config_dir(),
        hae_config::data_dir(),
        hae_config::state_dir(),
    ] {
        assert_eq!(judge(&own.unwrap()), Err(PlacesRefusal::Protected));
    }
    assert_eq!(judge(&home), Err(PlacesRefusal::Home));
    assert_eq!(judge(&home.join(".ssh")), Err(PlacesRefusal::Keys));
    assert!(judge(&home.join("work")).is_ok());
}

#[test]
fn the_apps_ten_folders_become_the_list() {
    let e = env();
    std::fs::create_dir_all(&e.state).unwrap();
    let place = |path: PathBuf| json!({"kind": "folder", "path": path});
    let mut places: Vec<Value> = (0..7).map(|n| place(e.folder(&format!("p{n}")))).collect();
    places.insert(1, place(e.code.join("deleted")));
    places.insert(2, place(std::env::home_dir().unwrap()));
    places.push(json!({"kind": "gateway", "path": e.code}));
    let app = json!({"theme": "dark", "places": places}).to_string();
    std::fs::write(e.state.join("app.json"), &app).unwrap();
    let want = ["p0", "p1", "p2", "p3", "p4", "p5", "p6"];
    assert_eq!(e.shown(), want);
    // Once: the ids stay, and what the app opens later is not read again.
    let ids = || -> Vec<String> {
        (list(&e.state).unwrap().iter())
            .map(|p| p.id.clone())
            .collect()
    };
    let first = ids();
    assert!(first.iter().all(|id| is_id(id)), "{first:?}");
    let mode = std::fs::metadata(e.state.join(FILE)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
    std::fs::write(e.state.join("app.json"), "{}").unwrap();
    assert_eq!((e.shown(), ids()), (want.map(String::from).to_vec(), first));
}

#[test]
fn a_person_who_never_used_the_app_starts_with_an_empty_list() {
    let e = env();
    assert!(list(&e.state).unwrap().is_empty());
    // And it stays so when the app writes its file.
    let places = json!({"places": [{"kind": "folder", "path": e.folder("p")}]});
    std::fs::write(e.state.join("app.json"), places.to_string()).unwrap();
    assert!(list(&e.state).unwrap().is_empty());
}

#[test]
fn a_folder_is_one_project_and_a_new_one_stands_on_top() {
    let e = env();
    let (a, b) = (e.add("a"), e.add("b"));
    assert_eq!(e.shown(), ["b", "a"]);
    let (again, listed) = add(&e.state, &e.code.join("b/../a"), false).unwrap();
    assert_eq!((again.id, listed), (a.clone(), true));
    assert_eq!(e.shown(), ["b", "a"]);
    // Chosen for a chat that moves: not on the list until it did.
    let (c, listed) = add(&e.state, &e.folder("c"), true).unwrap();
    assert!(c.off && !listed);
    assert_eq!(e.shown(), ["b", "a"]);
    assert_eq!(why(projects::place(&e.state, &c.id)), PlacesRefusal::Gone);
    // Opened after it was taken off: the same project, on top.
    edit(&e.state, &a, PlaceEdit::Off).unwrap();
    let (again, listed) = add(&e.state, &e.code.join("a"), false).unwrap();
    assert_eq!((again.id, again.off, listed), (a, false, false));
    assert_eq!(e.shown(), ["a", "b"]);
    assert_eq!(
        projects::place(&e.state, &b).unwrap(),
        (e.code.join("b"), false)
    );
    assert_eq!(
        why(add(&e.state, &e.code.join("d"), false)),
        PlacesRefusal::Gone
    );
}

#[test]
fn taken_off_and_put_back_keeps_its_place() {
    let e = env();
    let ids: Vec<String> = ["a", "b", "c", "d"].iter().map(|n| e.add(n)).collect();
    edit(&e.state, &ids[2], PlaceEdit::Fold).unwrap();
    edit(&e.state, &ids[2], PlaceEdit::Off).unwrap();
    assert_eq!(e.shown(), ["d", "b", "a"]);
    edit(&e.state, &ids[2], PlaceEdit::Back).unwrap();
    assert_eq!(e.shown(), ["d", "c", "b", "a"]);
    assert!(list(&e.state).unwrap()[1].folded);
    edit(&e.state, &ids[2], PlaceEdit::Unfold).unwrap();
    assert!(!list(&e.state).unwrap()[1].folded);
    // Up and down pass over what is not shown.
    edit(&e.state, &ids[2], PlaceEdit::Off).unwrap();
    edit(&e.state, &ids[1], PlaceEdit::Up).unwrap();
    assert_eq!(e.shown(), ["b", "d", "a"]);
    for op in [PlaceEdit::Down, PlaceEdit::Down, PlaceEdit::Down] {
        edit(&e.state, &ids[1], op).unwrap();
    }
    assert_eq!(e.shown(), ["d", "a", "b"]);
    assert_eq!(
        why(edit(&e.state, "00000000", PlaceEdit::Up)),
        PlacesRefusal::Gone
    );
}

#[test]
fn a_gone_folder_is_found_again_and_no_other_is_moved() {
    let e = env();
    let (a, b) = (e.add("a"), e.add("b"));
    let there = e.folder("new");
    // Its folder is there: this would move its chats to another project.
    assert_eq!(why(found(&e.state, &a, &there)), PlacesRefusal::Listed);
    std::fs::rename(e.code.join("a"), e.code.join("a2")).unwrap();
    assert_eq!(
        projects::place(&e.state, &a).unwrap(),
        (e.code.join("a"), true)
    );
    assert_eq!(
        why(found(&e.state, &a, &e.code.join("b"))),
        PlacesRefusal::Listed
    );
    assert_eq!(
        why(found(&e.state, &a, &e.code.join("none"))),
        PlacesRefusal::Gone
    );
    let home = std::env::home_dir().unwrap();
    assert_eq!(why(found(&e.state, &a, &home)), PlacesRefusal::Home);
    let now = found(&e.state, &a, &e.code.join("a2")).unwrap();
    assert_eq!(
        (now.path, now.was),
        (e.code.join("a2"), vec![e.code.join("a")])
    );
    projects::settled(&e.state, &a, &[e.code.join("a")]).unwrap();
    assert!(list(&e.state).unwrap().iter().all(|p| p.was.is_empty()));
    // A link put in the folder's place is not it.
    std::fs::rename(e.code.join("b"), e.code.join("b2")).unwrap();
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    symlink(home.join(".ssh"), e.code.join("b")).unwrap();
    assert_eq!(why(projects::place(&e.state, &b)), PlacesRefusal::Keys);
}

#[test]
fn what_a_later_version_wrote_stays_and_a_broken_file_is_not_written_over() {
    let e = env();
    let a = e.add("a");
    let mut file = e.file();
    file["projects"][0]["colour"] = "red".into();
    file["projects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "gateway", "id": "x", "url": "u"}));
    file["more"] = 1.into();
    std::fs::write(e.state.join(FILE), file.to_string()).unwrap();
    assert_eq!(e.shown(), ["a"]);
    edit(&e.state, &a, PlaceEdit::Fold).unwrap();
    file["projects"][0]["folded"] = true.into();
    assert_eq!(e.file(), file);
    for broken in ["{", r#"{"version": 2, "projects": []}"#] {
        std::fs::write(e.state.join(FILE), broken).unwrap();
        assert!(matches!(list(&e.state), Err(Refused::File { .. })));
        assert!(add(&e.state, &e.folder("b"), false).is_err());
        assert_eq!(std::fs::read_to_string(e.state.join(FILE)).unwrap(), broken);
    }
    // Nor read or written through a link.
    let other = e.state.join("other");
    std::fs::rename(e.state.join(FILE), &other).unwrap();
    std::fs::write(&other, file.to_string()).unwrap();
    symlink(&other, e.state.join(FILE)).unwrap();
    assert!(list(&e.state).is_err());
}

#[test]
fn the_list_has_an_end_and_the_oldest_taken_off_makes_room() {
    let e = env();
    let a = e.add("a");
    let mut file = e.file();
    let entry = file["projects"][0].clone();
    for n in 1..500u32 {
        let mut other = entry.clone();
        other["id"] = format!("{n:08x}").into();
        other["path"] = json!(e.code.join(format!("n{n}")));
        file["projects"].as_array_mut().unwrap().push(other);
    }
    std::fs::write(e.state.join(FILE), file.to_string()).unwrap();
    let new = e.folder("new");
    assert_eq!(why(add(&e.state, &new, false)), PlacesRefusal::TooMany);
    edit(&e.state, &a, PlaceEdit::Off).unwrap();
    assert!(add(&e.state, &new, false).is_ok());
    assert!(projects::find(&e.state, &a).unwrap().is_none());
    assert_eq!(list(&e.state).unwrap().len(), 500);
}
