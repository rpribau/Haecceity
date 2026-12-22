//! FR3 (V0.3.1 §5.5; FR2's known limit): the set-up's standalone reading build and the engine's
//! start build run on the same project's store in one process (the person starts the session
//! while the set-up is still reading). Both finish, the store holds every file once, and the
//! reading the status line shows never goes back: one build reads, the other waits and then has
//! nothing left to read (so it stays quiet).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hae_core::SessionStore;
use hae_core::knowledge::{self, KnowledgeCore, Options};
use hae_knowledge::{SqliteStore, Store, store_dir};
use hae_protocol::wire::{Reading, ReadingPhase as P};

const FILES: usize = 600;

fn rank(r: &Reading) -> (u8, u64) {
    let phase = match r.phase {
        P::Off => 0,
        P::Files => 1,
        P::History => 2,
        P::Memory => 3,
        P::Sessions => 4,
        P::Done => 5,
    };
    (phase, if r.phase == P::Files { r.done } else { 0 })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_set_up_build_and_the_engine_build_share_the_store_and_the_reading() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    for i in 0..FILES {
        std::fs::write(
            project.join(format!("src/m{i}.rs")),
            format!("pub fn f{i}() -> u32 {{ {i} }}\npub struct S{i};\n"),
        )
        .unwrap();
    }
    let data = tmp.path().join("data");
    let mut loaded = hae_config::LoadedConfig {
        project_root: project.clone(),
        ..Default::default()
    };
    loaded.config.knowledge.git = false;
    let progress = knowledge::progress_for(&project);

    // what the status line would read, every millisecond, until both builds are done
    let seen = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let sampler = {
        let (seen, stop, progress) = (seen.clone(), stop.clone(), progress.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                seen.lock().unwrap().push(progress.snapshot());
                std::thread::sleep(Duration::from_micros(500));
            }
        })
    };

    // the set-up's build (FR2's `setup::state` starts it on a thread of its own)
    let standalone = {
        let (loaded, project, data, progress) = (
            loaded.clone(),
            project.clone(),
            data.clone(),
            progress.clone(),
        );
        std::thread::spawn(move || knowledge::build_standalone(&loaded, &project, &data, progress))
    };
    // the engine's start build, at the same moment
    let store = SqliteStore::open(&store_dir(&data, &project), &project, 1).unwrap();
    let store: Arc<dyn Store> = Arc::new(store);
    let config = hae_config::KnowledgeConfig {
        git: false,
        ..Default::default()
    };
    let opts = Options {
        config,
        project_root: project.clone(),
        data_dir: Some(data.clone()),
        sessions: Some(SessionStore {
            dir: data.join("sessions"),
        }),
        secrets: vec![],
    };
    let (events, _rx) = tokio::sync::mpsc::channel(64);
    let core = KnowledgeCore::new(store.clone(), opts, events, None);
    assert!(
        Arc::ptr_eq(&core.progress(), &progress),
        "one reading per project"
    );
    core.build(None);
    core.settled().await;
    let built = tokio::task::spawn_blocking(move || standalone.join().unwrap())
        .await
        .unwrap()
        .expect("the set-up's build");
    stop.store(true, Ordering::SeqCst);
    sampler.join().unwrap();

    assert_eq!(progress.snapshot().phase, P::Done);
    assert_eq!(store.files().unwrap().len(), FILES, "every file once");
    assert!(built.stats.nodes > 0);
    let seen = seen.lock().unwrap();
    for pair in seen.windows(2) {
        assert!(
            rank(&pair[0]) <= rank(&pair[1]) || pair[0].phase == P::Off,
            "the reading went back: {:?} then {:?}",
            pair[0],
            pair[1]
        );
    }
    let files: Vec<&Reading> = seen.iter().filter(|r| r.phase == P::Files).collect();
    assert!(
        files.iter().all(|r| r.total == FILES as u64),
        "one walk counted the files: {:?}",
        files
            .iter()
            .map(|r| r.total)
            .collect::<std::collections::BTreeSet<_>>()
    );
}
