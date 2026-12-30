//! SB4 (SIDEBAR.md §2.2, §2.3, §5): which engines the windows have and whose each line is. No window opens:
//! the engine is a script on the same socket pair the real one gets, and what a start decides is asked here.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use hae_app::channel::Channel;
use hae_app::page::Pick;
use hae_app::places::{self, Event, Places};
use hae_config::places::{HOME, PROJECTS_AT_ONCE};
use hae_config::projects::{self, Project};
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(60);
const HELLO: &str = r#"{"id":1,"method":"initialize"}"#;

/// Answers every line with itself, and logs its life. `rest` and `work` make it say `idle` and `busy`.
const ENGINE: &str = r#"#!/bin/sh
here=${PWD##*/}
echo "start $here $*" >>"$LOG"
[ ! -e "$LOG.version" ] || { printf '!\tversion\t9.9.9\n'; exit 2; }
while IFS= read -r line; do
  case $line in
  *rest*) printf '!\tidle\n' ;;
  *work*) printf '!\tbusy\n' ;;
  *bye*) echo 'last words' >&2; exit 1 ;;
  *'	') echo "closed $here ${line%%	*}" >>"$LOG" ;;
  *) printf '%s\n' "$line" ;;
  esac
done
sleep "$(cat "$LOG.slow" 2>/dev/null || echo 0)"
echo "end $here" >>"$LOG"
"#;

struct Page {
    channel: Arc<Channel>,
    answers: Receiver<String>,
    seen: Vec<String>,
}

struct Windows {
    places: Places,
    events: Receiver<Event>,
    pages: Vec<Page>,
    folder: tempfile::TempDir,
}

impl Windows {
    fn new(windows: usize) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("hae");
        hae_testkit::write_program(&program, ENGINE).unwrap();
        let env = vec![("LOG".into(), folder.path().join("log").into())];
        let (tell, events) = channel();
        let state = Some(folder.path().join("state"));
        let tell = std::sync::Mutex::new(tell);
        let places = Places::new(program, state, None, Some(env), move |e| {
            let _ = tell.lock().unwrap().send(e);
        });
        let mut all = Self {
            places,
            events,
            pages: Vec::new(),
            folder,
        };
        for _ in 0..windows {
            all.window();
        }
        all
    }

    fn window(&mut self) -> u64 {
        let lines = Arc::new(Channel::default());
        let (answer, answers) = channel();
        let served = lines.clone();
        std::thread::spawn(move || served.serve(|a| drop(answer.send(a))));
        self.places.add_page(self.pages.len() as u64, lines.clone());
        self.pages.push(Page {
            channel: lines,
            answers,
            seen: Vec::new(),
        });
        self.pages.len() as u64 - 1
    }

    fn state(&self) -> PathBuf {
        self.folder.path().join("state")
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.folder.path().canonicalize().unwrap().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn project(&self, name: &str) -> Project {
        projects::add(&self.state(), &self.folder(name), false)
            .unwrap()
            .0
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.folder.path().join("log")).unwrap_or_default()
    }

    /// Does what the window's loop does until `done`.
    fn until<T>(&mut self, what: &str, done: impl Fn(&Self) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            while let Ok(event) = self.events.try_recv() {
                self.places.heed(event);
            }
            for page in &mut self.pages {
                page.channel.ask();
                while let Ok(lines) = page.answers.try_recv() {
                    page.seen.extend(lines.lines().map(str::to_owned));
                }
            }
            if let Some(done) = done(self) {
                return done;
            }
            let seen: Vec<_> = self.pages.iter().map(|p| &p.seen).collect();
            assert!(
                start.elapsed() < LIMIT,
                "no {what}: {seen:?}\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until the page of a window saw this line, once.
    fn sees(&mut self, page: u64, line: &str) {
        self.until(line, |w| {
            let seen = &w.pages[page as usize].seen;
            seen.iter().any(|l| l == line).then_some(())
        });
        self.pages[page as usize].seen.retain(|l| l != line);
    }

    fn word(&mut self, page: u64, word: Value) {
        self.sees(page, &format!("!\t{word}"));
    }

    fn logs(&mut self, line: &str) {
        self.until(line, |w| w.log().contains(line).then_some(()));
    }

    /// Connects a window to a place, and hears it.
    fn connect(&mut self, page: u64, place: &str) {
        self.places.line(page, place, HELLO);
        self.sees(page, &format!("{place}\t{HELLO}"));
    }
}

impl Windows {
    /// An engine that just said `idle` makes room after a second.
    fn connect_once_there_is_room(&mut self, place: &str) {
        let hello = format!("{place}\t{HELLO}");
        let full = format!("!\t{}", json!({"place": place, "end": "full"}));
        let start = Instant::now();
        loop {
            self.places.line(0, place, HELLO);
            let (a, b) = (hello.clone(), full.clone());
            let got = self.until("an answer", |w| {
                let seen = &w.pages[0].seen;
                seen.iter().find(|l| **l == a || **l == b).cloned()
            });
            self.pages[0].seen.retain(|l| *l != got);
            if got == hello {
                return;
            }
            assert!(start.elapsed() < LIMIT, "no room: {}", self.log());
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// D10, slice 1: from the icon there is no picker and no last folder.
#[test]
fn the_icon_opens_no_picker() {
    let mut w = Windows::new(1);
    // The app of 0.3.1 kept a last folder, and the list has it.
    let last = w.folder("tamarind");
    hae_app::settings::keep_folder(&w.state(), &last).unwrap();
    w.places.warm(HOME);
    w.connect(0, HOME);
    let log = w.log();
    assert_eq!(log.matches("start").count(), 1, "{log}");
    let args = format!("serve --app --parent {} --no-project\n", hae_app::VERSION);
    assert!(log.contains(&args), "{log}");
    assert!(!log.contains("tamarind"), "{log}");
    // Migration: that folder is a project of the list.
    let list = projects::list(&w.state()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].path, last);
    // The engine works in the home, whatever the list says; a mode of the start goes to every engine.
    let what = places::what(Some(&w.state()), HOME, Some("plan")).unwrap();
    assert_eq!(what.folder, std::env::home_dir().unwrap());
    assert_eq!(what.args, ["--no-project", "--permission-mode", "plan"]);
}

#[test]
fn two_windows_share_one_engine() {
    let mut w = Windows::new(2);
    let id = w.project("tamarind").id;
    for page in [0, 1] {
        w.connect(page, HOME);
        w.connect(page, &id);
    }
    assert_eq!(w.log().matches("start").count(), 2, "{}", w.log());
    // Each line comes back to its own window, with its place.
    w.places.line(0, &id, r#"{"mine":0}"#);
    w.places.line(1, HOME, r#"{"mine":1}"#);
    w.sees(0, &format!("{id}\t{{\"mine\":0}}"));
    w.sees(1, "-\t{\"mine\":1}");
    assert!(w.pages.iter().all(|p| p.seen.is_empty()));
}

/// R1.
#[test]
fn the_window_starts_no_engine_for_an_id_that_is_not_on_its_list() {
    let mut w = Windows::new(1);
    let off = w.project("walnut").id;
    projects::edit(&w.state(), &off, hae_protocol::wire::PlaceEdit::Off).unwrap();
    for id in ["deadbeef", off.as_str()] {
        w.places.line(0, id, HELLO);
        let detail = "it is not on the list of projects";
        w.word(0, json!({"place": id, "end": "stopped", "detail": detail}));
        assert!(w.places.start_again(id));
        w.places.line(0, id, HELLO);
        w.word(0, json!({"place": id, "end": "stopped", "detail": detail}));
    }
    assert_eq!(w.log(), "");
    // One whose folder became private since is judged again (R2).
    let id = w.project("birch").id;
    let link = w.folder("birch");
    std::fs::remove_dir(&link).unwrap();
    std::os::unix::fs::symlink(std::env::home_dir().unwrap(), &link).unwrap();
    assert!(places::what(Some(&w.state()), &id, None).is_err());
    assert!(places::what(None, &id, None).is_err());
}

#[test]
fn open_folder_adds_a_project_and_no_window() {
    let w = Windows::new(1);
    let state = w.state();
    let never = |_: &str| panic!("no engine ends");
    let folder = w.folder("tamarind");
    let (word, opened) = places::picked(Some(&state), &Pick::Open, &folder, never);
    let list = projects::list(&state).unwrap();
    assert_eq!(list.len(), 1);
    let id = &list[0].id;
    let path = folder.to_str().unwrap();
    assert_eq!(
        word,
        json!({"picked": {"id": id, "name": "tamarind", "path": path}, "for": "open"})
    );
    assert_eq!(opened, Some(folder.clone()));
    // The menu, `hae app` and another start: the same project, not a second one.
    assert_eq!(
        places::go(Some(&state), &folder),
        (json!({ "go": id }), opened)
    );
    assert_eq!(projects::list(&state).unwrap().len(), 1);
    // For a chat that moves it is not on the list yet, nor in Open Recent.
    let other = w.folder("walnut");
    let (word, opened) = places::picked(Some(&state), &Pick::Move, &other, never);
    assert_eq!(word["for"], "move");
    assert!(opened.is_none());
    let walnut = projects::find(&state, word["picked"]["id"].as_str().unwrap());
    assert!(walnut.unwrap().unwrap().off);

    // The home is no project: a start there is a chat with no folder, and the picker is told why not.
    let home = std::env::home_dir().unwrap();
    assert_eq!(places::go(Some(&state), &home), (json!({"go": "-"}), None));
    let refused = |folder: &Path| places::picked(Some(&state), &Pick::Open, folder, never);
    let why = |why: &str| (json!({"picked": {"why": why}, "for": "open"}), None);
    assert_eq!(refused(&home), why("home"));
    assert_eq!(refused(Path::new("/")), why("home"));
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    assert_eq!(refused(&home.join(".ssh")), why("keys"));
    assert_eq!(places::go(Some(&state), &home.join(".ssh")), why("keys"));
    // A list that cannot be read is said, and not written over.
    std::fs::write(state.join("projects.json"), "{").unwrap();
    assert_eq!(refused(&folder), why("file"));
    let kept = std::fs::read_to_string(state.join("projects.json")).unwrap();
    assert_eq!(kept, "{");
}

#[test]
fn closing_a_window_that_is_not_the_last_stops_nothing() {
    let mut w = Windows::new(2);
    let id = w.project("tamarind").id;
    w.connect(0, &id);
    w.connect(1, &id);
    w.places.remove_page(0);
    // Its connection ends in the engine; the other's goes on.
    w.logs("closed tamarind ");
    w.places.line(1, &id, r#"{"on":1}"#);
    w.sees(1, &format!("{id}\t{{\"on\":1}}"));
    let log = w.log();
    assert_eq!(log.matches("closed").count(), 1, "{log}");
    assert!(!log.contains("end "), "{log}");
    // A page loaded again, too, finds the engine as it was.
    w.places.remove_page(1);
    let again = w.window();
    w.connect(again, &id);
    assert_eq!(w.log().matches("start").count(), 1, "{}", w.log());
    // The end of the app ends them all.
    for engine in w.places.close() {
        engine.wait(LIMIT);
    }
    w.logs("end tamarind");
    assert!(!w.places.any());
}

/// R21: only `/start` starts a dead engine again, and the others go on.
#[test]
fn a_dead_engine_is_said_to_every_window_and_started_by_the_person_alone() {
    let mut w = Windows::new(2);
    let id = w.project("tamarind").id;
    for page in [0, 1] {
        w.connect(page, HOME);
        w.connect(page, &id);
    }
    w.places.line(0, &id, "bye");
    let stopped = json!({"place": id, "end": "stopped", "detail": "last words"});
    w.word(0, stopped.clone());
    w.word(1, stopped.clone());
    for _ in 0..2 {
        w.places.line(0, &id, HELLO);
        w.word(0, stopped.clone());
    }
    w.places.line(1, HOME, r#"{"on":1}"#);
    w.sees(1, "-\t{\"on\":1}");
    assert_eq!(w.log().matches("start").count(), 2, "{}", w.log());
    assert!(w.places.start_again(&id));
    assert!(!w.places.start_again(&id), "it runs");
    assert!(!w.places.start_again(HOME), "it runs");
    w.connect(1, &id);
    // The home engine's end is one word too; the projects go on, and it comes back alone.
    w.places.line(0, HOME, "bye");
    w.word(
        0,
        json!({"place": "-", "end": "stopped", "detail": "last words"}),
    );
    w.places.line(1, &id, r#"{"on":2}"#);
    w.sees(1, &format!("{id}\t{{\"on\":2}}"));
    assert!(w.places.start_again(HOME));
    w.connect(0, HOME);
}

/// D8, [S109]: the engine longest idle makes room, and what is asked of it meanwhile waits for its next one.
#[test]
fn the_limit_ends_an_idle_engine_and_loses_no_line() {
    let mut w = Windows::new(1);
    let ids: Vec<String> = (0..=PROJECTS_AT_ONCE)
        .map(|n| w.project(&format!("p{n}")).id)
        .collect();
    let (new, awake) = ids.split_last().unwrap();
    for id in awake {
        w.connect(0, id);
    }
    // All of them work.
    w.places.line(0, new, HELLO);
    w.word(0, json!({"place": new, "end": "full"}));
    // Each takes its time to save.
    std::fs::write(w.folder.path().join("log.slow"), "4").unwrap();
    w.places.line(0, &awake[0], "rest");
    w.connect_once_there_is_room(new);
    w.word(0, json!({"place": awake[0], "end": "asleep"}));
    // A line that crossed with that word is dropped: its connection is over.
    w.places
        .line(0, &awake[0], r#"{"id":9,"method":"session/list"}"#);
    // It is still saving. Its page connects again, and at the limit another has to rest first.
    w.places.line(0, new, "rest");
    w.places.line(0, &awake[0], HELLO);
    w.places.line(0, &awake[0], r#"{"id":2}"#);
    w.sees(0, &format!("{}\t{HELLO}", awake[0]));
    w.sees(0, &format!("{}\t{{\"id\":2}}", awake[0]));
    w.word(0, json!({"place": new, "end": "asleep"}));
    let log = w.log();
    assert_eq!(log.matches("start p0").count(), 2, "{log}");
    let (end, again) = (log.find("end p0"), log.rfind("start p0"));
    assert!(
        end.is_some() && end < again,
        "two engines on one chat: {log}"
    );
    assert!(!log.contains("session/list"), "{log}");
}

#[test]
fn start_again_at_the_limit_says_so() {
    let mut w = Windows::new(1);
    let ids: Vec<String> = (0..=PROJECTS_AT_ONCE)
        .map(|n| w.project(&format!("p{n}")).id)
        .collect();
    let (dead, others) = ids.split_first().unwrap();
    w.connect(0, dead);
    w.places.line(0, dead, "bye");
    let stopped = json!({"place": dead, "end": "stopped", "detail": "last words"});
    w.word(0, stopped.clone());
    for id in others {
        w.connect(0, id);
    }
    assert!(w.places.start_again(dead));
    w.places.line(0, dead, HELLO);
    w.word(0, json!({"place": dead, "end": "full"}));
    w.places.line(0, dead, HELLO);
    w.word(0, stopped);
}

#[test]
fn an_engine_of_another_version_is_said_for_its_place_alone() {
    let mut w = Windows::new(1);
    let id = w.project("tamarind").id;
    w.connect(0, HOME);
    std::fs::write(w.folder.path().join("log.version"), "").unwrap();
    w.places.line(0, &id, HELLO);
    let version =
        json!({"place": id, "end": "version", "engine": "9.9.9", "app": hae_app::VERSION});
    w.word(0, version);
    w.places.line(0, HOME, r#"{"on":1}"#);
    w.sees(0, "-\t{\"on\":1}");
}

/// §5.4: the engine of a gone folder shows its chats, and is over before the folder is another one.
#[test]
fn a_found_folder_ends_the_engine_of_the_lost_one_first() {
    let mut w = Windows::new(1);
    let project = w.project("almanac");
    let id = project.id.clone();
    std::fs::remove_dir(&project.path).unwrap();
    let what = places::what(Some(&w.state()), &id, None).unwrap();
    assert_eq!(what.args[..2], ["--sleeps", "--gone"]);
    assert_eq!(what.args[2], project.path.as_os_str());
    assert_ne!(what.folder, project.path);
    w.connect(0, &id);
    assert!(w.log().contains("--gone"), "{}", w.log());

    let (state, now) = (w.state(), w.folder("found"));
    let (ask, asked) = channel::<(String, std::sync::mpsc::Sender<_>)>();
    let find = Pick::Find(id.clone());
    let picking = std::thread::spawn(move || {
        places::picked(Some(&state), &find, &now, |place| {
            let (engine, handed) = channel();
            ask.send((place.to_owned(), engine)).unwrap();
            handed.recv().unwrap()
        })
    });
    let (place, back) = asked.recv_timeout(LIMIT).unwrap();
    let engine = w.places.end(&place);
    assert!(engine.is_some());
    back.send(engine).unwrap();
    w.word(0, json!({"place": id, "end": "asleep"}));
    // The page asks for its chat at once: it gets an engine in the found folder, never one more in the lost.
    w.connect(0, &id);
    let (word, opened) = picking.join().unwrap();
    assert_eq!(word["for"], "find");
    assert_eq!(word["picked"]["id"], id.as_str());
    assert_eq!(word["picked"]["name"], "found");
    assert!(opened.is_none());
    let log = w.log();
    assert_eq!(log.matches("--gone").count(), 1, "{log}");
    assert!(log.contains("start found "), "{log}");

    // A folder that is there keeps its engine: nothing moves chats between projects.
    let never = |_: &str| panic!("no engine ends");
    let other = w.folder("other");
    let (word, _) = places::picked(Some(&w.state()), &Pick::Find(id), &other, never);
    assert_eq!(word, json!({"picked": {"why": "listed"}, "for": "find"}));
}

/// The login shell is still asked: what the page says waits, and is all there.
#[test]
fn lines_wait_for_the_shells_environment() {
    let mut w = Windows::new(0);
    let folder = w.folder.path().to_owned();
    let (tell, events) = channel();
    let tell = std::sync::Mutex::new(tell);
    w.places = Places::new(folder.join("hae"), None, None, None, move |e| {
        let _ = tell.lock().unwrap().send(e);
    });
    w.events = events;
    w.window();
    w.places.line(0, HOME, HELLO);
    w.places.line(0, HOME, r#"{"id":2}"#);
    assert_eq!(w.log(), "");
    w.places
        .set_env(vec![("LOG".into(), folder.join("log").into())]);
    w.sees(0, &format!("-\t{HELLO}"));
    w.sees(0, "-\t{\"id\":2}");
}
