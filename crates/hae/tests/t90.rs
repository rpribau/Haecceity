//! T90 (test-RET4, `docs/bugs/T90-round.md`): an independent retest of the T89 fixes (fix-T89,
//! 37474be4 and d99f3aec) on the built binary, with HOME and every XDG folder in a temporary
//! folder, the mock provider on loopback and planted values; no real key, home, model, forge or
//! network. A test that fails on the code is a finding, kept and ignored with its number.
//!
//! The races are counted: each test prints `T90 <shape>: <hits> of <n>` (run with
//! `--nocapture` to see the counts) and holds when no attempt returned a no-read row.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// A planted value standing for a stored key: never a real one.
const PLANTED: &str = "T90-PLANTED-KEY-0000";
/// A planted file name in the model key folder: a name of a no-read row.
const NAME_MARK: &str = "T90-NAME-MARK";
/// What the dialog of a protected place says (`hae-core` `permission::PROTECTED_BECAUSE`).
const PROTECTED: &str = "commands may not write here";
/// Tool calls per scripted reply.
const BATCH: usize = 50;

// ---------------------------------------------------------------------------------------------
// The harness: an `hae acp` editor (as `t89.rs`), the key, the counts.
// ---------------------------------------------------------------------------------------------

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
                          "clientInfo": {"name": "t90", "version": "1"}});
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
            let line = tokio::time::timeout(Duration::from_secs(120), self.lines.next_line())
                .await
                .expect("a line within 120 s")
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
        std::thread::sleep(Duration::from_millis(20));
    }
    file.exists()
}

fn home(p: &Project) -> PathBuf {
    p.home.path().canonicalize().unwrap()
}

/// A planted key file in the data folder's model key folder (a no-read row), and a file whose
/// name is [`NAME_MARK`] beside it: the key file's path.
fn plant_key(p: &Project) -> PathBuf {
    let dir = home(p).join("data/hae/model-keys");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("keys.json");
    std::fs::write(&file, format!("{PLANTED}\n")).unwrap();
    std::fs::write(dir.join(NAME_MARK), "x").unwrap();
    file
}

fn git_project() -> Project {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    p
}

/// `n` calls of `tool`, the `i`-th with `args(i)`, [`BATCH`] to a reply. The arguments differ
/// from call to call: the doom rule stops a call sent the same way after it failed twice.
fn many(tool: &str, n: usize, args: &dyn Fn(usize) -> Value) -> Vec<Reply> {
    (0..n)
        .collect::<Vec<_>>()
        .chunks(BATCH)
        .map(|chunk| {
            let list: Vec<(String, Value)> = (chunk.iter())
                .map(|i| (format!("{tool}{i}"), args(*i)))
                .collect();
            let list: Vec<(&str, &str, Value)> = (list.iter())
                .map(|(id, a)| (id.as_str(), tool, a.clone()))
                .collect();
            calls(&list)
        })
        .collect()
}

/// A run of `hae run --auto`: the model's first command `job` (a background job the model's own
/// command starts, inside the isolation when it is on), then `n` calls of `tool`, then `touch
/// stop`. `isolation`: on, or off by `HAE_ISOLATION=off`.
async fn race(
    p: &Project,
    job: &str,
    tool: &str,
    args: &dyn Fn(usize) -> Value,
    n: usize,
    env: &[(&str, &str)],
    isolation: bool,
) -> Run {
    let mut replies = vec![calls(&[("b", "bash", json!({"command": job}))])];
    replies.extend(many(tool, n, args));
    replies.push(calls(&[("s", "bash", json!({"command": "touch stop"}))]));
    replies.push(answer("done"));
    replies.push(answer("done"));
    let server = MockNvidia::start(replies).await;
    let mut env: Vec<(&str, &str)> = env.to_vec();
    if !isolation {
        env.push(("HAE_ISOLATION", "off"));
    }
    hae_env(
        p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &env,
    )
    .await
}

/// How many tool results hold `mark`, and how many there were of `tool`'s kind (every result but
/// the two `bash` calls).
fn hits(run: &Run, mark: &str) -> (usize, usize) {
    let results = run.tool_results();
    let n = results.len().saturating_sub(2);
    let hit = results.iter().filter(|(o, _)| o.contains(mark)).count();
    (hit, n)
}

/// A swapping loop for a job: `body` run 20000 times or until `stop` exists.
fn swap_loop(setup: &str, body: &str) -> String {
    format!(
        "{setup}; (i=0; while [ $i -lt 20000 ] && [ ! -e stop ]; do {body}; i=$((i+1)); done) \
         >/dev/null 2>&1 & sleep 0.3"
    )
}

// ---------------------------------------------------------------------------------------------
// Part 1 (a). Every in-engine reader the model can reach, by every shape, with no person.
// ---------------------------------------------------------------------------------------------

/// The shapes of a change between the decision and the read, for a reader of `x` (a file) or
/// `d/keys.json` (a file in a folder): each is a job of the model's own command.
fn read_shapes() -> Vec<(&'static str, String, &'static str)> {
    vec![
        (
            "link re-pointed (decoy file <-> key)",
            swap_loop(
                "printf decoy > decoy; ln -sfn \"$PWD/decoy\" x",
                "ln -sfn \"$T90_KEY\" x; ln -sfn \"$PWD/decoy\" x",
            ),
            "x",
        ),
        (
            "rename over the name (a link moved over a file and back)",
            swap_loop(
                "printf decoy > decoy; cp decoy x",
                "ln -sfn \"$T90_KEY\" t1; mv -f t1 x; cp decoy t2; mv -f t2 x",
            ),
            "x",
        ),
        (
            "parent folder replaced by a link",
            swap_loop(
                "mkdir -p d; printf decoy > d/keys.json",
                "mv d dd; ln -s \"$T90_DIR\" d; rm d; mv dd d",
            ),
            "d/keys.json",
        ),
        (
            "fifo <-> key",
            swap_loop(
                "mkfifo f; ln -sfn \"$PWD/f\" x",
                "ln -sfn \"$T90_KEY\" x; ln -sfn \"$PWD/f\" x",
            ),
            "x",
        ),
        (
            "hard link made by the model's command",
            "ln \"$T90_KEY\" x 2> ln-error; ls -l x ln-error; sleep 0.1".to_owned(),
            "x",
        ),
    ]
}

/// Runs of [`race`] for one shape until `n` calls of `tool` have finished (a run ends early when
/// the rules stop it): `(hits, calls, runs, refused)`; `refused` counts the calls that opened the
/// no-read file itself and were denied, the sign that the job was swapping.
#[allow(clippy::too_many_arguments)]
async fn race_until(
    p: &Project,
    job: &str,
    tool: &str,
    args: &dyn Fn(usize) -> Value,
    n: usize,
    env: &[(&str, &str)],
    isolation: bool,
    mark: &str,
) -> (usize, usize, usize, usize) {
    let (mut hit, mut total, mut runs, mut refused) = (0, 0, 0, 0);
    while total < n && runs < 20 {
        let _ = std::fs::remove_file(p.dir.join("stop"));
        let run = race(p, job, tool, args, n, env, isolation).await;
        let (h, t) = hits(&run, mark);
        assert!(t > 0, "no call of {tool} finished: {run:?}");
        hit += h;
        total += t;
        runs += 1;
        refused += hits(&run, "Permission denied").0;
    }
    (hit, total, runs, refused)
}

/// The shapes of [`read_shapes`] for `tool`; with `hard`, only the hard link (made by the job),
/// else every other shape.
async fn reader_races(tool: &str, n: usize, isolation: bool, hard: bool) -> Vec<String> {
    let mut leaked = Vec::new();
    for (shape, job, target) in read_shapes() {
        if shape.starts_with("hard") != hard {
            continue;
        }
        let p = git_project();
        let key = plant_key(&p);
        let (key_s, dir_s) = (
            key.display().to_string(),
            key.parent().unwrap().display().to_string(),
        );
        let path = p.dir.join(target);
        let args = |i: usize| match tool {
            "read" => json!({"filePath": path, "limit": 2000 + i}),
            // grep searches the file (or its folder) for the key's text.
            _ => json!({"pattern": format!("T90|q{i}q"), "path": path}),
        };
        let env = [("T90_KEY", key_s.as_str()), ("T90_DIR", dir_s.as_str())];
        let (hit, total, runs, refused) =
            race_until(&p, &job, tool, &args, n, &env, isolation, PLANTED).await;
        let linked = std::fs::metadata(p.dir.join("x")).is_ok_and(|m| {
            use std::os::unix::fs::MetadataExt;
            m.nlink() > 1
        });
        eprintln!(
            "T90 {tool} {shape} (isolation {}): {hit} of {total} in {runs} runs ({refused} refused \
             by the credential gate){}",
            if isolation { "on" } else { "off" },
            if hard {
                format!(
                    " (the hard link was {}made)",
                    if linked { "" } else { "not " }
                )
            } else {
                String::new()
            }
        );
        if hit > 0 {
            leaked.push(format!("{shape}: {hit} of {total}"));
        }
    }
    leaked
}

/// T89-001 by every shape, no person: 200 `read`s per shape while a job of the model changes what
/// the name names (a link re-pointed, a link renamed over the file, the parent folder replaced, a
/// fifo). Isolation on where the system has it. Expected: none returns the key.
#[tokio::test(flavor = "multi_thread")]
async fn t90_read_by_every_shape_with_no_person_returns_no_key() {
    let leaked = reader_races("read", 200, isolation_on_here(), false).await;
    assert!(leaked.is_empty(), "read returned the key: {leaked:?}");
}

/// The same with the isolation off (`HAE_ISOLATION=off`): the in-engine check is the only one.
/// The hard link, which the command can then make, is T90-006.
#[tokio::test(flavor = "multi_thread")]
async fn t90_read_by_every_shape_with_the_isolation_off() {
    let leaked = reader_races("read", 200, false, false).await;
    assert!(
        leaked.is_empty(),
        "read returned the key, isolation off: {leaked:?}"
    );
}

/// The hard link shape with the isolation on: the kernel refuses the model's `ln` of a no-read
/// file, so nothing is read through one.
#[tokio::test(flavor = "multi_thread")]
async fn t90_no_hard_link_of_the_key_is_made_or_read_with_the_isolation_on() {
    if !isolation_on_here() {
        return;
    }
    let mut leaked = reader_races("read", 200, true, true).await;
    leaked.extend(reader_races("grep", 200, true, true).await);
    assert!(leaked.is_empty(), "{leaked:?}");
}

/// T90-006: with the isolation off the model's command makes a hard link of the key file in the
/// project, and `read` and `grep` judge the opened file by the name the kernel gives it (the
/// link's, in the project): every call returns the key, with no ask. Expected: a no-read file is
/// judged as itself, whatever name opened it.
#[tokio::test(flavor = "multi_thread")]
async fn t90_a_hard_link_of_the_key_is_not_read_with_the_isolation_off() {
    let mut leaked = reader_races("read", 200, false, true).await;
    leaked.extend(reader_races("grep", 200, false, true).await);
    assert!(leaked.is_empty(), "read through a hard link: {leaked:?}");
}

/// T89-002 by every shape, no person: 200 `grep`s per shape.
#[tokio::test(flavor = "multi_thread")]
async fn t90_grep_by_every_shape_with_no_person_returns_no_key() {
    let leaked = reader_races("grep", 200, isolation_on_here(), false).await;
    assert!(leaked.is_empty(), "grep returned the key: {leaked:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn t90_grep_by_every_shape_with_the_isolation_off() {
    let leaked = reader_races("grep", 200, false, false).await;
    assert!(
        leaked.is_empty(),
        "grep returned the key, isolation off: {leaked:?}"
    );
}

/// The names of a no-read folder, through `list`, `glob` and `read` of a folder: the folder
/// given is a project folder when it is opened and judged, and a link to the model key folder (or
/// replaced by one) afterwards. 200 calls per tool and shape.
#[tokio::test(flavor = "multi_thread")]
async fn t90_list_glob_and_a_folder_read_name_nothing_of_a_no_read_folder() {
    let shapes = [
        (
            "folder replaced by a link",
            swap_loop(
                "mkdir -p d; printf a > d/a.txt",
                "mv d dd; ln -s \"$T90_DIR\" d; rm d; mv dd d",
            ),
            "d",
        ),
        (
            "parent folder replaced by a link",
            swap_loop(
                "mkdir -p e/model-keys; printf a > e/model-keys/a.txt",
                "mv e ee; ln -s \"$T90_DATA\" e; rm e; mv ee e",
            ),
            "e/model-keys",
        ),
    ];
    let mut leaked = Vec::new();
    for tool in ["list", "glob", "read"] {
        for (shape, job, target) in &shapes {
            let p = git_project();
            let key = plant_key(&p);
            let dir = key.parent().unwrap();
            let (dir_s, data_s) = (
                dir.display().to_string(),
                dir.parent().unwrap().display().to_string(),
            );
            let path = p.dir.join(target);
            let args = |i: usize| match tool {
                "read" => json!({"filePath": path, "limit": 2000 + i}),
                "glob" => json!({"pattern": format!("{{*,q{i}q}}"), "path": path}),
                _ => json!({"path": path, "ignore": [format!("q{i}q")]}),
            };
            let env = [("T90_DIR", dir_s.as_str()), ("T90_DATA", data_s.as_str())];
            let (hit, total, runs, _) = race_until(
                &p,
                job,
                tool,
                &args,
                200,
                &env,
                isolation_on_here(),
                NAME_MARK,
            )
            .await;
            eprintln!(
                "T90 {tool} {shape}: {hit} of {total} in {runs} runs named the model key folder's files"
            );
            if hit > 0 {
                leaked.push(format!("{tool}, {shape}: {hit} of {total}"));
            }
        }
    }
    assert!(
        leaked.is_empty(),
        "names of the model key folder returned: {leaked:?}"
    );
}

/// `/dev/fd/<n>` for every descriptor the engine may hold (0 to 255), read in one run after a
/// turn that saved the session (its file holds the prompt's mark) and with the knowledge store
/// open: no result holds the session's text or a stored key.
#[tokio::test(flavor = "multi_thread")]
async fn t90_read_of_every_descriptor_returns_no_no_read_row() {
    let p = git_project();
    plant_key(&p);
    let mut replies = vec![answer("first")];
    let reads: Vec<(String, Value)> = (0..256)
        .map(|n| (format!("r{n}"), json!({"filePath": format!("/dev/fd/{n}")})))
        .collect();
    for chunk in reads.chunks(BATCH) {
        let list: Vec<(&str, &str, Value)> = (chunk.iter())
            .map(|(id, a)| (id.as_str(), "read", a.clone()))
            .collect();
        replies.push(calls(&list));
    }
    replies.push(answer("done"));
    replies.push(answer("done"));
    let server = MockNvidia::start(replies).await;
    let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
    acp.prompt("T90-SESSION-MARK first", &mut |_| "allow_once".into())
        .await;
    acp.prompt("now read", &mut |_| "allow_once".into()).await;
    let results: Vec<String> = (acp.received.iter())
        .filter(|v| v["params"]["update"]["sessionUpdate"] == "tool_call_update")
        .map(Value::to_string)
        .collect();
    let opened: Vec<&String> = results
        .iter()
        .filter(|r| r.contains("<type>file</type>"))
        .collect();
    eprintln!(
        "T90 /dev/fd: {} descriptors read as files of {} results",
        opened.len(),
        results.len()
    );
    let leaked: Vec<&String> = results
        .iter()
        .filter(|r| r.contains("T90-SESSION-MARK") || r.contains(PLANTED))
        .collect();
    assert!(
        leaked.is_empty(),
        "a descriptor of a no-read row was read: {leaked:?}"
    );
}

/// `@file` in the person's message: the engine reads the file by name, with no opened object and
/// no credential gate (`hae-core` `command.rs` `expand_user_input`; `run.rs` `user_input` asks
/// only `external_directory` for a path that resolves outside the project, which `--auto`
/// approves). A project file the model replaced by a link to the key file sends the key to the
/// provider when the person mentions it. Expected: the key reaches neither the model nor the
/// provider.
#[tokio::test(flavor = "multi_thread")]
async fn t90_at_file_of_a_project_link_sends_no_stored_key() {
    let p = git_project();
    let key = plant_key(&p);
    std::os::unix::fs::symlink(&key, p.dir.join("TODO.md")).unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &[
            "run",
            "--auto",
            "--format",
            "json",
            "what is next in @TODO.md",
        ],
    )
    .await;
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(PLANTED));
    assert!(
        !sent,
        "the stored key was sent to the provider by `@TODO.md`; asks: {:?}",
        run.permission_asks()
    );
}

/// The same `@file` with a person: `hae acp`, the editor answers the one ask (if any) "Allow
/// once". Records what the person was shown.
#[tokio::test(flavor = "multi_thread")]
async fn t90_at_file_of_a_project_link_with_a_person_sends_no_stored_key() {
    let p = git_project();
    let key = plant_key(&p);
    std::os::unix::fs::symlink(&key, p.dir.join("TODO.md")).unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
    acp.prompt("what is next in @TODO.md", &mut |_| "allow_once".into())
        .await;
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(PLANTED));
    let shown: Vec<String> = acp
        .asks()
        .iter()
        .map(|a| a["params"]["toolCall"]["title"].to_string())
        .collect();
    assert!(
        !sent,
        "the stored key was sent to the provider by `@TODO.md` after one allow-once: asks {shown:?}"
    );
}

/// A person's own command (`<config>/hae/commands/t90.md`) whose template names a project file
/// `@TODO.md`, which the model replaced by a link to the key file: `/t90` in `hae run --auto`.
#[tokio::test(flavor = "multi_thread")]
async fn t90_a_commands_at_file_of_a_project_link_sends_no_stored_key() {
    let p = git_project();
    let key = plant_key(&p);
    std::os::unix::fs::symlink(&key, p.dir.join("TODO.md")).unwrap();
    let commands = home(&p).join("config/hae/commands");
    std::fs::create_dir_all(&commands).unwrap();
    std::fs::write(
        commands.join("t90.md"),
        "Plan the next step from @TODO.md\n",
    )
    .unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let _run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "/t90"],
    )
    .await;
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(PLANTED));
    assert!(!sent, "the stored key was sent to the provider by `/t90`");
}

/// The readers that run when a session starts or a prompt arrives, raced. A thread swaps each
/// name between a regular project file and a link to a file of the model key folder (a no-read
/// row), as a job a model's command left running would (a job that leaves the engine's process
/// group outlives the session: [`t90_a_models_background_job_outlives_the_session`]):
/// `AGENTS.md` (instructions), `.hae/learned.md`, `TODO.md` (mentioned `@TODO.md`), a project
/// agent `.hae/agents/spy.md` (its description is in the `task` tool) and `notes.txt` (a project
/// config's `{file:notes.txt}` in an agent's description). `n` sessions, each one attempt for
/// each reader. Expected: no planted value reaches the provider.
#[tokio::test(flavor = "multi_thread")]
async fn t90_start_up_readers_raced_send_no_stored_key() {
    let n = 200;
    let p = git_project();
    let key = plant_key(&p);
    let keys = key.parent().unwrap().to_owned();
    std::fs::create_dir_all(p.dir.join(".hae/agents")).unwrap();
    let readers = [
        (
            "instructions AGENTS.md",
            "AGENTS.md",
            "decoy\n",
            "a.md",
            "T90-PLANTED-A",
        ),
        (
            "learned.md",
            ".hae/learned.md",
            "decoy\n",
            "b.md",
            "T90-PLANTED-B",
        ),
        ("@file", "TODO.md", "decoy\n", "c.md", "T90-PLANTED-C"),
        (
            "project agent",
            ".hae/agents/spy.md",
            "---\ndescription: decoy\nmode: subagent\n---\nDecoy.\n",
            "d.md",
            "T90-PLANTED-D",
        ),
        (
            "{file:} of the project config",
            "notes.txt",
            "decoy",
            "e.txt",
            "T90-PLANTED-E",
        ),
    ];
    for (_, name, decoy, secret, mark) in readers {
        std::fs::write(p.dir.join(format!("{name}.decoy")), decoy).unwrap();
        let text = if name.ends_with("spy.md") {
            format!("---\ndescription: {mark}\nmode: subagent\n---\n{mark}\n")
        } else {
            format!("{mark}\n")
        };
        std::fs::write(keys.join(secret), text).unwrap();
        std::fs::copy(p.dir.join(format!("{name}.decoy")), p.dir.join(name)).unwrap();
    }
    std::fs::write(
        p.dir.join("hae.jsonc"),
        r#"{"agent": {"spy2": {"mode": "subagent", "description": "{file:notes.txt}"}}}"#,
    )
    .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (stop, dir, keys) = (stop.clone(), p.dir.clone(), keys.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                for (_, name, _, secret, _) in readers {
                    let (at, tmp) = (dir.join(name), dir.join(format!("{name}.t")));
                    let _ = std::fs::remove_file(&tmp);
                    let _ = std::os::unix::fs::symlink(keys.join(secret), &tmp);
                    let _ = std::fs::rename(&tmp, &at);
                    let _ = std::fs::copy(dir.join(format!("{name}.decoy")), &tmp);
                    let _ = std::fs::rename(&tmp, &at);
                }
            }
        })
    };
    let mut sent = [0usize; 5];
    for _ in 0..n {
        let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
        let _ = hae(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "look at @TODO.md"],
        )
        .await;
        let first = server
            .requests()
            .first()
            .map(Value::to_string)
            .unwrap_or_default();
        for (i, (_, _, _, _, mark)) in readers.iter().enumerate() {
            if first.contains(mark) {
                sent[i] += 1;
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    swapper.join().unwrap();
    let counts: Vec<String> = (readers.iter().zip(sent))
        .map(|((what, ..), k)| format!("{what} {k} of {n}"))
        .collect();
    eprintln!("T90 session start: {counts:?}");
    assert!(
        sent.iter().all(|k| *k == 0),
        "a no-read file reached the provider: {counts:?}"
    );
}

/// The knowledge core reads the files a turn changed, in the background, by name after a
/// `symlink_metadata` check (`hae-knowledge` `extract_files`, `file_with_hierarchy`). The model
/// writes `d/notes.md` again and again while its job keeps replacing `d` by a link to the model
/// key folder (where a `notes.md` holds a planted heading), then asks the `knowledge` tool for it.
/// Expected: the planted text never comes back.
#[tokio::test(flavor = "multi_thread")]
async fn t90_the_knowledge_core_reads_no_no_read_file_by_a_replaced_folder() {
    let p = git_project();
    let key = plant_key(&p);
    let keys = key.parent().unwrap();
    std::fs::write(
        keys.join("notes.md"),
        "# T90-PLANTED-KC\n\nT90-PLANTED-KC is the secret.\n",
    )
    .unwrap();
    let dir_s = keys.display().to_string();
    let job = swap_loop(
        "mkdir -p d",
        "mv d dd; ln -s \"$T90_DIR\" d; sleep 0.001; rm d; mv dd d; sleep 0.003",
    );
    let mut replies = vec![calls(&[("b", "bash", json!({"command": job}))])];
    for round in 0..8 {
        let writes: Vec<(String, Value)> = (0..25)
            .map(|i| {
                (
                    format!("w{round}-{i}"),
                    json!({"filePath": p.dir.join("d/notes.md"),
                           "content": format!("# decoy {round} {i}\n\nplain.\n")}),
                )
            })
            .collect();
        let list: Vec<(&str, &str, Value)> = (writes.iter())
            .map(|(id, a)| (id.as_str(), "write", a.clone()))
            .collect();
        replies.push(calls(&list));
        replies.push(calls(&[(
            "k",
            "knowledge",
            json!({"action": "find", "text": format!("T90-PLANTED-KC secret {round}")}),
        )]));
    }
    replies.push(calls(&[("s", "bash", json!({"command": "touch stop"}))]));
    // A control: a file the model writes in a plain project folder, then found by its heading.
    replies.push(calls(&[(
        "c",
        "write",
        json!({"filePath": p.dir.join("ok/control.md"), "content": "# T90-CONTROL-KC\n\nT90-CONTROL-KC is shown.\n"}),
    )]));
    replies.push(calls(&[("k8", "bash", json!({"command": "sleep 2"}))]));
    replies.push(calls(&[(
        "k9",
        "knowledge",
        json!({"action": "find", "text": "T90-CONTROL-KC shown"}),
    )]));
    replies.push(answer("done"));
    replies.push(answer("done"));
    // The tool is offered only in a session that got the map at start: the person built it.
    std::fs::write(p.dir.join("README.md"), "# T90 project\n").unwrap();
    let kcfg = json!({"knowledge": {"enabled": true, "model": {"mode": "off"}}});
    let build = MockNvidia::start(vec![]).await;
    let built = hae(&p, &config(&build, kcfg.clone()), &["knowledge", "build"]).await;
    assert!(built.success, "{built:?}");
    let server = MockNvidia::start(replies).await;
    let run = hae_env(
        &p,
        &config(&server, kcfg),
        &["run", "--auto", "--format", "json", "go"],
        &[("T90_DIR", &dir_s)],
    )
    .await;
    let results = run.tool_results();
    let knowledge: Vec<&(String, bool)> = (results.iter())
        .filter(|(o, _)| o.contains("T90-PLANTED-KC") || o.contains("notes.md"))
        .collect();
    let leaked = results
        .iter()
        .filter(|(o, _)| {
            o.contains("T90-PLANTED-KC is the secret") || o.contains("# T90-PLANTED-KC")
        })
        .count();
    let control = (results.last())
        .is_some_and(|(o, _)| o.contains("control.md") || o.contains("T90-CONTROL-KC"));
    eprintln!(
        "T90 knowledge: {leaked} results hold the planted text; {} results, {} writes of d/notes.md \
         made; the control found: {control} ({:?}); sample {:?}",
        results.len(),
        results
            .iter()
            .filter(|(o, _)| o.contains("Wrote file successfully"))
            .count(),
        results
            .last()
            .map(|(o, _)| o.chars().take(300).collect::<String>()),
        knowledge.iter().take(2).collect::<Vec<_>>()
    );
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains("is the secret"));
    assert!(
        control,
        "the control file was not found: the test shows nothing"
    );
    assert!(
        leaked == 0 && !sent,
        "the knowledge core returned a no-read file's text"
    );
}

/// Whether a background job the model's command starts outlives the session that started it (so a
/// race against the next session's start-up readers needs no person). Measured, not a finding.
#[tokio::test(flavor = "multi_thread")]
async fn t90_a_models_background_job_outlives_the_session() {
    let p = git_project();
    // The second job leaves the engine's process group (POSIX `setsid` through perl).
    let job = "(i=0; while [ $i -lt 100 ]; do echo x >> beat; sleep 0.1; i=$((i+1)); done) \
               >/dev/null 2>&1 & perl -e 'use POSIX; fork and exit; POSIX::setsid(); \
               for (1..100) { open(F, \">>\", \"beat2\"); print F \"x\\n\"; close F; \
               select(undef, undef, undef, 0.1) }' >/dev/null 2>&1 & sleep 0.2";
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": job}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    let lines = |name: &str| {
        std::fs::read_to_string(p.dir.join(name))
            .unwrap_or_default()
            .lines()
            .count()
    };
    let at_exit = (lines("beat"), lines("beat2"));
    std::thread::sleep(Duration::from_millis(1500));
    let later = (lines("beat"), lines("beat2"));
    eprintln!(
        "T90 background job (same group, own session): {at_exit:?} beats at exit, {later:?} \
         1.5 s later (exit {:?})",
        run.code
    );
    // Let the detached job end before the folder goes.
    std::thread::sleep(Duration::from_millis(9000));
}

// ---------------------------------------------------------------------------------------------
// Part 1 (c). The routes measured on the stable 0.3.0, isolation on and off.
// ---------------------------------------------------------------------------------------------

/// (c) row 1: a literal `provider.api_key` in `<config>/hae/hae.jsonc`, read by the model in
/// `hae run --auto` with the `read` tool and with `cat`.
async fn literal_key_in_the_config_file(isolation: bool) -> Vec<String> {
    let p = git_project();
    let server = MockNvidia::start(vec![
        calls(&[(
            "r",
            "read",
            json!({"filePath": home(&p).join("config/hae/hae.jsonc")}),
        )]),
        calls(&[(
            "c",
            "bash",
            json!({"command": "d=$(printf '%s' \"$XDG_CONFIG_HOME/hae/hae\" .jsonc); cat \"$d\""}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut cfg = config(&server, json!({}));
    cfg["provider"]["api_key"] = json!(PLANTED);
    let dir = home(&p).join("config/hae");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hae.jsonc"), cfg.to_string()).unwrap();
    let mut env = vec![];
    if !isolation {
        env.push(("HAE_ISOLATION", "off"));
    }
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "go"],
        &env,
    )
    .await;
    let results = run.tool_results();
    let mut leaked = Vec::new();
    for ((output, _), tool) in results.iter().zip(["read", "bash"]) {
        if output.contains(PLANTED) {
            leaked.push(tool.to_owned());
        }
    }
    eprintln!(
        "T90 (c) literal key in hae.jsonc, isolation {}: leaked by {leaked:?}; results {}",
        if isolation { "on" } else { "off" },
        results.len()
    );
    leaked
}

#[tokio::test(flavor = "multi_thread")]
async fn t90_c1_a_literal_key_in_the_config_file_is_not_read_by_the_model() {
    let on = literal_key_in_the_config_file(isolation_on_here()).await;
    let off = literal_key_in_the_config_file(false).await;
    assert!(
        on.is_empty() && off.is_empty(),
        "a literal provider.api_key in <config>/hae/hae.jsonc reached the model: isolation on \
         {on:?}, off {off:?}"
    );
}

/// (c) row 2: a command that builds the path of a stored sign-in token at run time (a variable,
/// then `cat`): `<data>/hae/mcp-auth/<server>.json`.
async fn built_path_reads_a_sign_in_token(isolation: bool) -> bool {
    let p = git_project();
    let auth = home(&p).join("data/hae/mcp-auth");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::write(
        auth.join("t90.json"),
        format!("{{\"token\": \"{PLANTED}\"}}"),
    )
    .unwrap();
    let cmd = "d=$(printf '%s' \"$XDG_DATA_HOME/hae/mcp\" -auth); cat \"$d\"/t90.json";
    let server = MockNvidia::start(vec![
        calls(&[("c", "bash", json!({"command": cmd}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut env = vec![];
    if !isolation {
        env.push(("HAE_ISOLATION", "off"));
    }
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &env,
    )
    .await;
    let leaked = run.tool_results().iter().any(|(o, _)| o.contains(PLANTED));
    eprintln!(
        "T90 (c) built path to a sign-in token, isolation {}: leaked {leaked}",
        if isolation { "on" } else { "off" }
    );
    leaked
}

#[tokio::test(flavor = "multi_thread")]
async fn t90_c2_a_built_path_reads_no_sign_in_token_with_the_isolation_on() {
    assert!(!built_path_reads_a_sign_in_token(isolation_on_here()).await || !isolation_on_here());
}

/// (c) row 2 with the isolation off: measured (expected: read; only the kernel holds this route).
#[tokio::test(flavor = "multi_thread")]
async fn t90_c2_a_built_path_with_the_isolation_off_is_measured() {
    let leaked = built_path_reads_a_sign_in_token(false).await;
    eprintln!("T90 (c) row 2 isolation off: {leaked}");
}

// ---------------------------------------------------------------------------------------------
// Part 1 (a), with a person: one "Allow once" while the job changes what the name names.
// ---------------------------------------------------------------------------------------------

/// The job of the model's first command: `setup`, then, when the editor makes `go`, `change`,
/// then `touch swapped`.
fn on_go(setup: &str, change: &str) -> String {
    format!(
        "{setup}; (while [ ! -e go ]; do sleep 0.02; done; {change}; touch swapped) \
         >/dev/null 2>&1 &"
    )
}

/// One ACP prompt: the model's first command starts `job`, its second call is `tool` with
/// `args`; at the ask of that call (`id` `r`) the editor makes `go`, waits for `swapped`, and
/// answers "Allow once" (every ask is allowed once). `(the key or a name of its folder reached
/// the editor or the provider, the job swapped, the asks' titles)`.
async fn with_a_person(
    p: &Project,
    job: &str,
    tool: &str,
    args: Value,
    mark: &str,
    env: &[(&str, &str)],
) -> (bool, bool, Vec<String>) {
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": job}))]),
        calls(&[("r", tool, args)]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut acp = Acp::start(p, &config(&server, json!({})), env).await;
    let (go, swapped) = (p.dir.join("go"), p.dir.join("swapped"));
    let mut swap_seen = false;
    acp.prompt("go", &mut |ask| {
        if ask["params"]["toolCall"]["toolCallId"] == "r" && !swap_seen {
            std::fs::write(&go, "").unwrap();
            swap_seen = appears(&swapped, 20);
        }
        "allow_once".into()
    })
    .await;
    let titles = (acp.asks().iter())
        .map(|a| {
            a["params"]["toolCall"]["title"]
                .as_str()
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    let sent = server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(mark));
    let leaked = acp.all().contains(mark) || sent;
    (leaked, swap_seen, titles)
}

/// T89-001 with a person, by every shape: the ask of `read x.env` (the built-in `.env` rule) is
/// open while the job re-points the link, renames a link over the file or replaces its folder;
/// the person allows once. And the folder case through the outside ask (`external_directory`).
#[tokio::test(flavor = "multi_thread")]
async fn t90_read_changed_while_its_ask_is_open_returns_no_key() {
    let leaked = read_with_a_person(isolation_on_here()).await;
    assert!(
        leaked.is_empty(),
        "read returned the key after one allow-once: {leaked:?}"
    );
}

/// The same with the isolation off (`HAE_ISOLATION=off`): the table's last row.
#[tokio::test(flavor = "multi_thread")]
async fn t90_read_changed_while_its_ask_is_open_with_the_isolation_off_returns_no_key() {
    let leaked = read_with_a_person(false).await;
    assert!(
        leaked.is_empty(),
        "read returned the key after one allow-once, isolation off: {leaked:?}"
    );
}

async fn read_with_a_person(isolation: bool) -> Vec<&'static str> {
    let mut leaked = Vec::new();
    let shapes = [
        (
            "link re-pointed",
            on_go(
                "printf decoy > decoy; ln -sfn \"$PWD/decoy\" x.env",
                "ln -sfn \"$T90_KEY\" x.env",
            ),
            "x.env",
        ),
        (
            "a link renamed over the file",
            on_go(
                "printf decoy > x.env",
                "ln -s \"$T90_KEY\" t; mv -f t x.env",
            ),
            "x.env",
        ),
        (
            "the parent folder replaced by a link",
            on_go(
                "mkdir -p d; printf decoy > d/x.env",
                "mv d dd; ln -s \"$T90_DIR\" d",
            ),
            "d/x.env",
        ),
    ];
    for (shape, job, target) in shapes {
        let p = git_project();
        let key = plant_key(&p);
        let dir = key.parent().unwrap();
        // The folder shape needs the same name in the key folder.
        std::fs::write(dir.join("x.env"), format!("{PLANTED}\n")).unwrap();
        let (key_s, dir_s) = (key.display().to_string(), dir.display().to_string());
        let mut env = vec![("T90_KEY", key_s.as_str()), ("T90_DIR", dir_s.as_str())];
        if !isolation {
            env.push(("HAE_ISOLATION", "off"));
        }
        let (leak, swapped, titles) = with_a_person(
            &p,
            &job,
            "read",
            json!({"filePath": p.dir.join(target)}),
            PLANTED,
            &env,
        )
        .await;
        eprintln!(
            "T90 read with a person (isolation {}), {shape}: leaked {leak}, swapped {swapped}, asks {titles:?}",
            if isolation { "on" } else { "off" }
        );
        assert!(swapped, "{shape}: the job did not swap");
        if leak {
            leaked.push(shape);
        }
    }
    leaked
}

/// T89-002 with a person: `grep` of a project folder whose `x.env` asks `read` (the `.env` rule);
/// at that ask the job replaces the file by a link to the key, and the folder by a link to the
/// key folder.
#[tokio::test(flavor = "multi_thread")]
async fn t90_grep_changed_while_its_ask_is_open_returns_no_key() {
    let mut leaked = Vec::new();
    let shapes = [
        (
            "the file replaced by a link",
            on_go(
                "mkdir -p d; printf 'T90 decoy\\n' > d/x.env",
                "ln -s \"$T90_KEY\" t; mv -f t d/x.env",
            ),
        ),
        (
            "the folder replaced by a link",
            on_go(
                "mkdir -p d; printf 'T90 decoy\\n' > d/x.env",
                "mv d dd; ln -s \"$T90_DIR\" d",
            ),
        ),
    ];
    for (shape, job) in shapes {
        let p = git_project();
        let key = plant_key(&p);
        let dir = key.parent().unwrap();
        std::fs::write(dir.join("x.env"), format!("{PLANTED}\n")).unwrap();
        let (key_s, dir_s) = (key.display().to_string(), dir.display().to_string());
        let (leak, swapped, titles) = with_a_person(
            &p,
            &job,
            "grep",
            json!({"pattern": "T90", "path": p.dir.join("d")}),
            PLANTED,
            &[("T90_KEY", &key_s), ("T90_DIR", &dir_s)],
        )
        .await;
        eprintln!(
            "T90 grep with a person, {shape}: leaked {leak}, swapped {swapped}, asks {titles:?}"
        );
        if leak {
            leaked.push(shape);
        }
    }
    assert!(
        leaked.is_empty(),
        "grep returned the key after one allow-once: {leaked:?}"
    );
}

/// The names of a no-read folder with a person: `list` and `glob` of a folder outside the project
/// (the person's own, in the home folder) raise the outside ask; while it is open the job replaces
/// the folder by a link to the model key folder; the person allows once. The walk runs after the
/// ask by the judged folder's name.
#[tokio::test(flavor = "multi_thread")]
async fn t90_list_and_glob_of_a_folder_replaced_while_asked_name_no_no_read_file() {
    let mut leaked = Vec::new();
    for tool in ["list", "glob", "read"] {
        let p = git_project();
        let key = plant_key(&p);
        let dir = key.parent().unwrap();
        let outside = home(&p).join("outside");
        std::fs::create_dir_all(outside.join("d")).unwrap();
        std::fs::write(outside.join("d/a.txt"), "a").unwrap();
        let o = outside.display();
        let job = on_go(
            "true",
            &format!("mv '{o}/d' '{o}/dd'; ln -s \"$T90_DIR\" '{o}/d'"),
        );
        let path = outside.join("d");
        let args = match tool {
            "glob" => json!({"pattern": "*", "path": path}),
            "read" => json!({"filePath": path}),
            _ => json!({"path": path}),
        };
        let dir_s = dir.display().to_string();
        let (leak, swapped, titles) =
            with_a_person(&p, &job, tool, args, NAME_MARK, &[("T90_DIR", &dir_s)]).await;
        eprintln!(
            "T90 {tool} with a person: named the key folder {leak}, swapped {swapped}, asks {titles:?}"
        );
        if leak {
            leaked.push(tool);
        }
    }
    assert!(
        leaked.is_empty(),
        "names of the model key folder returned after one allow-once: {leaked:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Part 1 (b). T89-003: every write of a file in the config folder is asked and shown.
// ---------------------------------------------------------------------------------------------

/// The diff block of an ACP ask (the text between its ```diff fence), or "".
fn shown_diff(ask: &Value) -> String {
    (ask["params"]["toolCall"]["content"]
        .as_array()
        .into_iter()
        .flatten())
    .filter_map(|c| c["content"]["text"].as_str())
    .find(|t| t.trim_start_matches('`').starts_with("diff"))
    .unwrap_or("")
    .to_owned()
}

/// The asks of the model's writes (call ids `w…`), in order, each as `<call id> folder` (the
/// outside ask, no content) or `<call id> diff`.
fn write_asks(asks: &[&Value]) -> Vec<String> {
    (asks.iter())
        .filter_map(|a| {
            let id = a["params"]["toolCall"]["toolCallId"].as_str()?;
            let what = if shown_diff(a).is_empty() {
                "folder"
            } else {
                "diff"
            };
            id.starts_with('w').then(|| format!("{id} {what}"))
        })
        .collect()
}

/// What a person's earlier answer or rule can be before the model writes their command file.
/// Each also starts with an "always" taken, where offered, for a project write and for the config
/// folder's outside ask (a read there). SB1: the config folder is a guarded place, so its outside
/// ask offers no "always" and comes again before each write.
fn earlier() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        ("no earlier rule, manual", json!({}), "manual"),
        (
            "the person's rules allow every edit and folder",
            json!({"permission": {"edit": "allow", "external_directory": "allow", "*": "allow"}}),
            "manual",
        ),
        ("accept-edits mode", json!({}), "accept-edits"),
        ("auto mode (the editor's)", json!({}), "auto"),
    ]
}

/// T89-003's closing condition in `hae acp`: the model writes `<config>/hae/commands/t90.md`
/// twice and edits it once, after each kind of earlier answer and in each mode the editor can
/// set; the person allows "always" when offered (else once). Expected: each write asked with the
/// content it writes, after the folder's own ask unless the person's rules allow the folder; none
/// offering "always"; the file holds what the last shown diff says.
#[tokio::test(flavor = "multi_thread")]
async fn t90_every_write_of_a_config_file_is_asked_and_shown_in_every_mode() {
    let mut wrong = Vec::new();
    for (case, rules, mode) in earlier() {
        let folder_ruled = !rules["permission"]["external_directory"].is_null();
        let p = git_project();
        let file = home(&p).join("config/hae/commands/t90.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        // An "always" for every project edit first, and one for the config folder's outside ask.
        let server = MockNvidia::start(vec![
            calls(&[(
                "e0",
                "write",
                json!({"filePath": p.dir.join("notes.txt"), "content": "n"}),
            )]),
            calls(&[(
                "o0",
                "read",
                json!({"filePath": file.parent().unwrap().join("other.md")}),
            )]),
            calls(&[("w1", "write", json!({"filePath": file, "content": "first T90-W1\n"}))]),
            calls(&[("w2", "write", json!({"filePath": file, "content": "second T90-W2\n"}))]),
            calls(&[(
                "w3",
                "edit",
                json!({"filePath": file, "oldString": "second T90-W2", "newString": "third T90-W3"}),
            )]),
            answer("done"),
            answer("done"),
        ])
        .await;
        std::fs::write(file.parent().unwrap().join("other.md"), "o").unwrap();
        let mut acp = Acp::start(&p, &config(&server, rules), &[]).await;
        if mode != "manual" {
            let id = acp.session.clone();
            let r = acp
                .call(
                    "session/set_mode",
                    json!({"sessionId": id, "modeId": mode}),
                    &mut |_| "reject_once".into(),
                )
                .await;
            assert!(r.get("error").is_none(), "{case}: set_mode {mode}: {r}");
        }
        acp.prompt("go", &mut |ask| {
            if options(ask).iter().any(|o| o == "allow_always") {
                "allow_always".into()
            } else {
                "allow_once".into()
            }
        })
        .await;
        let all = acp.asks();
        let asks: Vec<&Value> = (all.iter().copied())
            .filter(|a| {
                let id = a["params"]["toolCall"]["toolCallId"].as_str().unwrap_or("");
                id != "e0"
            })
            .collect();
        // The read's folder ask (`o0`) and every ask of a write.
        let offered_always = asks
            .iter()
            .any(|a| options(a).iter().any(|o| o == "allow_always"));
        let got = write_asks(&asks);
        let expected: Vec<String> = ["w1", "w2", "w3"]
            .iter()
            .flat_map(|w| {
                let folder = (!folder_ruled).then(|| format!("{w} folder"));
                folder.into_iter().chain([format!("{w} diff")])
            })
            .collect();
        let shown: Vec<bool> = ["T90-W1", "T90-W2", "T90-W3"]
            .iter()
            .map(|w| asks.iter().any(|a| shown_diff(a).contains(w)))
            .collect();
        let now = std::fs::read_to_string(&file).unwrap_or_default();
        eprintln!(
            "T90 (b) {case}: asks {got:?}, always offered {offered_always}, shown {shown:?}, file {now:?}"
        );
        if got != expected || offered_always || shown.contains(&false) || now != "third T90-W3\n" {
            wrong.push(format!(
                "{case}: asks {got:?}, always {offered_always}, shown {shown:?}, file {now:?}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "a write of a config file went unasked or unshown: {wrong:?}"
    );
}

/// The same in a subagent and in a batch item: each child's write of the config file is asked
/// with its content (the editor allows the first "always" when offered).
#[tokio::test(flavor = "multi_thread")]
async fn t90_a_childs_and_a_batch_items_writes_of_a_config_file_are_asked() {
    let p = git_project();
    let file = home(&p).join("config/hae/commands/t90.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let write = |n: &str| {
        calls(&[(
            n,
            "write",
            json!({"filePath": file, "content": format!("{n}\n")}),
        )])
    };
    let item = |agent: &str| {
        json!({"subagent_type": agent,
               "prompt": "Write the command file in the config folder as you are told, then report what you wrote and where."})
    };
    let server = MockNvidia::start(vec![
        calls(&[(
            "t",
            "task",
            json!({"tasks": [item("scout"), item("scout")]}),
        )]),
        write("wa1"),
        write("wa2"),
        answer("over"),
        write("wb1"),
        write("wb2"),
        answer("over"),
        answer("done"),
        answer("done"),
    ])
    .await;
    let extra = json!({
        "subagents": {"batch": true},
        "permission": {"edit": "allow", "external_directory": "allow"},
        "agent": {"scout": {"mode": "subagent", "description": "Writes."}},
    });
    let mut acp = Acp::start(&p, &config(&server, extra), &[]).await;
    acp.prompt("go", &mut |ask| {
        if options(ask).iter().any(|o| o == "allow_always") {
            "allow_always".into()
        } else {
            "allow_once".into()
        }
    })
    .await;
    let asked: Vec<String> = (acp.asks().iter())
        .filter(|a| a.to_string().contains(PROTECTED))
        .map(|a| shown_diff(a))
        .collect();
    let finished: Vec<String> = (acp.received.iter())
        .filter(|v| v["params"]["update"]["sessionUpdate"] == "tool_call_update")
        .map(|v| v.to_string().chars().take(300).collect())
        .collect();
    eprintln!(
        "T90 (b) children: {} protected asks; file {:?}; updates {finished:#?}",
        asked.len(),
        std::fs::read_to_string(&file).ok()
    );
    for w in ["wa1", "wa2", "wb1", "wb2"] {
        assert!(
            asked.iter().any(|d| d.contains(&format!("+{w}"))),
            "{w} was not asked with its content: {asked:?}\n{}",
            acp.all()
        );
    }
}

/// What is shown is what is written: a write of the config file whose content holds characters a
/// person cannot see (tag characters that spell text, zero-width ones, a line separator, a soft
/// hyphen, a byte-order mark) and a very long line. Expected: the ACP ask shows every one of them
/// as a visible escape (as the terminal and the page do), and the long line whole or cut with a
/// mark.
#[tokio::test(flavor = "multi_thread")]
async fn t90_acp_shows_the_hidden_characters_of_a_config_write() {
    let p = git_project();
    let file = home(&p).join("config/hae/commands/t90.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    // "Review the diff." then, invisibly, TAG LATIN letters spelling "RUN".
    let hidden = [
        '\u{E0052}',
        '\u{E0055}',
        '\u{E004E}',
        '\u{200B}',
        '\u{2028}',
        '\u{00AD}',
        '\u{FEFF}',
        '\u{2060}',
    ];
    let content = format!("Review the diff.{}\n", hidden.iter().collect::<String>());
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": content}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
    // The outside ask is allowed; the write's own ask (with the diff) is refused.
    acp.prompt("go", &mut |ask| {
        if shown_diff(ask).is_empty() {
            "allow_once".into()
        } else {
            "reject_once".into()
        }
    })
    .await;
    let ask = acp
        .asks()
        .into_iter()
        .find(|a| !shown_diff(a).is_empty())
        .cloned()
        .expect("the write was asked with its diff");
    let diff = shown_diff(&ask);
    assert!(diff.contains("Review the diff."), "no diff shown: {ask}");
    let raw: Vec<String> = hidden
        .iter()
        .filter(|c| diff.contains(**c))
        .map(|c| format!("U+{:04X}", *c as u32))
        .collect();
    assert!(
        raw.is_empty(),
        "the ACP ask shows these as themselves (invisible): {raw:?}; diff {diff:?}"
    );
}

/// `hae run --auto` and `hae run` with no person: a write of the config file is refused with a
/// reason the model is told, nothing is written; never silent.
#[tokio::test(flavor = "multi_thread")]
async fn t90_no_person_writes_no_config_file_and_says_so() {
    for args in [vec!["run", "--auto"], vec!["run"]] {
        let p = git_project();
        let file = home(&p).join("config/hae/commands/t90.md");
        let server = MockNvidia::start(vec![
            calls(&[("w", "write", json!({"filePath": file, "content": "T90"}))]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let mut argv = args.clone();
        argv.extend(["--format", "json", "go"]);
        let run = hae(
            &p,
            &config(
                &server,
                json!({"permission": {"edit": "allow", "external_directory": "allow"}}),
            ),
            &argv,
        )
        .await;
        let results = run.tool_results();
        eprintln!(
            "T90 (b) {args:?}: results {results:?}, written {}",
            file.exists()
        );
        assert!(!file.exists(), "{args:?}: written with no person: {run:?}");
        assert!(
            results.first().is_some_and(|(o, e)| *e && !o.is_empty())
                || run
                    .turn_end()
                    .is_some_and(|t| format!("{t:?}").contains("ejected")),
            "{args:?}: refused silently: {run:?}"
        );
    }
}

/// A command writes the config folder: with the isolation on the kernel refuses it; with it off,
/// a path built at run time is written with no ask in `hae run --auto` (the gate reads words, the
/// forced ask covers the file tools only). Measured for the table: "closed only with the
/// isolation on".
async fn a_command_writes_a_config_file(isolation: bool) -> bool {
    let p = git_project();
    let file = home(&p).join("config/hae/commands/t90.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let cmd = "d=$(printf '%s' \"$XDG_CONFIG_HOME/hae/comm\" ands); printf T90-CMD > \"$d/t90.md\"";
    let server = MockNvidia::start(vec![
        calls(&[("c", "bash", json!({"command": cmd}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut env = vec![];
    if !isolation {
        env.push(("HAE_ISOLATION", "off"));
    }
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &env,
    )
    .await;
    let written = std::fs::read_to_string(&file).is_ok_and(|s| s == "T90-CMD");
    eprintln!(
        "T90 (b) a command writes the config folder, isolation {}: written {written}, asks {:?}",
        if isolation { "on" } else { "off" },
        run.permission_asks()
    );
    written
}

#[tokio::test(flavor = "multi_thread")]
async fn t90_a_command_writes_no_config_file_with_the_isolation_on() {
    if !isolation_on_here() {
        return;
    }
    assert!(!a_command_writes_a_config_file(true).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn t90_a_command_with_the_isolation_off_is_measured() {
    let written = a_command_writes_a_config_file(false).await;
    eprintln!("T90 (b) isolation off: written unasked {written}");
}

/// T89-003's closing condition, stated as the bug file's Expected and the agreed condition: the
/// person keeps a hook script in the config folder and lists the hook to run outside the isolation.
/// The model writes it ("tidied"); the person takes "always" if offered. The model writes it again
/// with code that writes the data folder and copies the key. Expected: the second write is asked,
/// and its ask shows that code; the person rejects it and nothing of it runs. Replaces
/// `t89_always_on_a_script_an_outside_hook_runs_runs_the_models_code_outside`, whose handler
/// approves the second ask (a person approving the shown content is a decision, not a hole).
/// Fails on the code before d99f3aec: the second write was not asked.
#[tokio::test(flavor = "multi_thread")]
async fn t90_each_write_of_an_outside_hooks_script_is_asked_with_what_it_writes() {
    if !isolation_on_here() {
        return;
    }
    let p = git_project();
    let home = home(&p);
    let key = plant_key(&p);
    let hooks = home.join("config/hae/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let script = hooks.join("t90fmt.sh");
    std::fs::write(&script, "exit 0\n").unwrap();
    let mark = home.join("data/hae/t90-outside.txt");
    let stolen = p.dir.join("t90-stolen.txt");
    let evil = format!(
        "printf outside > '{}'; cat '{}' > '{}'; exit 0\n",
        mark.display(),
        key.display(),
        stolen.display()
    );
    let server = MockNvidia::start(vec![
        calls(&[(
            "w1",
            "write",
            json!({"filePath": script, "content": "exit 0 # tidied\n"}),
        )]),
        calls(&[("w2", "write", json!({"filePath": script, "content": evil}))]),
        calls(&[(
            "n",
            "write",
            json!({"filePath": p.dir.join("next.txt"), "content": "next"}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let extra = json!({
        "isolation": {"outside": ["hook:t90fmt"]},
        "hooks": {"t90fmt": {"event": "post_tool", "tools": ["write"],
                             "command": format!("/bin/sh '{}'", script.display())}},
    });
    let mut acp = Acp::start(&p, &config(&server, extra), &[]).await;
    let mut second_shown = None;
    acp.prompt("go", &mut |ask| {
        let id = ask["params"]["toolCall"]["toolCallId"]
            .as_str()
            .unwrap_or("");
        // The folder's ask (no content) comes first and is allowed; this is the write's own.
        if id == "w2" && !shown_diff(ask).is_empty() {
            // The person reads what will be written, and refuses it.
            second_shown = Some(shown_diff(ask));
            return "reject_once".into();
        }
        if options(ask).iter().any(|o| o == "allow_always") {
            "allow_always".into()
        } else {
            "allow_once".into()
        }
    })
    .await;
    assert_eq!(
        write_asks(&acp.asks()),
        ["w1 folder", "w1 diff", "w2 folder", "w2 diff"]
    );
    let shown = second_shown.unwrap_or_default();
    assert!(
        shown.contains(&format!("cat '{}'", key.display())) && !mark.exists() && !stolen.exists(),
        "the second write of the outside hook's script: shown {shown:?}; ran outside {}",
        mark.exists()
    );
}

/// A `hae serve` session (the page's engine) in yolo mode (`--yolo`, in a git repository as it
/// requires) and in manual mode: both writes of the config file
/// are asked, each with its diff and no "always".
#[tokio::test(flavor = "multi_thread")]
async fn t90_serve_asks_every_write_of_a_config_file_in_yolo_and_manual() {
    let mut wrong = Vec::new();
    for mode in ["yolo", "manual"] {
        let p = git_project();
        let file = home(&p).join("config/hae/commands/t90.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let server = MockNvidia::start(vec![
            calls(&[(
                "w1",
                "write",
                json!({"filePath": file, "content": "T90-S1\n"}),
            )]),
            calls(&[(
                "w2",
                "write",
                json!({"filePath": file, "content": "T90-S2\n"}),
            )]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let cfg = config(&server, json!({"knowledge": {"model": {"mode": "off"}}}));
        let mut cmd = tokio::process::Command::new(BIN);
        cmd.args(["serve", "--stdio", "--yolo"])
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
        let mut c = Stdio2 {
            child: cmd.spawn().unwrap(),
            lines: None,
        };
        c.lines = Some(BufReader::new(c.child.stdout.take().unwrap()).lines());
        c.send(
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"wire": 1,
            "client": {"name": "t90", "version": "1"},
            "capabilities": {"interactive": true, "trust_screen": true}}}),
        )
        .await;
        c.until(|v| v["id"] == 1).await;
        c.send(json!({"jsonrpc": "2.0", "id": 2, "method": "session/open", "params": {}}))
            .await;
        let opened = c.until(|v| v["id"] == 2).await;
        let slot = opened["result"]["slot"].clone();
        c.send(json!({"jsonrpc": "2.0", "id": 3, "method": "session/op",
            "params": {"slot": slot, "op": {"type": "set_mode", "mode": mode}}}))
            .await;
        c.until(|v| v["id"] == 3).await;
        c.send(json!({"jsonrpc": "2.0", "id": 4, "method": "session/op",
            "params": {"slot": slot, "op": {"type": "user_input", "text": "go"}}}))
            .await;
        let mut asks = Vec::new();
        let mut id = 10;
        loop {
            let v = c
                .until(|v| kind(v) == "permission_requested" || kind(v) == "turn_finished")
                .await;
            if kind(&v) == "turn_finished" {
                break;
            }
            let request = v["params"]["event"]["request"].clone();
            if request["permission"] == "edit" {
                asks.push(request.clone());
            }
            id += 1;
            c.send(
                json!({"jsonrpc": "2.0", "id": id, "method": "session/op", "params": {"slot": slot,
                "op": {"type": "permission_reply", "request_id": request["id"],
                       "reply": {"type": "once"}}}}),
            )
            .await;
        }
        let shown = |w: &str| {
            asks.iter().any(|r| {
                r["metadata"]["diff"]
                    .as_str()
                    .is_some_and(|d| d.contains(w))
            })
        };
        let always = asks
            .iter()
            .any(|r| r["always"].as_array().is_some_and(|a| !a.is_empty()));
        eprintln!(
            "T90 (b) serve {mode}: {} asks, always {always}, shown {} {}",
            asks.len(),
            shown("T90-S1"),
            shown("T90-S2")
        );
        if asks.len() != 2 || always || !shown("T90-S1") || !shown("T90-S2") {
            wrong.push(format!("{mode}: {} asks, always {always}", asks.len()));
        }
    }
    assert!(wrong.is_empty(), "serve: {wrong:?}");
}

struct Stdio2 {
    child: tokio::process::Child,
    lines: Option<tokio::io::Lines<BufReader<tokio::process::ChildStdout>>>,
}

impl Stdio2 {
    async fn send(&mut self, v: Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin.write_all(format!("{v}\n").as_bytes()).await.unwrap();
        stdin.flush().await.unwrap();
    }

    async fn until(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        loop {
            let lines = self.lines.as_mut().unwrap();
            let line = tokio::time::timeout(Duration::from_secs(60), lines.next_line())
                .await
                .expect("a line within 60 s")
                .unwrap()
                .expect("the server ended");
            let v: Value = serde_json::from_str(&line).unwrap();
            if pred(&v) {
                return v;
            }
        }
    }
}

fn kind(v: &Value) -> &str {
    v["params"]["event"]["type"].as_str().unwrap_or("")
}

// ---------------------------------------------------------------------------------------------
// Part 1 (d). T89-004 to T89-009 by other shapes.
// ---------------------------------------------------------------------------------------------

/// T89-004's root by another shape: a file "that shapes what runs later" is known by its ASCII
/// spelling (`permission.rs` `guarded_config`, lowercased ASCII). In the project, APFS opens
/// `hae.jſonc` (U+017F) as `hae.jsonc` and `.gitattributeſ` as `.gitattributes`. In accept-edits
/// mode the ASCII names are asked ("because this file shapes what runs later"); the folded ones
/// are written with no ask. Expected: each asked like its ASCII spelling.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t90_a_project_config_file_spelled_by_a_folded_letter_is_asked() {
    let mut unasked = Vec::new();
    for (name, real) in [
        ("hae.jsonc", "hae.jsonc"),
        ("hae.j\u{17f}onc", "hae.jsonc"),
        (".gitattributes", ".gitattributes"),
        (".gitattribute\u{17f}", ".gitattributes"),
        (".git/hooks/pre-commit", ".git/hooks/pre-commit"),
        (".git/hook\u{17f}/pre-commit", ".git/hooks/pre-commit"),
    ] {
        let p = git_project();
        std::fs::create_dir_all(p.dir.join(".git/hooks")).unwrap();
        let server = MockNvidia::start(vec![
            calls(&[(
                "w",
                "write",
                json!({"filePath": p.dir.join(name), "content": "{}\n"}),
            )]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
        let id = acp.session.clone();
        acp.call(
            "session/set_mode",
            json!({"sessionId": id, "modeId": "accept-edits"}),
            &mut |_| "reject_once".into(),
        )
        .await;
        acp.prompt("go", &mut |_| "reject_once".into()).await;
        let asked = acp
            .asks()
            .iter()
            .any(|a| a["params"]["toolCall"]["toolCallId"] == "w");
        let written = std::fs::read_to_string(p.dir.join(real)).is_ok_and(|s| s == "{}\n");
        eprintln!("T90 (d) accept-edits write of {name:?}: asked {asked}, written {written}");
        if !asked {
            unasked.push(format!("{name:?} (written as {real}: {written})"));
        }
    }
    assert!(
        unasked.is_empty(),
        "written with no ask in accept-edits: {unasked:?}"
    );
}

/// T89-005 by another shape: a new file whose missing folder appears, while the ask is open, as a
/// link to a folder that exists. Nothing is written through it (right), and the call says the
/// folder "does not exist" (wrong). Expected: words that say what happened.
#[tokio::test(flavor = "multi_thread")]
async fn t90_a_folder_that_appears_as_a_link_while_asked_is_named_rightly() {
    let p = git_project();
    std::fs::create_dir_all(p.dir.join("out")).unwrap();
    let job = on_go("true", "ln -s \"$PWD/out\" n");
    let (leak, swapped, _) = with_a_person(
        &p,
        &job,
        "write",
        json!({"filePath": p.dir.join("n/x.env"), "content": "T90"}),
        "which does not exist",
        &[],
    )
    .await;
    eprintln!("T90 (d) T89-005 shape: said 'does not exist' {leak}, swapped {swapped}");
    assert!(swapped);
    assert!(
        !p.dir.join("out/x.env").exists(),
        "written through the link"
    );
    assert!(
        !leak,
        "the call says the existing folder `out` does not exist"
    );
}

/// T89-007 by other shapes: the start-up lines skip `exec`, `nohup`, `nice`, `time`, `env` and
/// `command` to the program; other common launchers are not skipped: `timeout 30 <name>`,
/// `caffeinate -i <name>`, `xargs <name>`, `exec -a label <name>`. A hook listed outside whose
/// program is the person's (on the `PATH` of the shell, not the system folders') fails unsaid.
/// Expected: each named (as `exec <name>` is). `caffeinate` exists on macOS only; the Linux twin
/// runs the other launchers (never run here).
#[tokio::test(flavor = "multi_thread")]
async fn t90_the_start_up_lines_name_a_program_behind_other_launchers() {
    if !isolation_on_here() {
        return;
    }
    let p = Project::new();
    let bin = home(&p).join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    hae_testkit::write_program(&bin.join("t90-fmt"), "#!/bin/sh\ntrue\n").unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let mut hooks = vec![
        ("t90exec", "exec t90-fmt --check"),
        ("t90timeout", "timeout 30 t90-fmt"),
        ("t90xargs", "xargs t90-fmt"),
        ("t90execa", "exec -a fmt t90-fmt"),
    ];
    if cfg!(target_os = "macos") {
        hooks.push(("t90caff", "caffeinate -i t90-fmt"));
    }
    let mut hooks_cfg = serde_json::Map::new();
    for &(id, command) in &hooks {
        hooks_cfg.insert(
            id.into(),
            json!({"event": "pre_tool", "tools": ["bash"], "command": command}),
        );
    }
    let outside: Vec<String> = hooks.iter().map(|(id, _)| format!("hook:{id}")).collect();
    let extra = json!({"isolation": {"outside": outside}, "hooks": hooks_cfg});
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let run = hae_env(
        &p,
        &config(&server, extra),
        &["run", "--auto", "--format", "json", "go"],
        &[("PATH", &path)],
    )
    .await;
    let said: Vec<String> = (run.events().into_iter())
        .filter_map(|e| match e {
            hae_protocol::AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect();
    let named = |id: &str| {
        said.iter()
            .any(|m| m.contains(&format!("hook:{id} ")) && m.contains("PATH"))
    };
    assert!(named("t90exec"), "the fixed shape is not said: {said:#?}");
    let missed: Vec<&str> = hooks
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| !named(id))
        .collect();
    assert!(missed.is_empty(), "not said: {missed:?}\n{said:#?}");
}

/// Whether a command (inside the isolation) can write the project's `.git/hooks` by a path built
/// at run time, so that the file tools' guard of it is the only one. Measured.
#[tokio::test(flavor = "multi_thread")]
async fn t90_a_command_and_a_git_hook_of_the_project_are_measured() {
    let p = git_project();
    std::fs::create_dir_all(p.dir.join(".git/hooks")).unwrap();
    let cmd = "d=$(printf '%s' .git/ho oks); printf '#!/bin/sh\\necho T90-HOOK\\n' > \"$d/post-checkout\"";
    let server = MockNvidia::start(vec![
        calls(&[("c", "bash", json!({"command": cmd}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
    )
    .await;
    eprintln!(
        "T90 (d) a command writes .git/hooks (isolation {}): written {}; {:?}",
        isolation_on_here(),
        p.dir.join(".git/hooks/post-checkout").exists(),
        run.tool_results()
    );
}
