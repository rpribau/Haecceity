//! CH2 (docs/design/CHATS-IN-ONTOLOGY.md §4.1, §4.2, `[A4]`, `[A6]` to `[A8]`): the matrix of
//! what survives, one test per row, each on a fixture repository the test makes with the host's
//! `git` (no global or system config, `HOME` a temporary folder, fixed dates), and each run on
//! the reference `MemStore` and on a real `SqliteStore`. A chat's change is the observation the
//! engine makes (its blob from `extract::git::blobs`, as at a turn's end); the history is the
//! git extractor's (`git log --raw --no-abbrev`); `produced` is `Derive::Produced`.

use hae_knowledge::extract::git as kgit;
use hae_knowledge::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The chat's change is made at this time; commits are dated around it.
const T: u64 = 1_700_000_100;

struct Repo {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
}

impl Repo {
    /// A repository with `a.rs` (over 200 bytes) committed at `T - 100`.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let root = root.canonicalize().unwrap();
        let r = Self {
            _tmp: tmp,
            root,
            home,
        };
        r.git(&["init", "-q", "-b", "main"], T - 100);
        r.write("a.rs", &body("base"));
        r.commit("base", T - 100);
        r
    }

    fn git(&self, args: &[&str], at: u64) -> String {
        let date = format!("@{at} +0000");
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "alice")
            .env("GIT_AUTHOR_EMAIL", "alice@example.invalid")
            .env("GIT_COMMITTER_NAME", "alice")
            .env("GIT_COMMITTER_EMAIL", "alice@example.invalid")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .env("GIT_EDITOR", "true")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn write(&self, path: &str, text: &str) {
        let p = self.root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn commit(&self, message: &str, at: u64) -> String {
        self.git(&["add", "-A"], at);
        self.git(&["commit", "-qm", message], at);
        self.head()
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"], T)
    }
}

/// A file body of more than 200 bytes.
fn body(tag: &str) -> String {
    (0..12)
        .map(|i| format!("pub fn {tag}_{i}() -> u32 {{ {i} }}\n"))
        .collect()
}

fn config(root: &Path, git: bool) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: vec![Language::Rust],
        exclude: Vec::new(),
        max_files: 20_000,
        max_file_bytes: 1024 * 1024,
        git,
        secrets: Vec::new(),
    }
}

/// The chat: one turn whose call `seq` changed `path` (an `edit` with one hunk, or a `bash`
/// call with none), with the blob the file had at the turn's end, if any.
fn chat(path: &str, kind: ChangeKind, blob: Option<(String, u64)>, seq: u32) -> Vec<Observation> {
    let (blob, bytes) = blob.map_or((None, None), |(b, n)| (Some(b), Some(n)));
    let hunks = match kind {
        ChangeKind::Changed => Vec::new(),
        _ => vec![Hunk {
            start: 1,
            end: 1,
            lines: 1,
            fp: Some("0123456789abcdef".into()),
        }],
    };
    vec![
        Observation::SessionStarted {
            session: "s1".into(),
            title: Some("Fix the export".into()),
            project_root: "/p".into(),
            at: T,
        },
        Observation::TurnStarted {
            session: "s1".into(),
            turn: 1,
            prompt: "fix it".into(),
            at: T,
        },
        Observation::Call {
            session: "s1".into(),
            turn: 1,
            step: 1,
            seq,
            tool: if kind == ChangeKind::Changed {
                "bash"
            } else {
                "edit"
            }
            .into(),
            class: "change".into(),
            paths: if kind == ChangeKind::Changed {
                vec![]
            } else {
                vec![path.into()]
            },
            changed: if kind == ChangeKind::Changed {
                vec![path.into()]
            } else {
                vec![]
            },
            refused: vec![],
            programs: vec![],
            command: None,
            exit: String::new(),
            is_error: false,
            at: T,
            child: None,
        },
        Observation::Change {
            session: "s1".into(),
            turn: 1,
            seq,
            path: path.into(),
            kind,
            hunks,
            blob,
            bytes,
            at: T,
        },
    ]
}

/// The blob of `path` as the turn's end takes it.
fn blob(r: &Repo, path: &str) -> Option<(String, u64)> {
    let id = kgit::blobs(&r.root, &[path.to_owned()]).remove(path)?;
    Some((id, std::fs::metadata(r.root.join(path)).unwrap().len()))
}

/// Every store, fresh: the reference and a real file.
fn stores(tmp: &Path) -> Vec<(&'static str, Box<dyn Store>)> {
    vec![
        ("mem", Box::new(MemStore::new())),
        (
            "sqlite",
            Box::new(SqliteStore::open(&tmp.join("store"), Path::new("/p"), 1).unwrap()),
        ),
    ]
}

/// The chat's observations, then the project's walk and history as a build reads them, then a
/// build's `Derive::Produced`: the chat's `produced` commits and their words, in each store.
fn produced(r: &Repo, obs: &[Observation], git: bool) -> BTreeMap<String, String> {
    let tmp = tempfile::tempdir().unwrap();
    let mut answers = Vec::new();
    for (name, store) in stores(tmp.path()) {
        for o in obs {
            store.apply(observe(o, &[]), T).unwrap();
        }
        let project = extract_project(&config(&r.root, git), &[]).unwrap();
        store.apply(project, T + 10_000).unwrap();
        let derive = Batch {
            derive: vec![Derive::Produced { session: None }],
            ..Batch::default()
        };
        store.apply(derive, T + 10_000).unwrap();
        let ses = store.node("ses:s1").unwrap().unwrap();
        let mut words = BTreeMap::new();
        for e in store.edges_of(ses.id).unwrap() {
            if e.src == ses.id && e.relation == Relation::Produced && e.valid_to.is_none() {
                let commit = store.node_by_id(e.dst).unwrap().unwrap();
                let sha = commit.key.trim_start_matches("commit:").to_owned();
                let how = e.extra["how"].as_str().unwrap().to_owned();
                assert_eq!(e.trust, How::parse(&how).unwrap().trust(), "{name}");
                words.insert(sha, how);
            }
        }
        answers.push((name, words));
    }
    let (_, first) = &answers[0];
    for (name, words) in &answers {
        assert_eq!(words, first, "{name} disagrees with the reference");
    }
    first.clone()
}

fn one(sha: &str, how: &str) -> BTreeMap<String, String> {
    [(sha.to_owned(), how.to_owned())].into()
}

#[test]
fn a_commit_the_chat_made_is_made() {
    let r = Repo::new();
    r.write("a.rs", &body("chat"));
    let b = blob(&r, "a.rs");
    let sha = r.commit("in the chat", T + 50);
    let mut obs = chat("a.rs", ChangeKind::Edited, b, 1);
    obs.push(Observation::Head {
        session: "s1".into(),
        turn: 1,
        made: vec![sha.clone()],
        at: T + 60,
    });
    // `made` wins over the `carried` the blob would also give.
    assert_eq!(produced(&r, &obs, true), one(&sha, "made"));
}

#[test]
fn a_later_commit_of_the_chats_content_is_carried() {
    let r = Repo::new();
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    let sha = r.commit("later, by hand", T + 3600);
    assert_eq!(produced(&r, &obs, true), one(&sha, "carried"));
}

#[test]
fn an_amend_and_a_rebase_keep_carried_on_the_new_commit() {
    let r = Repo::new();
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    r.commit("first try", T + 100);
    r.git(
        &["commit", "-q", "--amend", "-m", "better message"],
        T + 200,
    );
    let amended = r.head();
    assert_eq!(
        produced(&r, &obs, true).get(&amended).map(String::as_str),
        Some("carried")
    );

    let r = Repo::new();
    r.git(&["checkout", "-q", "-b", "feature"], T);
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    r.commit("on the feature", T + 100);
    r.git(&["checkout", "-q", "main"], T + 150);
    r.write("other.rs", &body("other"));
    r.commit("main moves", T + 150);
    r.git(&["checkout", "-q", "feature"], T + 200);
    r.git(&["rebase", "-q", "main"], T + 200);
    let rebased = r.head();
    let words = produced(&r, &obs, true);
    assert_eq!(
        words.get(&rebased).map(String::as_str),
        Some("carried"),
        "{words:?}"
    );
}

#[test]
fn a_moved_file_is_found_by_its_blob() {
    let r = Repo::new();
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    let first = r.commit("the change", T + 100);
    r.git(&["mv", "a.rs", "moved.rs"], T + 200);
    let moved = r.commit("move it", T + 200);
    let words = produced(&r, &obs, true);
    // The history's edges go to files the walk finds: `a.rs` is gone, so the commit that
    // changed it is not read as touching it (0.3.0's rule, a known limit).
    assert!(!words.contains_key(&first), "{words:?}");
    assert_eq!(
        words.get(&moved).map(String::as_str),
        Some("carried"),
        "{words:?}"
    );
}

#[test]
fn a_cherry_pick_is_carried() {
    let r = Repo::new();
    r.git(&["checkout", "-q", "-b", "side"], T);
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    let side = r.commit("on the side", T + 100);
    r.git(&["checkout", "-q", "main"], T + 150);
    r.git(&["cherry-pick", &side], T + 200);
    let picked = r.head();
    assert_ne!(picked, side);
    assert_eq!(produced(&r, &obs, true), one(&picked, "carried"));
}

#[test]
fn a_squash_is_carried_unless_the_file_changed_again() {
    let squash = |again: bool| {
        let r = Repo::new();
        r.git(&["checkout", "-q", "-b", "work"], T);
        r.write("a.rs", &body("chat"));
        let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
        r.commit("chat's work", T + 100);
        if again {
            r.write("a.rs", &body("by hand"));
            r.commit("more by hand", T + 150);
        }
        r.git(&["checkout", "-q", "main"], T + 200);
        r.git(&["merge", "-q", "--squash", "work"], T + 200);
        let sha = r.commit("squashed", T + 200);
        (produced(&r, &obs, true), sha)
    };
    let (words, sha) = squash(false);
    assert_eq!(words, one(&sha, "carried"));
    let (words, sha) = squash(true);
    assert_eq!(words, one(&sha, "probable"));
}

#[test]
fn a_hand_edit_or_a_formatter_before_the_commit_is_probable_at_most() {
    let r = Repo::new();
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    // A formatter (or the person) rewrites the file before the commit.
    r.write("a.rs", &body("chat").replace("{ ", "{\n    "));
    let sha = r.commit("formatted", T + 300);
    let later = {
        r.write("a.rs", &body("much later"));
        r.commit("much later", T + 400)
    };
    let words = produced(&r, &obs, true);
    assert_eq!(
        words,
        one(&sha, "probable"),
        "the first commit after the change only"
    );
    assert!(!words.contains_key(&later));
    // Past 14 days nothing is guessed.
    let r = Repo::new();
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    r.write("a.rs", &body("edited"));
    r.commit("a month on", T + 30 * 24 * 3600);
    assert!(produced(&r, &obs, true).is_empty());
}

#[test]
fn a_bash_change_without_lines_is_carried_by_its_blob() {
    let r = Repo::new();
    // `sed -i` in a `bash` call: the tree delta names the path, the turn's end takes the blob.
    r.write("a.rs", &body("base").replace("base_3", "sed_3"));
    let obs = chat("a.rs", ChangeKind::Changed, blob(&r, "a.rs"), 1);
    let sha = r.commit("sed", T + 100);
    assert_eq!(produced(&r, &obs, true), one(&sha, "carried"));
}

#[test]
fn a_file_put_back_as_an_old_commit_had_it_does_not_make_that_commit_the_chats() {
    let r = Repo::new();
    let base = r.head();
    r.write("a.rs", &body("next"));
    r.commit("next", T - 50);
    // The chat puts a.rs back as `base` had it.
    r.write("a.rs", &body("base"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    let words = produced(&r, &obs, true);
    assert!(!words.contains_key(&base), "{words:?}");
    assert!(words.is_empty(), "{words:?}");
}

#[test]
fn with_git_off_no_commit_is_anything() {
    let r = Repo::new();
    r.write("a.rs", &body("chat"));
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    r.commit("later", T + 100);
    assert!(produced(&r, &obs, false).is_empty());
}

/// A repository whose own config names a program (`core.fsmonitor`): `safe_git` refuses it, so
/// no blob is taken, no history is read, no edge is made and the program never runs.
#[cfg(unix)]
#[test]
fn a_hostile_repository_gives_no_blob_no_edge_and_runs_nothing() {
    let r = Repo::new();
    let marker = r.home.join("ran");
    let hook = r.home.join("hook.sh");
    std::fs::write(
        &hook,
        format!("#!/bin/sh\ntouch {}\ncat\n", marker.display()),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A program the repository's own config names (`diff.external`, off `safe_git`'s data keys
    // and not one it neutralises): every git read of this repository is refused.
    r.git(&["config", "diff.external", hook.to_str().unwrap()], T);
    r.write("a.rs", &body("chat"));
    assert_eq!(blob(&r, "a.rs"), None);
    assert_eq!(kgit::head(&r.root), None);
    let obs = chat("a.rs", ChangeKind::Edited, blob(&r, "a.rs"), 1);
    assert!(produced(&r, &obs, true).is_empty());
    assert!(!marker.exists(), "the repository's program ran");
}

/// `[A4]` A format-4 store's line-less `touches` edge of a call expires once the same call has
/// edges with lines; a re-extraction of the file keeps the chat's edges (they are the chat's).
#[test]
fn the_older_line_less_edge_of_a_call_goes_and_a_re_extraction_keeps_the_new_ones() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, store) in stores(tmp.path()) {
        let mut obs = chat("a.rs", ChangeKind::Edited, None, 1);
        let change = obs.pop().unwrap();
        for o in &obs {
            store.apply(observe(o, &[]), T).unwrap();
        }
        let call = store.node("call:s1/1/1").unwrap().unwrap();
        let lines = |store: &dyn Store| -> Vec<Option<u32>> {
            let mut v: Vec<Option<u32>> = (store.edges_of(call.id).unwrap().into_iter())
                .filter(|e| {
                    e.src == call.id && e.relation == Relation::Touches && e.valid_to.is_none()
                })
                .map(|e| e.evidence.start)
                .collect();
            v.sort();
            v
        };
        assert_eq!(lines(&*store), [None], "{name}: the 0.3.0 edge");
        store.apply(observe(&change, &[]), T).unwrap();
        assert_eq!(
            lines(&*store),
            [Some(1)],
            "{name}: only the hunk's edge is left"
        );
        // The file is re-extracted (an edit, a build): the chat's edge stays.
        let dir = tmp.path().join(format!("proj-{name}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.rs"), "pub fn x() {}\n").unwrap();
        let batch = extract_files(&config(&dir, false), &["a.rs".to_owned()], &[]);
        store.apply(batch, T + 1).unwrap();
        assert_eq!(
            lines(&*store),
            [Some(1)],
            "{name}: kept by the re-extraction"
        );
    }
}
