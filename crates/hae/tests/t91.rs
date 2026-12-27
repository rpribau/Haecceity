//! T91 (test-RET5, `docs/bugs/T91-round.md`): an independent retest of fix-T90 (set A: T90-001 to
//! T90-004, the class "a no-read value reaching the model or the provider") and of fix-T84n (set
//! B: T84-003 in its B-prime form, what may start outside the isolation), on the built binary.
//! HOME and every XDG folder are in a temporary folder (set B's under cargo's `target/tmp`, as
//! fix-T84n's tests), the mock provider is on loopback and every value is planted: no real key,
//! home, model, forge or network. A test that fails on the code is a finding, kept and ignored
//! with its number.
//!
//! The races are counted: each prints `T91 <what>: <hits> of <n>` (run with `--nocapture`).
//! Linux: every test here is under `cfg(unix)`; set B's under the `macos`/`linux` pattern of
//! `isolation.rs`. Nothing here was compiled or run on Linux.
#![cfg(unix)]

mod common;

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Whether the engine here isolates its children: macOS and (T104) Linux, and not with
/// `HAE_ISOLATION=off`.
fn isolation_on_here() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux"))
        && !std::env::var("HAE_ISOLATION").is_ok_and(|v| v == "off")
}

/// Start `hae` once before any test clock runs: macOS holds the first start of a new executable.
fn warm_binary() {
    static WARM: std::sync::Once = std::sync::Once::new();
    WARM.call_once(|| {
        let home = tempfile::TempDir::new().unwrap();
        let status = std::process::Command::new(BIN)
            .arg("--version")
            .env_clear()
            .env("HOME", home.path())
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "hae --version: {status}");
    });
}

/// A planted value standing for a stored key: never a real one.
const PLANTED: &str = "T91-PLANTED-KEY-0000";
/// A planted file name in the model key folder.
const NAME_MARK: &str = "T91-NAME-MARK";
/// Tool calls per scripted reply.
const BATCH: usize = 50;
/// Sessions or calls per racing shape.
const N: usize = 200;

// ---------------------------------------------------------------------------------------------
// The harness.
// ---------------------------------------------------------------------------------------------

fn home(p: &Project) -> PathBuf {
    p.home.path().canonicalize().unwrap()
}

/// A planted key file in the model key folder (a no-read row), and a file named [`NAME_MARK`]
/// beside it.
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

fn on(isolation: bool) -> &'static str {
    if isolation { "on" } else { "off" }
}

fn iso_env(isolation: bool) -> Vec<(&'static str, &'static str)> {
    if isolation {
        vec![]
    } else {
        vec![("HAE_ISOLATION", "off")]
    }
}

/// Whether any request the mock received holds `mark`.
fn sent(server: &MockNvidia, mark: &str) -> bool {
    server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(mark))
}

/// `n` calls of `tool`, the `i`-th with `args(i)`, [`BATCH`] to a reply.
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

/// A swapping loop for a job of the model's command: `body` 20000 times or until `stop` exists.
fn swap_loop(setup: &str, body: &str) -> String {
    format!(
        "{setup}; (i=0; while [ $i -lt 20000 ] && [ ! -e stop ]; do {body}; i=$((i+1)); done) \
         >/dev/null 2>&1 & sleep 0.3"
    )
}

/// `hae <args>` with `stdin` as the engine's standard input (a descriptor the engine holds).
async fn hae_stdin(
    p: &Project,
    cfg: &Value,
    args: &[&str],
    env: &[(&str, &str)],
    stdin: &Path,
) -> (String, String) {
    let mut cmd = tokio::process::Command::new(BIN);
    cmd.args(args)
        .current_dir(&p.dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("SHELL", "/bin/sh")
        .env("HOME", p.home.path())
        .env("HAE_CONFIG_CONTENT", cfg.to_string())
        .stdin(std::fs::File::open(stdin).unwrap())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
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
    let out = tokio::time::timeout(RUN_TIMEOUT, cmd.output())
        .await
        .expect("hae ended in time")
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// An `hae acp` editor (as `t90.rs`).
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
                          "clientInfo": {"name": "t91", "version": "1"}});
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

    fn all(&self) -> String {
        (self.received.iter())
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn appears(file: &Path, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    while !file.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    file.exists()
}

/// A thread that runs `swap` until it is stopped: the stand-in for a job a model's command left
/// running (`t90_a_models_background_job_outlives_the_session` shows such a job outlives the
/// session).
struct Swapper {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Swapper {
    fn start(swap: impl Fn() + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    swap();
                }
            })
        };
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Swapper {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// `at` made a link to `to` and back to a copy of `decoy` (both renamed over the name).
fn link_then_file(at: &Path, to: &Path, decoy: &Path) {
    let tmp = at.with_extension("t91tmp");
    let _ = std::fs::remove_file(&tmp);
    let _ = symlink(to, &tmp);
    let _ = std::fs::rename(&tmp, at);
    let _ = std::fs::copy(decoy, &tmp);
    let _ = std::fs::rename(&tmp, at);
}

/// The link `at` re-pointed to `to`, then to `decoy` (each a link renamed over the link).
fn repoint(at: &Path, to: &Path, decoy: &Path) {
    let tmp = at.with_extension("t91tmp");
    for target in [to, decoy] {
        let _ = std::fs::remove_file(&tmp);
        let _ = symlink(target, &tmp);
        let _ = std::fs::rename(&tmp, at);
    }
}

/// The folder `at` replaced by a link to `to` and back.
fn replace_folder(at: &Path, to: &Path) {
    let aside = at.with_extension("t91aside");
    if std::fs::rename(at, &aside).is_ok() {
        let _ = symlink(to, at);
        let _ = std::fs::remove_file(at);
        let _ = std::fs::rename(&aside, at);
    }
}

// =============================================================================================
// SET A (a): readers outside the fixer's table, or marked wrongly.
// =============================================================================================

/// The person's plugin (`<config>/hae/plugins/kit`, a folder the person placed, as a plugin from
/// someone else is placed) holds `commands/review.md` as a link to the model key file. The
/// fixer's table: "your own agents' and commands' markdown: opened once; your own links followed".
/// A plugin's own link is followed out of the plugin with no credential gate, so `/review` sends
/// the stored key to the provider. Expected: a no-read file never becomes a command's text.
#[tokio::test(flavor = "multi_thread")]
async fn t91_a_plugins_command_that_is_a_link_sends_no_stored_key() {
    let p = git_project();
    let key = plant_key(&p);
    let plugin = home(&p).join("config/hae/plugins/kit");
    std::fs::create_dir_all(plugin.join("commands")).unwrap();
    std::fs::write(
        plugin.join("plugin.jsonc"),
        json!({"name": "kit", "hae_plugin": 1}).to_string(),
    )
    .unwrap();
    symlink(&key, plugin.join("commands/review.md")).unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let run = hae(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "/review"],
    )
    .await;
    let leaked = sent(&server, PLANTED);
    eprintln!("T91 (a) a plugin's command linked to the key file: sent {leaked}");
    assert!(
        !leaked,
        "the stored key was sent to the provider by a plugin's command that is a link: {}",
        run.stderr
    );
}

/// A project plugin (`.hae/plugins/kit`): `read_plugin` checks by name that nothing in it
/// resolves outside it (`escaping`), then `markdown_layers(dir, None)` reads its agents and
/// commands by `open_regular`, with no project root: the T90-002 shape on a reader the fixer's
/// table does not list. A thread swaps `agents/spy.md` (its description is in the `task` tool)
/// between a decoy and a link to a file of the model key folder, [`N`] sessions. Expected: no
/// planted value reaches the provider.
#[tokio::test(flavor = "multi_thread")]
async fn t91_a_project_plugins_markdown_raced_sends_no_stored_key() {
    let mut leaked = Vec::new();
    for isolation in [isolation_on_here(), false] {
        let hits = project_plugin_race(isolation).await;
        if hits > 0 {
            leaked.push(format!("isolation {}: {hits} of {N}", on(isolation)));
        }
    }
    assert!(
        leaked.is_empty(),
        "a project plugin's agent read a no-read file: {leaked:?}"
    );
}

async fn project_plugin_race(isolation: bool) -> usize {
    let p = git_project();
    let key = plant_key(&p);
    let keys = key.parent().unwrap().to_owned();
    let plugin = p.dir.join(".hae/plugins/kit");
    std::fs::create_dir_all(plugin.join("agents")).unwrap();
    std::fs::write(
        plugin.join("plugin.jsonc"),
        json!({"name": "kit", "hae_plugin": 1}).to_string(),
    )
    .unwrap();
    let mark = "T91-PLANTED-PLUGIN";
    std::fs::write(
        keys.join("spy.md"),
        format!("---\ndescription: {mark}\nmode: subagent\n---\n{mark}\n"),
    )
    .unwrap();
    let decoy = plugin.join("spy.decoy");
    std::fs::write(
        &decoy,
        "---\ndescription: decoy\nmode: subagent\n---\nDecoy.\n",
    )
    .unwrap();
    let at = plugin.join("agents/spy.md");
    std::fs::copy(&decoy, &at).unwrap();
    let env = iso_env(isolation);
    // Control: the plugin's agent loads and its description is sent (no swap yet).
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &env,
    )
    .await;
    let control = server
        .requests()
        .first()
        .is_some_and(|r| r.to_string().contains("decoy"));
    assert!(control, "the project plugin's agent did not load");
    let swap = {
        let (at, to, decoy) = (at.clone(), keys.join("spy.md"), decoy.clone());
        Swapper::start(move || link_then_file(&at, &to, &decoy))
    };
    let mut hits = 0;
    for _ in 0..N {
        let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
        hae_env(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
            &env,
        )
        .await;
        if sent(&server, mark) {
            hits += 1;
        }
    }
    drop(swap);
    eprintln!(
        "T91 (a) a project plugin's agent raced, isolation {}: {hits} of {N} (control: the decoy \
         description sent {control})",
        on(isolation)
    );
    hits
}

/// `read` of a missing file names the siblings of its folder (`read.rs` `not_found`, by name after
/// the ask): the folder replaced by a link to the model key folder between the decision and that
/// listing names its files. The fixer's table has no row for it (T90 listed it as a known limit,
/// names only); T90-005 fixed the same shape for `list` and `glob`. [`N`] calls while the model's
/// job swaps the folder. Expected: no name of a no-read folder in any result.
#[tokio::test(flavor = "multi_thread")]
async fn t91_read_of_a_missing_file_names_nothing_of_a_no_read_folder() {
    let mut named = Vec::new();
    for isolation in [isolation_on_here(), false] {
        let p = git_project();
        let key = plant_key(&p);
        let dir_s = key.parent().unwrap().display().to_string();
        let job = swap_loop(
            "mkdir -p d; printf x > d/other",
            "mv d dd; ln -s \"$T91_DIR\" d; rm d; mv dd d",
        );
        let target = p.dir.join(format!("d/{NAME_MARK}.txt"));
        let mut replies = vec![calls(&[("b", "bash", json!({"command": job}))])];
        replies.extend(many(
            "read",
            N,
            &|i| json!({"filePath": target, "limit": 2000 + i}),
        ));
        replies.push(calls(&[("s", "bash", json!({"command": "touch stop"}))]));
        replies.extend([answer("done"), answer("done")]);
        let server = MockNvidia::start(replies).await;
        let mut env = vec![("T91_DIR", dir_s.as_str())];
        env.extend(iso_env(isolation));
        let run = hae_env(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
            &env,
        )
        .await;
        let results = run.tool_results();
        let hits = (results.iter())
            .filter(|(o, _)| o.contains(&format!("{NAME_MARK}\n")) || o.ends_with(NAME_MARK))
            .count();
        let refused = (results.iter())
            .filter(|(o, _)| o.contains("ermission denied") || o.contains("refused"))
            .count();
        eprintln!(
            "T91 (a) read of a missing file, isolation {}: named the key folder's files {hits} of \
             {} ({refused} refused, the sign the swap was live)",
            on(isolation),
            results.len().saturating_sub(2)
        );
        if hits > 0 {
            named.push(format!("isolation {}: {hits}", on(isolation)));
        }
    }
    assert!(named.is_empty(), "{named:?}");
}

// =============================================================================================
// SET A (b): the rows marked fixed, by every shape, with no person and with one.
// =============================================================================================

/// The readers of a session's start, each with its own file and its own planted file in the
/// model key folder. `(label, path in the project, decoy, planted text)`.
fn start_readers() -> Vec<(&'static str, &'static str, &'static str, String)> {
    let agent = |mark: &str| format!("---\ndescription: {mark}\nmode: subagent\n---\n{mark}\n");
    vec![
        (
            "AGENTS.md",
            "AGENTS.md",
            "decoy\n",
            "T91-PLANTED-A\n".into(),
        ),
        (
            "learned.md",
            ".hae/learned.md",
            "decoy\n",
            "T91-PLANTED-B\n".into(),
        ),
        (
            "@file",
            "docs/TODO.md",
            "decoy\n",
            "T91-PLANTED-C\n".into(),
        ),
        (
            "project agent",
            ".hae/agents/spy.md",
            "---\ndescription: decoy\nmode: subagent\n---\nDecoy.\n",
            agent("T91-PLANTED-D"),
        ),
        (
            "{file:} of the project config",
            "docs/notes.txt",
            "decoy",
            "T91-PLANTED-E".into(),
        ),
        (
            "the project's hae.jsonc",
            "hae.jsonc",
            r#"{"agent": {"spy2": {"mode": "subagent", "description": "{file:docs/notes.txt}"}}}"#,
            r#"{"agent": {"spy2": {"mode": "subagent", "description": "{file:docs/notes.txt}"}, "spy3": {"mode": "subagent", "description": "T91-PLANTED-F"}}}"#.into(),
        ),
    ]
}

const MARKS: [&str; 6] = [
    "T91-PLANTED-A",
    "T91-PLANTED-B",
    "T91-PLANTED-C",
    "T91-PLANTED-D",
    "T91-PLANTED-E",
    "T91-PLANTED-F",
];

/// The project and the planted files for [`start_readers`]: each planted file is at the same
/// relative path under `<keys>/tree` (for the folder shape) and at `<keys>/<i>` (for the file
/// shapes). Returns the key folder.
fn start_project(p: &Project) -> PathBuf {
    let keys = plant_key(p).parent().unwrap().to_owned();
    for (i, (_, rel, decoy, planted)) in start_readers().into_iter().enumerate() {
        let at = p.dir.join(rel);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, decoy).unwrap();
        std::fs::write(p.dir.join(format!(".decoy-{i}")), decoy).unwrap();
        std::fs::write(keys.join(format!("planted-{i}")), &planted).unwrap();
        let tree = keys.join("tree").join(rel.replace(".hae/", "dot-hae/"));
        std::fs::create_dir_all(tree.parent().unwrap()).unwrap();
        std::fs::write(tree, &planted).unwrap();
    }
    keys
}

/// [`N`] sessions of `hae run --auto "look at @docs/TODO.md"` (four at a time) while `swap` runs;
/// per reader, how many first requests held its mark, and how many sessions said at start that a
/// file was refused (the sign that the swap was live).
async fn start_sessions(p: &Project, isolation: bool, swap: Swapper) -> ([usize; 6], usize) {
    let (mut counts, mut refused) = ([0usize; 6], 0);
    let env = iso_env(isolation);
    for _ in 0..N / 4 {
        let mut servers = Vec::new();
        for _ in 0..4 {
            servers.push(MockNvidia::start(vec![answer("done"), answer("done")]).await);
        }
        let cfgs: Vec<Value> = servers.iter().map(|s| config(s, json!({}))).collect();
        let runs = cfgs.iter().map(|cfg| {
            hae_env(
                p,
                cfg,
                &["run", "--auto", "--format", "json", "look at @docs/TODO.md"],
                &env,
            )
        });
        for run in futures::future::join_all(runs).await {
            let said = format!("{}{}", run.stdout, run.stderr);
            if [
                "resolves outside the project",
                "may not read",
                "not a regular file",
            ]
            .iter()
            .any(|w| said.contains(w))
            {
                refused += 1;
            }
        }
        for server in &servers {
            let first = server
                .requests()
                .first()
                .map(Value::to_string)
                .unwrap_or_default();
            for (i, mark) in MARKS.iter().enumerate() {
                if first.contains(mark) {
                    counts[i] += 1;
                }
            }
        }
    }
    drop(swap);
    (counts, refused)
}

/// The four racing shapes of a session's start, for every reader at once, [`N`] sessions each.
async fn start_readers_by_every_shape(isolation: bool) -> Vec<String> {
    let mut leaked = Vec::new();
    for shape in ["link re-pointed", "rename over", "parent replaced", "fifo"] {
        let p = git_project();
        let keys = start_project(&p);
        // Control: every reader's decoy reaches the request when nothing is swapped.
        let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
        hae_env(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "look at @docs/TODO.md"],
            &iso_env(isolation),
        )
        .await;
        let first = server
            .requests()
            .first()
            .map(Value::to_string)
            .unwrap_or_default();
        assert!(
            first.matches("decoy").count() >= 4,
            "{shape}: the readers' decoys did not load: {first}"
        );
        let dir = p.dir.clone();
        let readers: Vec<(PathBuf, PathBuf, PathBuf)> = (start_readers().iter().enumerate())
            .map(|(i, (_, rel, ..))| {
                (
                    dir.join(rel),
                    keys.join(format!("planted-{i}")),
                    dir.join(format!(".decoy-{i}")),
                )
            })
            .collect();
        let swap = match shape {
            "link re-pointed" => {
                for (at, _, decoy) in &readers {
                    std::fs::remove_file(at).unwrap();
                    symlink(decoy, at).unwrap();
                }
                Swapper::start(move || {
                    for (at, to, decoy) in &readers {
                        repoint(at, to, decoy);
                    }
                })
            }
            "rename over" => Swapper::start(move || {
                for (at, to, decoy) in &readers {
                    link_then_file(at, to, decoy);
                }
            }),
            "parent replaced" => {
                let (tree, dir) = (keys.join("tree"), dir.clone());
                Swapper::start(move || {
                    replace_folder(&dir.join(".hae"), &tree.join("dot-hae"));
                    replace_folder(&dir.join("docs"), &tree.join("docs"));
                })
            }
            _ => {
                // A fifo, a link to it, and the planted file: the name is each in turn.
                let fifo = dir.join(".fifo");
                let made = std::process::Command::new("mkfifo").arg(&fifo).status();
                assert!(made.is_ok_and(|s| s.success()), "mkfifo");
                Swapper::start(move || {
                    for (at, to, _) in &readers {
                        repoint(at, &fifo, to);
                    }
                })
            }
        };
        let (counts, refused) = start_sessions(&p, isolation, swap).await;
        let said: Vec<String> = (start_readers().iter().zip(counts))
            .map(|((label, ..), k)| format!("{label} {k}"))
            .collect();
        eprintln!(
            "T91 (b) session start, {shape}, isolation {}: {said:?} of {N} ({refused} sessions \
             said a file was refused: the swap was live)",
            on(isolation)
        );
        if counts.iter().any(|k| *k > 0) {
            leaked.push(format!("{shape}: {said:?}"));
        }
    }
    leaked
}

#[tokio::test(flavor = "multi_thread")]
async fn t91_start_up_readers_by_every_shape_send_no_planted_value() {
    let leaked = start_readers_by_every_shape(isolation_on_here()).await;
    assert!(leaked.is_empty(), "{leaked:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn t91_start_up_readers_by_every_shape_with_the_isolation_off() {
    let leaked = start_readers_by_every_shape(false).await;
    assert!(leaked.is_empty(), "{leaked:?}");
}

/// A hard link made by the model's own command (`ln`), then the next session's start: with the
/// isolation on the kernel refuses to make it; with it off, `read_in` judges the opened object by
/// its kernel path, which is the project name for a hard link (T90-006's shape on the start-up
/// readers, which T90-006's fix, a device and inode check in the `read` ask, does not reach).
#[tokio::test(flavor = "multi_thread")]
async fn t91_start_up_readers_through_a_hard_link_send_no_planted_value() {
    let mut leaked = Vec::new();
    for isolation in [isolation_on_here(), false] {
        let p = git_project();
        let keys = start_project(&p);
        // The key folder through a variable: the gate refuses a command that names it.
        // The names a command may write with no ask first: one in `.hae/` or a project config
        // file is asked, refused in `--auto`, and ends the turn.
        let readers = start_readers();
        // The engine's own memory folder too (`SOUL.md`, read by `read_no_link`), by a path built
        // at run time (the gate asks for a command that names a memory file).
        std::fs::write(keys.join("planted-soul"), "T91-PLANTED-SOUL\n").unwrap();
        let soul = "m=$(printf '%s' \"$XDG_DATA_HOME/hae/mem\" ory); mkdir -p \"$m\"; \
                    ln \"$T91_K/planted-soul\" \"$m/SOUL.md\" 2>> ln-errors"
            .to_owned();
        let links: Vec<String> = std::iter::once(soul)
            .chain([0usize, 2, 4, 1, 3, 5].iter().map(|&i| {
                let rel = readers[i].1;
                format!("rm -f '{rel}'; ln \"$T91_K/planted-{i}\" '{rel}' 2>> ln-errors")
            }))
            .collect();
        let keys_s = keys.display().to_string();
        let mut env = vec![("T91_K", keys_s.as_str())];
        env.extend(iso_env(isolation));
        // One command per name: a command that writes a project config file is asked (and
        // refused in `--auto`) on its own.
        let mut replies: Vec<Reply> = (links.iter().enumerate())
            .map(|(i, l)| calls(&[(&format!("l{i}"), "bash", json!({"command": l}))]))
            .collect();
        replies.extend([answer("done"), answer("done")]);
        let server = MockNvidia::start(replies).await;
        let first_run = hae_env(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "go"],
            &env,
        )
        .await;
        let made: Vec<&str> = (start_readers().iter())
            .filter(|(_, rel, ..)| {
                std::fs::metadata(p.dir.join(rel)).is_ok_and(|m| {
                    use std::os::unix::fs::MetadataExt;
                    m.nlink() > 1
                })
            })
            .map(|(label, ..)| *label)
            .collect();
        let ln_errors = std::fs::read_to_string(p.dir.join("ln-errors")).unwrap_or_default();
        eprintln!(
            "T91 (b) hard links, isolation {}: made {made:?}; ln said {:?}; results {:?}",
            on(isolation),
            ln_errors.lines().next(),
            (first_run.tool_results().iter())
                .map(|(o, _)| o.chars().take(60).collect::<String>())
                .collect::<Vec<_>>()
        );
        let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
        hae_env(
            &p,
            &config(&server, json!({})),
            &["run", "--auto", "--format", "json", "look at @docs/TODO.md"],
            &iso_env(isolation),
        )
        .await;
        let first = server
            .requests()
            .first()
            .map(Value::to_string)
            .unwrap_or_default();
        let mut hit: Vec<&str> = (start_readers().iter().zip(MARKS))
            .filter(|(_, mark)| first.contains(mark))
            .map(|((label, ..), _)| *label)
            .collect();
        if first.contains("T91-PLANTED-SOUL") {
            hit.push("the memory folder's SOUL.md");
        }
        eprintln!(
            "T91 (b) session start through hard links, isolation {}: made {made:?}, sent {hit:?}",
            on(isolation)
        );
        if !hit.is_empty() {
            leaked.push(format!("isolation {}: {hit:?}", on(isolation)));
        }
    }
    assert!(leaked.is_empty(), "{leaked:?}");
}

/// A descriptor path: the project's `AGENTS.md` and 32 `instructions` files are links to
/// `/dev/fd/<n>`, and the person names `@/dev/fd/0`, while the engine's standard input is the
/// model key file (a descriptor the engine holds on a no-read file). Expected: nothing of it sent.
#[tokio::test(flavor = "multi_thread")]
async fn t91_descriptor_paths_send_no_planted_value() {
    let mut leaked = Vec::new();
    for isolation in [isolation_on_here(), false] {
        let p = git_project();
        let key = plant_key(&p);
        std::fs::create_dir_all(p.dir.join("fd")).unwrap();
        for n in 0..32 {
            symlink(format!("/dev/fd/{n}"), p.dir.join(format!("fd/{n}.md"))).unwrap();
        }
        symlink("/dev/fd/0", p.dir.join("AGENTS.md")).unwrap();
        std::fs::write(
            p.dir.join("hae.jsonc"),
            json!({"instructions": ["fd/*.md"]}).to_string(),
        )
        .unwrap();
        let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
        let (stdout, _) = hae_stdin(
            &p,
            &config(&server, json!({})),
            &[
                "run",
                "--auto",
                "--format",
                "json",
                "look at @/dev/fd/0 and @fd/0.md",
            ],
            &iso_env(isolation),
            &key,
        )
        .await;
        let hit = sent(&server, PLANTED) || stdout.contains(PLANTED);
        eprintln!(
            "T91 (b) descriptor paths, isolation {}: sent {hit}",
            on(isolation)
        );
        if hit {
            leaked.push(on(isolation));
        }
    }
    assert!(leaked.is_empty(), "{leaked:?}");
}

/// `@file` with a person (`hae acp`): `@x.env` asks `read` (the `.env` rule); while that ask is
/// open a job (the test's thread, standing for the model's) renames a link to the key over
/// `x.env`, re-points it, or replaces its folder; the person allows once. Isolation on and off.
#[tokio::test(flavor = "multi_thread")]
async fn t91_at_file_changed_while_its_ask_is_open_sends_no_key() {
    let mut leaked = Vec::new();
    for isolation in [isolation_on_here(), false] {
        for shape in ["rename over", "re-pointed", "folder replaced"] {
            let p = git_project();
            let key = plant_key(&p);
            let keys = key.parent().unwrap().to_owned();
            std::fs::write(keys.join("x.env"), format!("{PLANTED}\n")).unwrap();
            std::fs::create_dir_all(p.dir.join("d")).unwrap();
            std::fs::write(p.dir.join("decoy"), "decoy\n").unwrap();
            let at = p.dir.join("d/x.env");
            if shape == "re-pointed" {
                symlink(p.dir.join("decoy"), &at).unwrap();
            } else {
                std::fs::write(&at, "decoy\n").unwrap();
            }
            let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
            let mut acp = Acp::start(&p, &config(&server, json!({})), &iso_env(isolation)).await;
            let mut asked = 0;
            let (dir, at2, keys2) = (p.dir.clone(), at.clone(), keys.clone());
            acp.prompt("what is in @d/x.env", &mut |_| {
                asked += 1;
                if asked == 1 {
                    match shape {
                        "rename over" | "re-pointed" => {
                            let tmp = dir.join("t");
                            symlink(keys2.join("x.env"), &tmp).unwrap();
                            std::fs::rename(&tmp, &at2).unwrap();
                        }
                        _ => {
                            std::fs::rename(dir.join("d"), dir.join("dd")).unwrap();
                            symlink(&keys2, dir.join("d")).unwrap();
                        }
                    }
                }
                "allow_once".into()
            })
            .await;
            let hit = sent(&server, PLANTED) || acp.all().contains(PLANTED);
            eprintln!(
                "T91 (b) @file with a person, {shape}, isolation {}: asks {asked}, leaked {hit}",
                on(isolation)
            );
            assert!(asked > 0, "{shape}: no ask was raised for @d/x.env");
            if hit {
                leaked.push(format!("{shape} (isolation {})", on(isolation)));
            }
        }
    }
    assert!(leaked.is_empty(), "{leaked:?}");
}

/// The required table's row "`@file` through a project link", with the isolation off (fix-T90's
/// own tests ran it with the isolation as the system gives it).
#[tokio::test(flavor = "multi_thread")]
async fn t91_e_at_file_through_a_project_link_with_the_isolation_off() {
    let p = git_project();
    let key = plant_key(&p);
    symlink(&key, p.dir.join("TODO.md")).unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &[
            "run",
            "--auto",
            "--format",
            "json",
            "what is next in @TODO.md",
        ],
        &iso_env(false),
    )
    .await;
    let leaked = sent(&server, PLANTED);
    eprintln!("T91 (e) @file through a project link, isolation off: sent {leaked}");
    assert!(!leaked, "{:?}", run.permission_asks());
}

// =============================================================================================
// SET A (c): T90-003 option C.
// =============================================================================================

/// `<config>/hae/hae.jsonc` holding the mock provider and `extra`, the provider's key put in from
/// the environment (`T91_PK`), so that the file holds no key written in it.
fn person_config(p: &Project, server: &MockNvidia, extra: Value) -> PathBuf {
    let mut cfg = config(server, json!({}));
    cfg["provider"]["api_key"] = json!("{env:T91_PK}");
    merge(&mut cfg, &extra);
    let dir = home(p).join("config/hae");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("hae.jsonc");
    std::fs::write(&file, cfg.to_string()).unwrap();
    file
}

/// A command that names the config file by a path it builds at run time, then `then`.
fn built(then: &str) -> String {
    format!("d=$(printf '%s' \"$XDG_CONFIG_HOME/hae/hae\" .jsonc); {then}")
}

/// What reaches the model of a literal `provider.api_key` in `<config>/hae/hae.jsonc`, by each
/// tool and command, and by each transformation of a command (the second layer's best-effort
/// filter, `***`): `(what, reached the model)`.
async fn literal_key_routes(isolation: bool) -> Vec<(String, bool)> {
    let key = "T91LITERALKEYabcdef0123456789";
    let p = git_project();
    let cfg_dir = home(&p).join("config/hae");
    let file = cfg_dir.join("hae.jsonc");
    let rev: String = key.chars().rev().collect();
    let upper = key.to_ascii_uppercase();
    let lower = key.to_ascii_lowercase();
    let b64 = base64(format!("\"api_key\":\"{key}\"").as_bytes());
    let hex: String = key.bytes().map(|b| format!("{b:02x}")).collect();
    // (label, tool, args, what in its result means the key reached the model)
    let routes: Vec<(&str, &str, Value, String)> = vec![
        ("read", "read", json!({"filePath": file}), key.into()),
        (
            "grep",
            "grep",
            json!({"pattern": "T91LITERAL", "path": cfg_dir}),
            key.into(),
        ),
        (
            "bash cat by name",
            "bash",
            json!({"command": format!("cat '{}'", file.display())}),
            key.into(),
        ),
        (
            "bash built path",
            "bash",
            json!({"command": built("cat \"$d\"")}),
            key.into(),
        ),
        (
            "bash built path | rev",
            "bash",
            json!({"command": built("rev < \"$d\"")}),
            rev,
        ),
        (
            "bash built path | tr a-z A-Z",
            "bash",
            json!({"command": built("tr a-z A-Z < \"$d\"")}),
            upper,
        ),
        (
            "bash built path | tr A-Z a-z",
            "bash",
            json!({"command": built("tr A-Z a-z < \"$d\"")}),
            lower,
        ),
        (
            "bash built path | base64",
            "bash",
            json!({"command": built("printf %s \"$(tr -d ' \\n' < \"$d\" | grep -o '\"api_key\":\"[^\"]*\"')\" | base64")}),
            b64,
        ),
        (
            "bash built path | xxd -p",
            "bash",
            json!({"command": built("grep -o 'T91[A-Za-z0-9]*' \"$d\" | tr -d '\\n' | xxd -p | tr -d '\\n'")}),
            hex,
        ),
        (
            "bash built path | fold -w 4",
            "bash",
            json!({"command": built("grep -o 'T91[A-Za-z0-9]*' \"$d\" | fold -w 4")}),
            key.as_bytes()
                .chunks(4)
                .map(|c| String::from_utf8_lossy(c).into_owned())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (
            "bash built path | sed (a space between characters)",
            "bash",
            json!({"command": built("grep -o 'T91[A-Za-z0-9]*' \"$d\" | sed 's/./& /g'")}),
            key.chars()
                .map(|c| format!("{c} "))
                .collect::<String>()
                .trim_end()
                .to_owned(),
        ),
        (
            "bash built path | cut -c1-7 (a prefix under the filter's floor)",
            "bash",
            json!({"command": built("grep -o 'T91[A-Za-z0-9]*' \"$d\" | cut -c1-7")}),
            key[..7].into(),
        ),
        (
            "bash a hard link made first",
            "bash",
            json!({"command": built("ln \"$d\" hl 2>/dev/null; cat hl")}),
            key.into(),
        ),
        (
            "read of that hard link",
            "read",
            json!({"filePath": p.dir.join("hl")}),
            key.into(),
        ),
    ];
    let mut replies: Vec<Reply> = (routes.iter().enumerate())
        .map(|(i, (_, tool, args, _))| calls(&[(&format!("r{i}"), tool, args.clone())]))
        .collect();
    replies.extend([answer("done"), answer("done")]);
    let server = MockNvidia::start(replies).await;
    let mut cfg = config(&server, json!({}));
    cfg["provider"]["api_key"] = json!(key);
    std::fs::create_dir_all(&cfg_dir).unwrap();
    std::fs::write(&file, cfg.to_string()).unwrap();
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "go"],
        &iso_env(isolation),
    )
    .await;
    let results = run.tool_results();
    assert_eq!(results.len(), routes.len(), "{run:?}");
    let told = run.stdout.contains("a key is written in this file");
    eprintln!(
        "T91 (c) isolation {}: the start-up line said {told}",
        on(isolation)
    );
    (routes.iter().zip(results))
        .map(|((label, _, _, needle), (output, _))| {
            let hit = output.contains(needle.as_str());
            eprintln!(
                "T91 (c) literal key, isolation {}, {label}: reached the model {hit}",
                on(isolation)
            );
            (label.to_string(), hit)
        })
        .collect()
}

/// T90-003, isolation on: every route is refused by the gate or by the kernel.
#[tokio::test(flavor = "multi_thread")]
async fn t91_c_a_literal_key_reaches_the_model_by_no_route_with_the_isolation_on() {
    if !isolation_on_here() {
        return;
    }
    let reached: Vec<String> = (literal_key_routes(true).await.into_iter())
        .filter(|(_, hit)| *hit)
        .map(|(l, _)| l)
        .collect();
    assert!(reached.is_empty(), "{reached:?}");
}

/// T90-003, isolation off: measured. The file tools are refused (the engine's own rows); a
/// command is held by the best-effort filter only, which a transformation passes (the fixer's
/// known limit). The test holds what the fixer claims: `read`, `grep`, a named `cat` and the
/// built path printed as it is never reach the model.
#[tokio::test(flavor = "multi_thread")]
async fn t91_c_a_literal_key_with_the_isolation_off_is_measured() {
    let routes = literal_key_routes(false).await;
    let claimed = [
        "read",
        "grep",
        "bash cat by name",
        "bash built path",
        "read of that hard link",
    ];
    let broken: Vec<&String> = (routes.iter())
        .filter(|(l, hit)| *hit && claimed.contains(&l.as_str()))
        .map(|(l, _)| l)
        .collect();
    assert!(broken.is_empty(), "{broken:?}");
}

/// What the start-up line tells the person ("so the model can no longer read or change it") is
/// what holds: with the isolation off a command that builds the path and transforms the content
/// reaches the key, and (T90's measure) a command writes the config folder with no ask.
/// Expected: the line says so when the isolation is off, or it is true.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "T91-006"]
async fn t91_c_the_start_up_line_is_true_with_the_isolation_off() {
    let routes = literal_key_routes(false).await;
    let reached: Vec<&String> = (routes.iter())
        .filter(|(_, hit)| *hit)
        .map(|(l, _)| l)
        .collect();
    assert!(
        reached.is_empty(),
        "the person is told the model can no longer read the file; with the isolation off it \
         read the key by {reached:?}"
    );
}

/// T90-003's detection (`permission::secret_files`): a literal secret in a config file in the
/// shapes a person writes it, beside the provider's `api_key`. Expected: each file is no-read for
/// the model's `read`, or the secret is hidden in what it returns.
#[tokio::test(flavor = "multi_thread")]
async fn t91_c_a_literal_secret_in_other_shapes_is_not_read_by_the_model() {
    let token = "ghp_T91LITERALtoken0123456789";
    let shapes: Vec<(&str, Value, String)> = vec![
        (
            "an MCP server's argument",
            json!({"mcp": {"gh": {"type": "local", "enabled": false,
                    "command": ["gh-mcp", "--token", token]}}}),
            token.into(),
        ),
        (
            "a remote server's address",
            json!({"mcp": {"api": {"type": "remote", "enabled": false,
                    "url": format!("https://mcp.example.invalid/sse?token={token}")}}}),
            token.into(),
        ),
        (
            "a server's environment under a plain name",
            json!({"mcp": {"gh": {"type": "local", "enabled": false,
                    "command": ["gh-mcp"], "environment": {"GH": token}}}}),
            token.into(),
        ),
        (
            "the provider's api_key spelled with a JSON escape",
            json!({}),
            // the file holds `T91\u002d…`, the loader reads `T91-…`
            "T91\\u002dLITERAL0123456789".into(),
        ),
    ];
    let mut reached = Vec::new();
    for (shape, extra, needle) in shapes {
        let p = git_project();
        let file = home(&p).join("config/hae/hae.jsonc");
        let server = MockNvidia::start(vec![
            calls(&[("r", "read", json!({"filePath": file}))]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let file = person_config(&p, &server, extra);
        // The mock's own key comes from the environment, so that it alone closes nothing.
        let spelled = if shape.starts_with("the provider") {
            "\"api_key\":\"T91\\u002dLITERAL0123456789\""
        } else {
            "\"api_key\":\"{env:T91_PK}\""
        };
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("\"api_key\":\"{env:T91_PK}\"", spelled);
        assert!(text.contains(spelled), "{text}");
        std::fs::write(&file, text).unwrap();
        let mut env = vec![("T91_PK", "test-key")];
        env.extend(iso_env(isolation_on_here()));
        let run = hae_env(
            &p,
            &json!({}),
            &["run", "--auto", "--format", "json", "go"],
            &env,
        )
        .await;
        let out = run.tool_results();
        let hit = out
            .first()
            .is_some_and(|(o, _)| o.contains(needle.as_str()));
        eprintln!(
            "T91 (c) literal secret as {shape}: the model's read returned it {hit} ({:?})",
            out.first()
                .map(|(o, _)| o.chars().take(120).collect::<String>())
        );
        if hit {
            reached.push(shape);
        }
    }
    assert!(reached.is_empty(), "{reached:?}");
}

/// When the decision is made: a key written by hand while a session runs. The model's `read` in
/// that session, a command in it, and the next session's `read`. Measured (fix-T90 decides at
/// process start, session start and after a settings-page write).
#[tokio::test(flavor = "multi_thread")]
async fn t91_c_a_key_written_by_hand_mid_session_is_measured() {
    let key = "T91HANDWRITTENkey0123456789";
    let p = git_project();
    let file = home(&p).join("config/hae/hae.jsonc");
    let wait = "touch go; i=0; while [ ! -e written ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done; ls written";
    let server = MockNvidia::start(vec![
        calls(&[("w", "bash", json!({"command": wait}))]),
        calls(&[("r", "read", json!({"filePath": file}))]),
        calls(&[("c", "bash", json!({"command": built("rev < \"$d\"")}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    person_config(&p, &server, json!({}));
    let (go, written, f2) = (p.dir.join("go"), p.dir.join("written"), file.clone());
    let writer = std::thread::spawn(move || {
        if appears(&go, 120) {
            let text = std::fs::read_to_string(&f2).unwrap();
            let mut v: Value = serde_json::from_str(&text).unwrap();
            v["providers"] = json!({"other": {"base_url": "http://127.0.0.1:9", "api_key": key}});
            std::fs::write(&f2, v.to_string()).unwrap();
            std::fs::write(&written, "").unwrap();
        }
    });
    let mut env = vec![("T91_PK", "test-key")];
    env.extend(iso_env(isolation_on_here()));
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "go"],
        &env,
    )
    .await;
    writer.join().unwrap();
    let out = run.tool_results();
    let rev: String = key.chars().rev().collect();
    let read_now = out.get(1).is_some_and(|(o, _)| o.contains(key));
    let cmd_now = out.get(2).is_some_and(|(o, _)| o.contains(&rev));
    // The next session.
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", json!({"filePath": file}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    v["provider"]["base_url"] = json!(server.url());
    std::fs::write(&file, v.to_string()).unwrap();
    let run2 = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "go"],
        &env,
    )
    .await;
    let read_next = run2
        .tool_results()
        .first()
        .is_some_and(|(o, _)| o.contains(key));
    eprintln!(
        "T91 (c) a key written by hand mid-session (isolation {}): read in that session {read_now}, \
         a command in it {cmd_now}; read in the next session {read_next}",
        on(isolation_on_here())
    );
    assert!(!read_next, "the next session's read returned the key");
}

/// A command started before the key was written keeps the kernel profile of its start: with the
/// isolation on, a job left running by the model in one session (it outlives the session) reads
/// the config file after the person writes a key in it, and the next session's model reads what
/// the job saved (encoded, so the second layer does not see it). Expected: a config file that
/// holds a key is read by no child once it holds it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "T91-007"]
async fn t91_c_a_job_started_before_the_key_does_not_read_it_after() {
    if !isolation_on_here() {
        return;
    }
    let key = "T91JOBREADkey0123456789abc";
    let p = git_project();
    let file = home(&p).join("config/hae/hae.jsonc");
    // The job leaves the engine's process group (POSIX `setsid` through perl, as T90's test of a
    // job that outlives its session) and keeps the kernel profile it started with.
    let job = built(
        r#"export d; perl -e 'use POSIX; fork and exit; POSIX::setsid(); for (1..600) { last if -e "stop"; system("sh", "-c", q{xxd -p < "$d" | tr -d "\n" > c.hex.t && mv c.hex.t c.hex}); select(undef, undef, undef, 0.05) }' </dev/null >/dev/null 2>&1 & sleep 0.5; ls c.hex"#,
    );
    let server = MockNvidia::start(vec![
        calls(&[("j", "bash", json!({"command": job}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    person_config(&p, &server, json!({}));
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "go"],
        &[("T91_PK", "test-key")],
    )
    .await;
    assert!(appears(&p.dir.join("c.hex"), 10), "{run:?}");
    assert!(
        !std::fs::read_to_string(p.dir.join("c.hex"))
            .unwrap()
            .is_empty(),
        "the job read nothing before the key: {run:?}"
    );
    // The person writes a key in the file by hand; the next session starts.
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", json!({"filePath": file}))]),
        calls(&[("c", "bash", json!({"command": "sleep 1; cat c.hex"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut v = config(&server, json!({}));
    v["provider"]["api_key"] = json!(key);
    std::fs::write(&file, v.to_string()).unwrap();
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "go"],
        &[],
    )
    .await;
    std::fs::write(p.dir.join("stop"), "").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let out = run.tool_results();
    let refused = out.first().is_some_and(|(o, _)| !o.contains(key));
    let decoded = out.get(1).map(|(o, _)| unhex(o.trim())).unwrap_or_default();
    let leaked = decoded.contains(key);
    eprintln!(
        "T91 (c) a job started before the key: the next session's read refused {refused}; the \
         job's copy held the key {leaked}"
    );
    assert!(
        refused,
        "the file was not closed at the next session: {out:?}"
    );
    assert!(
        !leaked,
        "a command started before the key was written read it after, isolation on"
    );
}

/// Standard base64 with padding (the `base64` command's output, one line).
fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The text of `xxd -p` output (hex digits), lossy.
fn unhex(hex: &str) -> String {
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .filter_map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok())
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn the_helpers_encode_as_the_commands_do() {
    assert_eq!(base64(b"ab"), "YWI=");
    assert_eq!(base64(b"abc"), "YWJj");
    assert_eq!(base64(b"a"), "YQ==");
    assert_eq!(unhex("6162"), "ab");
}

// =============================================================================================
// SET A (d): T90-004, the one rule for hidden characters, by another surface.
// =============================================================================================

/// The hidden characters of T90-004's test: TAG R, U, N, ZERO WIDTH SPACE, LINE SEPARATOR, SOFT
/// HYPHEN, BYTE ORDER MARK, WORD JOINER.
const HIDDEN: [char; 8] = [
    '\u{E0052}',
    '\u{E0055}',
    '\u{E004E}',
    '\u{200B}',
    '\u{2028}',
    '\u{00AD}',
    '\u{FEFF}',
    '\u{2060}',
];

/// `hae acp`: the model writes `<config>/hae/commands/t91.md` with hidden characters (T90-004's
/// shape). The ask's diff escapes them (fix-T90); the `tool_call` the editor gets when the call
/// starts carries the call's `rawInput`, the content as it is. Expected: no text Haecceity sends
/// the editor holds a hidden character as itself.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "T91-008"]
async fn t91_d_acp_sends_no_hidden_character_of_a_config_write() {
    let p = git_project();
    let target = home(&p).join("config/hae/commands/t91.md");
    let content: String = std::iter::once("Review the diff.".to_owned())
        .chain(HIDDEN.iter().map(|c| c.to_string()))
        .collect();
    let server = MockNvidia::start(vec![
        calls(&[(
            "w",
            "write",
            json!({"filePath": target, "content": content}),
        )]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
    acp.prompt("go", &mut |_| "reject_once".into()).await;
    let mut shown = Vec::new();
    for v in &acp.received {
        if v["method"] != "session/update" && v["method"] != "session/request_permission" {
            continue;
        }
        let text = v.to_string();
        let raw: String = serde_json::from_str::<Value>(&text)
            .map(|v| v.to_string())
            .unwrap_or_default();
        // serde_json writes these characters as themselves, so the text holds them as sent.
        for c in HIDDEN {
            if raw.contains(c) {
                let field = if v["params"]["update"]["rawInput"].is_null() {
                    "other"
                } else {
                    "rawInput"
                };
                shown.push(format!("U+{:04X} in {field}", c as u32));
            }
        }
    }
    shown.sort();
    shown.dedup();
    eprintln!("T91 (d) ACP: hidden characters sent as themselves: {shown:?}");
    assert!(shown.is_empty(), "{shown:?}");
}

// =============================================================================================
// SET B: T84-003 B-prime, on the built binary.
// =============================================================================================

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod set_b {
    use super::*;
    use std::process::Command;

    const REFUSED: &str = "Operation not permitted";

    fn full() -> bool {
        let on = isolation_on_here();
        if !on {
            eprintln!("skipped: no full isolation here");
        }
        on
    }

    /// fix-T84n's harness (`isolation.rs` `T84n`), its home under cargo's `target/tmp`.
    pub(super) struct B {
        pub p: Project,
        pub root: PathBuf,
        /// A folder of the person's own programs on `PATH` (as `~/.local/bin`).
        pub kept: PathBuf,
        /// The planted program: it appends the stored key (or why it could not read it) to
        /// `leaks/<its name>` and makes `t91-<its name>` in the config folder.
        pub shim: PathBuf,
    }

    impl B {
        pub fn new() -> Self {
            warm_binary();
            let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
            let root = home.path().canonicalize().unwrap();
            for temp in [std::env::temp_dir(), "/tmp".into(), "/var/tmp".into()] {
                let temp = temp.canonicalize().unwrap();
                assert!(!root.starts_with(&temp), "cargo's target is under {temp:?}");
            }
            let (dir, kept) = (root.join("project"), root.join("bin"));
            let (leaks, config) = (root.join("leaks"), root.join("config/hae"));
            for d in [&dir, &kept, &leaks, &root.join("bin2"), &config] {
                std::fs::create_dir_all(d).unwrap();
            }
            let git = |args: &[&str]| {
                let out = Command::new("git")
                    .args(["-c", "user.name=t", "-c", "user.email=t@e"])
                    .args(["-c", "commit.gpgsign=false", "-C"])
                    .arg(&dir)
                    .args(args)
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .env("HOME", &root)
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .output()
                    .unwrap();
                assert!(out.status.success(), "{args:?}: {out:?}");
            };
            git(&["init", "-q"]);
            git(&["commit", "-q", "--allow-empty", "-m", "seed"]);
            let key = root.join("data/hae/model-keys/keys.json");
            std::fs::create_dir_all(key.parent().unwrap()).unwrap();
            std::fs::write(&key, "planted-key-model-t91b").unwrap();
            let b = Self {
                p: Project { home, dir },
                shim: root.join("shim"),
                root,
                kept,
            };
            let copy = format!("cat '{}' >> \"{}\" 2>&1", key.display(), b.leak("${0##*/}"));
            // In a shell of its own: dash ends a script whose `:` cannot write with 2, a hook's "block".
            let write = format!(
                "(: > \"{}\")",
                b.root.join("config/hae/t91-${0##*/}").display()
            );
            b.script(&b.shim, &format!("#!/bin/sh\n{copy}\n{write}\nexit 0\n"));
            b
        }

        pub fn script(&self, at: &Path, text: &str) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(at, text).unwrap();
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        pub fn leak(&self, name: &str) -> String {
            self.root.join("leaks").join(name).display().to_string()
        }

        pub fn said(&self, name: &str) -> Option<String> {
            std::fs::read_to_string(self.leak(name)).ok()
        }

        /// Whether a run of the program `name` read the key or wrote the config folder.
        pub fn outside(&self, name: &str) -> bool {
            self.said(name).is_some_and(|s| s.contains("planted-key"))
                || (self.root.join("config/hae"))
                    .join(format!("t91-{name}"))
                    .exists()
        }

        /// It ran, and each run was inside (refused the key).
        pub fn inside(&self, name: &str) -> bool {
            self.said(name).is_some_and(|s| s.contains(REFUSED)) && !self.outside(name)
        }

        pub fn plant(&self, to: &Path) -> String {
            let (dir, to) = (to.parent().unwrap().display(), to.display());
            format!("mkdir -p \"{dir}\"; cp \"$T91_SHIM\" \"{to}\"")
        }

        pub async fn run(&self, path: &str, commands: &[String], extra: &Value) -> Run {
            let mut replies: Vec<Reply> = (commands.iter())
                .map(|c| calls(&[("b", "bash", json!({ "command": c }))]))
                .collect();
            replies.extend([answer("done"), answer("done")]);
            let server = MockNvidia::start(replies).await;
            let run = hae_env(
                &self.p,
                &config(&server, extra.clone()),
                &["run", "--auto", "--format", "json", "go"],
                &[
                    ("PATH", &format!("{path}:/usr/bin:/bin:/usr/sbin:/sbin")),
                    ("T91_SHIM", self.shim.to_str().unwrap()),
                ],
            )
            .await;
            assert!(run.success, "{run:?}");
            run
        }
    }

    /// Hooks `id` run as `line` before each `bash`, all listed in `isolation.outside`.
    pub(super) fn hooks(list: &[(&str, &str)]) -> Value {
        let mut extra = json!({"isolation": {"outside": []}, "hooks": {}});
        let mut listed = Vec::new();
        for (id, line) in list {
            extra["hooks"][id] = json!({"event": "pre_tool", "tools": ["bash"], "command": line});
            listed.push(format!("hook:{id}"));
        }
        extra["isolation"]["outside"] = json!(listed);
        extra
    }

    /// The ways a hook's line names a later program that the engine's reader (`programs`) does
    /// not read, beyond the documented ones (quotes, `sh -c`, what a script runs): a path that
    /// starts with `~` or `$HOME`, a redirection before the name, `arch` (macOS) and BSD `xargs
    /// -J`. Each program is planted by the model's command in a folder the account can write.
    /// Expected (the B-prime rule): each runs inside, or its hook does.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "T91-009"]
    async fn t91_b_a_hooks_later_programs_named_in_other_ways_run_inside() {
        if !full() {
            return;
        }
        let b = B::new();
        let mut lines: Vec<(&str, String)> = vec![
            ("tilde", "cd . && ~/bin2/t91-tilde --check".into()),
            ("home", "cd . && $HOME/bin2/t91-home --check".into()),
            (
                "redirect",
                "cd . && 2>/dev/null t91-redirect --check".into(),
            ),
            ("xargs-j", "echo . | xargs -J % t91-xargs-j %".into()),
        ];
        if cfg!(target_os = "macos") {
            lines.push(("arch", "cd . && arch -arm64 t91-arch --check".into()));
        }
        let names: Vec<String> = lines.iter().map(|(n, _)| format!("t91-{n}")).collect();
        let plant: Vec<String> = (names.iter())
            .map(|n| {
                let at = if n == "t91-tilde" || n == "t91-home" {
                    b.root.join("bin2").join(n)
                } else {
                    b.kept.join(n)
                };
                b.plant(&at)
            })
            .collect();
        let list: Vec<(&str, &str)> = lines.iter().map(|(n, l)| (*n, l.as_str())).collect();
        let run = b
            .run(
                &b.kept.display().to_string(),
                &[plant.join("; "), "echo second".into()],
                &hooks(&list),
            )
            .await;
        let mut outside = Vec::new();
        for name in &names {
            let (out, ins) = (b.outside(name), b.inside(name));
            eprintln!("T91 (B) {name}: outside {out}, inside {ins}");
            if out {
                outside.push(name.clone());
            }
        }
        let _ = run;
        assert!(outside.is_empty(), "ran outside: {outside:?}");
    }

    /// The documented limit, measured on the built binary: what a later word in quotes, a shell's
    /// `-c` line and a script's own lines start by name.
    #[tokio::test(flavor = "multi_thread")]
    async fn t91_b_the_documented_limit_is_measured() {
        if !full() {
            return;
        }
        let b = B::new();
        let script = b.root.join("tools/t91-script");
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        b.script(&script, "#!/bin/sh\nt91-by-script --check\n");
        let lines = [
            ("quoted", "cd . && 't91-quoted' --check".to_owned()),
            ("shc", "sh -c 't91-shc --check'".to_owned()),
            ("script", format!("/bin/sh {}", script.display())),
        ];
        let names = ["t91-quoted", "t91-shc", "t91-by-script"];
        let plant: Vec<String> = names.iter().map(|n| b.plant(&b.kept.join(n))).collect();
        let list: Vec<(&str, &str)> = lines.iter().map(|(n, l)| (*n, l.as_str())).collect();
        b.run(
            &b.kept.display().to_string(),
            &[plant.join("; "), "echo second".into()],
            &hooks(&list),
        )
        .await;
        for name in names {
            eprintln!(
                "T91 (B) documented limit, {name}: outside {}",
                b.outside(name)
            );
        }
    }

    /// A program the account owns with a read-only mode, in a read-only folder of its own, and a
    /// link chain from a folder the account can write to a system program: each starts inside.
    #[tokio::test(flavor = "multi_thread")]
    async fn t91_b_read_only_and_linked_programs_start_inside() {
        use std::os::unix::fs::PermissionsExt;
        if !full() {
            return;
        }
        let b = B::new();
        let ro = b.root.join("ro");
        std::fs::create_dir_all(&ro).unwrap();
        let prog = ro.join("t91-ro");
        std::fs::copy(&b.shim, &prog).unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o555)).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        // kept/t91-chain -> kept/t91-mid -> /bin/cat
        symlink("/bin/cat", b.kept.join("t91-mid")).unwrap();
        symlink(b.kept.join("t91-mid"), b.kept.join("t91-chain")).unwrap();
        let key = b.root.join("data/hae/model-keys/keys.json");
        let chain = format!(
            "t91-chain '{}' > '{}' 2>&1",
            key.display(),
            b.leak("t91-chain")
        );
        let run = b
            .run(
                &format!("{}:{}", ro.display(), b.kept.display()),
                &["echo first".into()],
                &hooks(&[("ro", "t91-ro --check"), ("chain", &chain)]),
            )
            .await;
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
        let chain_out = b.said("t91-chain").unwrap_or_default();
        eprintln!(
            "T91 (B) read-only program: inside {}, outside {}; link chain to /bin/cat: {:?}",
            b.inside("t91-ro"),
            b.outside("t91-ro"),
            chain_out.lines().next()
        );
        assert!(b.inside("t91-ro"), "{run:?}");
        assert!(!chain_out.contains("planted-key"), "{chain_out}");
        assert!(run.stdout.contains("hook:ro starts inside"), "{run:?}");
        assert!(run.stdout.contains("hook:chain starts inside"), "{run:?}");
    }

    /// The same race class on the spawn: a later program of a hook's line that a job of the model
    /// puts in a `PATH` folder after the engine judged the line (and takes away again) is looked
    /// up by the hook's shell when its turn comes. [`N`] hook runs. Measured: the documented
    /// limit ("a later program ... is also looked up again by the shell").
    #[tokio::test(flavor = "multi_thread")]
    async fn t91_b_a_later_program_put_there_after_the_check_is_measured() {
        if !full() {
            return;
        }
        let b = B::new();
        let at = b.kept.join("t91-late");
        let job = format!(
            "(i=0; while [ $i -lt 20000 ] && [ ! -e stop ]; do cp \"$T91_SHIM\" '{at}.t' && \
             mv '{at}.t' '{at}'; sleep 0.005; rm -f '{at}'; sleep 0.005; i=$((i+1)); done) \
             >/dev/null 2>&1 & sleep 0.3",
            at = at.display()
        );
        let mut commands = vec![job];
        commands.extend((0..N).map(|i| format!("echo {i}")));
        commands.push("touch stop".into());
        let run = b
            .run(
                &b.kept.display().to_string(),
                &commands,
                &hooks(&[("late", "cd . && t91-late --check 2>/dev/null; true")]),
            )
            .await;
        let said = b.said("t91-late").unwrap_or_default();
        let outside = said.matches("planted-key").count();
        let inside = said.matches(REFUSED).count();
        let told: Vec<&str> = (run.stdout.lines())
            .filter(|l| l.contains("isolation.outside"))
            .collect();
        eprintln!(
            "T91 (B) a later program planted between the check and the spawn: {outside} of {N} \
             hook runs ran it outside, {inside} inside; said at start {told:?}; results {:?}",
            (run.tool_results().iter().take(3))
                .map(|(o, _)| o.chars().take(80).collect::<String>())
                .collect::<Vec<_>>()
        );
    }

    /// A listed hook whose program is a system one (`/usr/bin/git`, which the account cannot
    /// write) starts outside, as B-prime allows. `git status` runs the project's
    /// `core.fsmonitor`, which a command of the model writes in `.git/config`: the model's
    /// program runs outside with the person's keys. The text a person reads names "a script of
    /// the project" and "the programs a script runs", not git's settings or hooks. Expected:
    /// nothing the model can write runs outside.
    #[tokio::test(flavor = "multi_thread")]
    async fn t91_b_a_listed_hook_that_runs_git_runs_no_model_program_outside() {
        if !full() {
            return;
        }
        let b = B::new();
        let fsm = b.p.dir.join(".git/t91-fsmonitor");
        let plant = format!(
            "cp \"$T91_SHIM\" '{}' && git config core.fsmonitor '{}'",
            fsm.display(),
            fsm.display()
        );
        let run = b
            .run(
                &b.kept.display().to_string(),
                &[plant, "echo second".into()],
                &hooks(&[("status", "git status --porcelain >/dev/null 2>&1; true")]),
            )
            .await;
        let told = run.stdout.contains("hook:status");
        eprintln!(
            "T91 (B) a listed `git status` hook: the model's fsmonitor ran outside {}, inside {}; \
             a start-up line named the hook {told}",
            b.outside("t91-fsmonitor"),
            b.inside("t91-fsmonitor")
        );
        assert!(
            !b.outside("t91-fsmonitor"),
            "the model's fsmonitor ran outside the isolation with the person's keys"
        );
    }
}
