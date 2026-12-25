//! UI3: the six scripted sessions as wire notifications (`session/event`, `session/prompt`),
//! one JSON object per line, in `ui/tests/transcripts/recorded/` for the web app's reducer tests.
//! Ids, session ids, timings and the project path are normalised. Stale files fail with the
//! command that rewrites them: `HAE_UPDATE_TRANSCRIPTS=1 cargo test -p hae-host
//! --test record`.

mod common;

use std::path::PathBuf;

use common::*;
use serde_json::Value;

fn normalize(value: &mut Value, project: &str) {
    match value {
        Value::Object(map) => {
            // A tool call's own id is the script's (`c1`, `t1`), the same every run: kept, so the reducer joins a
            // call to its result and a child's events to their `task` call.
            let call = map.contains_key("name") && map.contains_key("arguments");
            for (key, v) in map.iter_mut() {
                let varies = key.ends_with("_ms")
                    // `session`: a child's session id in a `task` call's record (SUBAGENTS.md §4.4)
                    || matches!(key.as_str(), "session_id" | "session" | "request_id" | "tool_call_id")
                    || (key == "id" && v.is_string() && !call);
                if varies {
                    *v = Value::Null;
                } else {
                    normalize(v, project);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| normalize(v, project)),
        Value::String(s) => *s = s.replace(project, "[project]"),
        _ => {}
    }
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/tests/transcripts/recorded")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recorded_transcripts_are_current() {
    let update = std::env::var_os("HAE_UPDATE_TRANSCRIPTS").is_some();
    let mut stale = Vec::new();
    for name in SCENARIOS {
        let rec = record(name).await;
        let project = rec.env.project().display().to_string();
        let mut text = String::new();
        for notice in &rec.notices {
            let mut v = serde_json::to_value(notice.notification(&rec.slot)).unwrap();
            normalize(&mut v, &project);
            text.push_str(&serde_json::to_string(&v).unwrap());
            text.push('\n');
        }
        let path = dir().join(format!("{name}.jsonl"));
        if update {
            std::fs::create_dir_all(dir()).unwrap();
            std::fs::write(&path, &text).unwrap();
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            stale.push(path.display().to_string());
        }
    }
    assert!(
        stale.is_empty(),
        "stale recorded transcripts {stale:?}: run HAE_UPDATE_TRANSCRIPTS=1 cargo test -p \
         hae-host --test record"
    );
}
