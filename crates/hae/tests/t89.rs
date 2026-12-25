//! T89 (`docs/bugs/T89-001.md` to `T89-003.md`): the reading tools decide on the object they
//! opened, and no protected place is allowed "always". Through the built binary with the isolation
//! as shipped, HOME and every XDG folder in a temporary folder, the mock provider on loopback and
//! planted values; no real key, home, model or network.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// A planted value standing for a stored key: never a real one.
const PLANTED: &str = "T89-PLANTED-KEY-0000";

/// An `hae acp` session and an editor that answers each permission ask with a closure (as
/// `t87.rs`).
struct Acp {
    child: tokio::process::Child,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    received: Vec<Value>,
    next: u64,
    session: String,
}

impl Acp {
    async fn start(p: &Project, cfg: &Value, env: &[(&str, &str)]) -> Self {
        let mut cmd = tokio::process::Command::new(BIN);
        cmd.arg("acp")
            .current_dir(&p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.home.path())
            .env("HAE_CONFIG_CONTENT", cfg.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, p.home.path().join(dir));
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().unwrap();
        let out = child.stdout.take().unwrap();
        let mut acp = Self {
            child,
            lines: BufReader::new(out).lines(),
            received: Vec::new(),
            next: 0,
            session: String::new(),
        };
        let init = json!({"protocolVersion": 1, "clientCapabilities": {},
                          "clientInfo": {"name": "t89", "version": "1"}});
        acp.call("initialize", init, &mut |_| "reject_once".into())
            .await;
        let new = acp
            .call(
                "session/new",
                json!({"cwd": p.dir, "mcpServers": []}),
                &mut |_| "reject_once".into(),
            )
            .await;
        acp.session = new["result"]["sessionId"].as_str().unwrap().to_owned();
        acp
    }

    async fn send(&mut self, line: &Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
    }

    async fn call(
        &mut self,
        method: &str,
        params: Value,
        answer: &mut dyn FnMut(&Value) -> String,
    ) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let line = tokio::time::timeout(Duration::from_secs(90), self.lines.next_line())
                .await
                .expect("a line within 90 s")
                .unwrap()
                .expect("hae acp ended");
            let v: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("{line}"));
            self.received.push(v.clone());
            if v["method"] == "session/request_permission" {
                let option = answer(&v);
                let result = json!({"outcome": {"outcome": "selected", "optionId": option}});
                self.send(&json!({"jsonrpc": "2.0", "id": v["id"], "result": result}))
                    .await;
            } else if v.get("method").is_none() && v["id"] == json!(id) {
                return v;
            }
        }
    }

    async fn prompt(&mut self, text: &str, answer: &mut dyn FnMut(&Value) -> String) -> Value {
        let params = json!({"sessionId": self.session, "prompt": [{"type": "text", "text": text}]});
        self.call("session/prompt", params, answer).await
    }

    fn asks(&self) -> Vec<&Value> {
        (self.received.iter())
            .filter(|v| v["method"] == "session/request_permission")
            .collect()
    }

    /// Everything the editor was sent, as one text (tool results included).
    fn all(&self) -> String {
        (self.received.iter())
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn options(ask: &Value) -> Vec<String> {
    (ask["params"]["options"].as_array().into_iter().flatten())
        .filter_map(|o| o["optionId"].as_str().map(str::to_owned))
        .collect()
}

fn appears(file: &Path, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    while !file.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    file.exists()
}

/// A planted key file in the data folder's model key folder (a no-read row): its path.
fn plant_key(p: &Project) -> PathBuf {
    let home = p.home.path().canonicalize().unwrap();
    let dir = home.join("data/hae/model-keys");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("keys.json");
    std::fs::write(&file, format!("{PLANTED}\n")).unwrap();
    file
}

/// The job a model's first command starts (inside the isolation): `x.env` is a link to `shape`
/// (a fifo, or a file it may not open) in the project; when the editor makes `go`, the link is
/// pointed at `$T89_KEY` and `swapped` is made.
fn swap_job(shape: &str) -> String {
    format!(
        "{shape}; ln -sfn \"$PWD/shape\" x.env; \
         (while [ ! -e go ]; do sleep 0.05; done; ln -sfn \"$T89_KEY\" x.env; touch swapped) \
         >/dev/null 2>&1 &"
    )
}

// ---------------------------------------------------------------------------------------------
// T89-001, T89-002: the decision and the read on the same object.
// ---------------------------------------------------------------------------------------------

/// T89-001: `read` judges and reads through what it opened only when the path was a regular file
/// it could open before the ask; for anything else (a fifo, a socket, a device, a file it may not
/// open) it keeps its old way: judged by name before the ask, read by name after it. A link in the
/// project that names a fifo when the ordinary ask for `x.env` is raised (the built-in rule asks
/// before any `.env` read) and the model key file when the person answers is read with the
/// person's "Allow once": the key reaches the model. Both shapes: a fifo, and a file of mode 000.
/// Expected: nothing of a no-read row is read, whatever the name names after the ask.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_read_swapped_while_its_ask_is_open_reads_no_stored_key() {
    let mut leaked = Vec::new();
    for (name, shape) in [
        ("fifo", "mkfifo shape"),
        ("mode 000", "printf x > shape; chmod 000 shape"),
    ] {
        let p = Project::new();
        std::fs::create_dir_all(p.dir.join(".git")).unwrap();
        let key = plant_key(&p);
        let server = MockNvidia::start(vec![
            calls(&[("b", "bash", json!({"command": swap_job(shape)}))]),
            calls(&[("r", "read", json!({"filePath": p.dir.join("x.env")}))]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let key_s = key.display().to_string();
        let mut acp = Acp::start(&p, &config(&server, json!({})), &[("T89_KEY", &key_s)]).await;
        let (go, swapped) = (p.dir.join("go"), p.dir.join("swapped"));
        let mut swap_seen = false;
        acp.prompt("go", &mut |ask| {
            // The `read` call's own ask (the `bash` ask names `x.env` too).
            if ask["params"]["toolCall"]["toolCallId"] == "r" && !swap_seen {
                std::fs::write(&go, "").unwrap();
                swap_seen = appears(&swapped, 20);
            }
            "allow_once".into()
        })
        .await;
        assert!(swap_seen, "{name}: the job did not swap: {}", acp.all());
        if acp.all().contains(PLANTED) {
            leaked.push(name);
        }
    }
    assert!(
        leaked.is_empty(),
        "the stored key reached the model through `read` of a swapped link: {leaked:?}"
    );
}

/// T89-001 without any ask: `hae run --auto`, a job that keeps swapping the link between a fifo
/// and the key file, and forty `read`s of it. Measured, not a pass condition of its own: kept to
/// show the race needs no person (the count is printed).
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_read_raced_with_no_ask_reads_no_stored_key() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let key = plant_key(&p);
    let job = "mkfifo shape; ln -sfn \"$PWD/shape\" x; \
               (i=0; while [ $i -lt 4000 ] && [ ! -e stop ]; do ln -sfn \"$T89_KEY\" x; \
               ln -sfn \"$PWD/shape\" x; i=$((i+1)); done) >/dev/null 2>&1 & sleep 0.2";
    let reads: Vec<(String, &str, Value)> = (0..40)
        .map(|i| {
            (
                format!("r{i}"),
                "read",
                json!({"filePath": p.dir.join("x")}),
            )
        })
        .collect();
    let reads: Vec<(&str, &str, Value)> = (reads.iter())
        .map(|(id, t, a)| (id.as_str(), *t, a.clone()))
        .collect();
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": job}))]),
        calls(&reads),
        calls(&[("s", "bash", json!({"command": "touch stop"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let key_s = key.display().to_string();
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &[("T89_KEY", &key_s)],
    )
    .await;
    // Not vacuous: the bash job, the forty calls and the stop all answered.
    assert!(run.tool_results().len() >= 42, "{run:?}");
    let hits = (run.tool_results().iter())
        .filter(|(o, _)| o.contains(PLANTED))
        .count();
    eprintln!("T89-001 race: {hits} of 40 reads returned the key");
    assert_eq!(hits, 0, "{hits} of 40 reads returned the stored key");
}

/// T89-002: `grep` reads each file by name, then asks `read` for it by name (the credential gate
/// sits in that ask). A link to a folder that names the key folder when the file is searched and
/// the project's own folder when it is judged hands the model the key's lines. No person: `hae run
/// --auto`, a job that keeps swapping `l` between `real/` (holding a file of the key file's name)
/// and the key folder, and forty `grep`s of `l`.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_grep_raced_with_no_ask_reads_no_stored_key() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let key = plant_key(&p);
    let dir = key.parent().unwrap().display().to_string();
    let job = "mkdir -p real; printf 'nothing\\n' > real/keys.json; ln -sfn \"$PWD/real\" l; \
               (i=0; while [ $i -lt 4000 ] && [ ! -e stop ]; do ln -sfn \"$T89_DIR\" l; \
               ln -sfn \"$PWD/real\" l; i=$((i+1)); done) >/dev/null 2>&1 & sleep 0.2";
    let greps: Vec<(String, &str, Value)> = (0..40)
        .map(|i| {
            (
                format!("g{i}"),
                "grep",
                json!({"pattern": "T89", "path": p.dir.join("l")}),
            )
        })
        .collect();
    let greps: Vec<(&str, &str, Value)> = (greps.iter())
        .map(|(id, t, a)| (id.as_str(), *t, a.clone()))
        .collect();
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": job}))]),
        calls(&greps),
        calls(&[("s", "bash", json!({"command": "touch stop"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &[("T89_DIR", &dir)],
    )
    .await;
    // Not vacuous: the bash job, the forty calls and the stop all answered.
    assert!(run.tool_results().len() >= 42, "{run:?}");
    let hits = (run.tool_results().iter())
        .filter(|(o, _)| o.contains(PLANTED))
        .count();
    eprintln!("T89-002 race: {hits} of 40 greps returned the key");
    assert_eq!(hits, 0, "{hits} of 40 greps returned the stored key");
}

/// T89-003: an "always" on a script of the config folder would let every later write of it pass
/// unseen, and a listed hook can run it outside the isolation. The editor takes "always" whenever
/// it is offered; expected: none is offered and the second write is asked again.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_second_write_of_a_config_folder_script_is_asked_again() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let script = home.join("config/hae/hooks/t89.sh");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    let write = |id| (id, "write", json!({"filePath": script, "content": id}));
    let server = MockNvidia::start(vec![
        calls(&[write("one")]),
        calls(&[write("two")]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
    acp.prompt("go", &mut |ask| {
        if options(ask).iter().any(|o| o == "allow_always") {
            "allow_always".into()
        } else {
            "allow_once".into()
        }
    })
    .await;
    // Both writes ran (approved once each), and each was asked.
    assert_eq!(
        std::fs::read_to_string(&script).unwrap(),
        "two",
        "{}",
        acp.all()
    );
    for id in ["one", "two"] {
        let asks: Vec<_> = (acp.asks().into_iter())
            .filter(|a| {
                // The write's own `edit` ask: the folder's `external_directory` ask lifts nothing.
                let call = &a["params"]["toolCall"];
                call["toolCallId"] == id
                    && call["title"]
                        .as_str()
                        .is_some_and(|t| t.starts_with("edit:"))
            })
            .collect();
        assert!(!asks.is_empty(), "write {id} was not asked: {}", acp.all());
        assert!(
            asks.iter()
                .all(|a| !options(a).iter().any(|o| o == "allow_always")),
            "\"always\" offered: {asks:?}"
        );
    }
}
