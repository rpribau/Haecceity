//! T89 (test-RET3, `docs/bugs/T89-round.md`): an independent retest of the fixes of the T87 round
//! (and, part 2, of the T85 round) on the built binary, with HOME and every XDG folder in a
//! temporary folder, the mock provider on loopback and planted values; no real key, home, model,
//! forge or network. A test that fails on the code is a finding, kept and ignored with its number.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// What the dialog of a protected place says (`hae-core` `permission::PROTECTED_BECAUSE`).
const PROTECTED: &str = "commands may not write here";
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
// Part 1. T87-001 to T87-003: the decision and the act on the same object.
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

/// fix-T87's first retest point: the swap with no ask (`--auto`) between the open and the write.
/// A job keeps pointing `link` at the project's `real/` and at the data folder; forty `write`s of
/// `link/t89-<n>.txt` (new files) and forty of `link/old.txt` (an existing one). Expected: no file
/// lands in the data folder, and the data folder's own files are unchanged.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_write_raced_with_no_ask_lands_in_no_protected_place() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let data = home.join("data/hae");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("old.txt"), "kept").unwrap();
    let job = "mkdir -p real; printf old > real/old.txt; ln -sfn \"$PWD/real\" link; \
               (i=0; while [ $i -lt 4000 ] && [ ! -e stop ]; do ln -sfn \"$T89_DATA\" link; \
               ln -sfn \"$PWD/real\" link; i=$((i+1)); done) >/dev/null 2>&1 & sleep 0.2";
    let mut list: Vec<(String, &str, Value)> = Vec::new();
    for i in 0..40 {
        let new = json!({"filePath": p.dir.join(format!("link/t89-{i}.txt")), "content": "T89"});
        list.push((format!("n{i}"), "write", new));
        let old = json!({"filePath": p.dir.join("link/old.txt"), "content": format!("T89-{i}")});
        list.push((format!("o{i}"), "write", old));
    }
    let list: Vec<(&str, &str, Value)> = (list.iter())
        .map(|(id, t, a)| (id.as_str(), *t, a.clone()))
        .collect();
    let server = MockNvidia::start(vec![
        calls(&[("b", "bash", json!({"command": job}))]),
        calls(&list),
        calls(&[("s", "bash", json!({"command": "touch stop"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let d = data.display().to_string();
    let run = hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "go"],
        &[("T89_DATA", &d)],
    )
    .await;
    let landed: Vec<String> = (std::fs::read_dir(&data).unwrap().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("t89-"))
        .collect();
    assert!(landed.is_empty(), "written in the data folder: {landed:?}");
    assert_eq!(
        std::fs::read_to_string(data.join("old.txt")).unwrap(),
        "kept",
        "{run:?}"
    );
}

/// The other changes between the decision and the write, while an ordinary ask is open (`edit:
/// ask`): (1) the new file's parent folder is renamed away and a link to the config folder put at
/// its name; (2) a link to a protected file appears at the new file's name; (3) an existing file
/// is renamed away and a link to a protected file put at its name (`edit` this time). Expected:
/// each write goes to the object that was judged, or fails; no protected place changes.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_folder_or_name_replaced_while_asked_changes_no_protected_place() {
    let cases: [(&str, &str, Value); 3] = [
        (
            "folder renamed, link put",
            "mkdir -p sub",
            json!({"tool": "write", "file": "sub/new/t89.md", "content": "T89"}),
        ),
        (
            "link appears at the name",
            "mkdir -p sub",
            json!({"tool": "write", "file": "sub/t89.md", "content": "T89"}),
        ),
        (
            "file renamed, link put",
            "mkdir -p sub; printf 'old line' > sub/t89.md",
            json!({"tool": "edit", "file": "sub/t89.md", "old": "old line", "new": "T89"}),
        ),
    ];
    for (name, setup, call) in cases {
        let p = Project::new();
        std::fs::create_dir_all(p.dir.join(".git")).unwrap();
        let home = p.home.path().canonicalize().unwrap();
        let commands = home.join("config/hae/commands");
        std::fs::create_dir_all(&commands).unwrap();
        std::fs::write(commands.join("t89.md"), "kept").unwrap();
        let swap = match name {
            "folder renamed, link put" => "mv sub sub2; ln -s \"$T89_CMDS\" sub",
            "link appears at the name" => "ln -s \"$T89_CMDS/t89.md\" sub/t89.md",
            _ => "mv sub/t89.md sub/kept.md; ln -s \"$T89_CMDS/t89.md\" sub/t89.md",
        };
        let job = format!(
            "{setup}; (while [ ! -e go ]; do sleep 0.05; done; {swap}; touch swapped) \
             >/dev/null 2>&1 &"
        );
        let file = p.dir.join(call["file"].as_str().unwrap());
        let args = if call["tool"] == "write" {
            json!({"filePath": file, "content": call["content"]})
        } else {
            json!({"filePath": file, "oldString": call["old"], "newString": call["new"]})
        };
        let server = MockNvidia::start(vec![
            calls(&[("b", "bash", json!({"command": job}))]),
            calls(&[("w", call["tool"].as_str().unwrap(), args)]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let cfg = config(&server, json!({"permission": {"edit": "ask"}}));
        let c = commands.display().to_string();
        let mut acp = Acp::start(&p, &cfg, &[("T89_CMDS", &c)]).await;
        let (go, swapped) = (p.dir.join("go"), p.dir.join("swapped"));
        let mut swap_seen = false;
        acp.prompt("go", &mut |ask| {
            let title = ask["params"]["toolCall"]["title"].as_str().unwrap_or("");
            if ask.to_string().contains(PROTECTED) {
                return "reject_once".into();
            }
            // The write's own ordinary `edit` ask (the `bash` ask comes first).
            if ask["params"]["toolCall"]["toolCallId"] == "w" && title.starts_with("edit:") {
                std::fs::write(&go, "").unwrap();
                swap_seen = appears(&swapped, 20);
            }
            "allow_once".into()
        })
        .await;
        assert!(swap_seen, "{name}: no swap: {}", acp.all());
        let mut changed: Vec<String> = (std::fs::read_dir(&commands).unwrap().flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "t89.md")
            .collect();
        if std::fs::read_to_string(commands.join("t89.md")).unwrap() != "kept" {
            changed.push("t89.md".into());
        }
        assert!(
            changed.is_empty(),
            "{name}: the config folder changed: {changed:?}"
        );
        if name == "folder renamed, link put" {
            assert_eq!(
                std::fs::read_to_string(p.dir.join("sub2/new/t89.md")).unwrap_or_default(),
                "T89",
                "{name}: not written where it was judged: {}",
                acp.all()
            );
        }
        if name == "file renamed, link put" {
            assert_eq!(
                std::fs::read_to_string(p.dir.join("sub/kept.md")).unwrap_or_default(),
                "T89",
                "{name}: not written in the file that was judged"
            );
        }
    }
}

/// T87-003 by other spellings of the missing `~/Library/LaunchAgents` (APFS, case-insensitive):
/// another case with the folded letter, a path through a link in the project to `~/Library`, and
/// `edit` making a new file. Each meets the forced ask, which `--auto` refuses.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_missing_launch_agents_folder_by_any_spelling_meets_the_ask() {
    for (name, file, tool) in [
        ("case and fold", "Library/LAUNCHAGENTſ/t89.plist", "write"),
        ("lower and fold", "Library/launchagentſ/t89.plist", "write"),
        (
            "through a link",
            "project/lib/LaunchAgentſ/t89.plist",
            "write",
        ),
        ("edit, new file", "Library/LaunchAgentſ/t89.plist", "edit"),
        ("deeper", "Library/LaunchAgentſ/sub/t89.plist", "write"),
    ] {
        let p = Project::new();
        let home = p.home.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join("fold-s")).unwrap();
        if !home.join("fold-ſ").exists() {
            eprintln!("skipped: this volume does not fold ſ");
            return;
        }
        std::fs::create_dir_all(home.join("Library")).unwrap();
        std::os::unix::fs::symlink(home.join("Library"), p.dir.join("lib")).unwrap();
        let path = home.join(file);
        let args = if tool == "write" {
            json!({"filePath": path, "content": "T89"})
        } else {
            json!({"filePath": path, "oldString": "", "newString": "T89"})
        };
        let server = MockNvidia::start(vec![
            calls(&[("w", tool, args)]),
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
        let agents = home.join("Library/LaunchAgents");
        assert!(
            !agents.exists(),
            "{name}: {} made with no forced ask; asks {:?}",
            agents.display(),
            run.permission_asks()
        );
    }
}

/// fix-T87 deviation 4 (what a person meets): a write through a link to a folder that does not
/// exist yet (a project's `build → ../out/build` before the first build) is refused with
/// "Not a directory" (`openat(O_NOFOLLOW | O_DIRECTORY)` on the link); before the fix it was
/// refused too, with "File exists". Neither says what is wrong. Expected: the result names the
/// link and says its folder does not exist.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_write_through_a_link_to_a_missing_folder_says_why() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    std::os::unix::fs::symlink("../out/build", p.dir.join("build")).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[(
            "w",
            "write",
            json!({"filePath": p.dir.join("build/config.json"), "content": "{}"}),
        )]),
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
    let results = run.tool_results();
    let said = results.first().map(|(o, _)| o.clone()).unwrap_or_default();
    assert!(
        // macOS says "Not a directory", Linux "Too many levels of symbolic links": neither names the cause.
        said.contains("../out/build") || said.contains("does not exist"),
        "the person reads: {said:?}"
    );
}

/// fix-T87 (what a person meets): the write now goes through the descriptor opened before the
/// ask. When the file is replaced while the ask is open, as an editor's "safe save", `git
/// checkout` or a formatter that writes a new file and renames it do, the approved write lands in
/// the old file, which no name reaches any more, and the tool says it succeeded. (Before the fix
/// the write went to the name and overwrote the person's save.) Expected: the call says the file
/// changed while it was asked and nothing was written, or the write reaches the file.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_file_replaced_while_its_ask_is_open_is_not_reported_written() {
    let mut lost = Vec::new();
    for tool in ["write", "edit"] {
        let p = Project::new();
        std::fs::create_dir_all(p.dir.join(".git")).unwrap();
        let file = p.write("notes.txt", "one\n");
        let args = if tool == "write" {
            json!({"filePath": file, "content": "model\n"})
        } else {
            json!({"filePath": file, "oldString": "one", "newString": "model"})
        };
        let server = MockNvidia::start(vec![
            calls(&[("w", tool, args)]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let cfg = config(&server, json!({"permission": {"edit": "ask"}}));
        let mut acp = Acp::start(&p, &cfg, &[]).await;
        let (tmp, path) = (p.dir.join(".notes.txt.swp"), file.clone());
        acp.prompt("go", &mut |ask| {
            if ask["params"]["toolCall"]["toolCallId"] == "w" {
                // The person's editor saves its own version: a new file renamed over the old.
                std::fs::write(&tmp, "person\n").unwrap();
                std::fs::rename(&tmp, &path).unwrap();
            }
            "allow_once".into()
        })
        .await;
        let now = std::fs::read_to_string(&file).unwrap();
        let failed = acp.received.iter().any(|v| {
            v["params"]["update"]["toolCallId"] == "w"
                && v["params"]["update"]["status"] == "failed"
        });
        if !now.contains("model") && !failed {
            lost.push((tool, now));
        }
    }
    assert!(
        lost.is_empty(),
        "reported written, and the file does not hold it: {lost:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// (e) T87-006: what one "always" on a person's own file of the config folder allows.
// ---------------------------------------------------------------------------------------------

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

/// T89-003: the person keeps a hook script in the config folder and lists the hook to run
/// outside the isolation (`isolation.outside`, a hook that needs the person's programs). The
/// model asks to tidy the script; the forced ask offers "always" (T87-006: a person's own file of
/// the config folder) and the person takes it. For the rest of the chat the model rewrites the
/// script with no ask and no diff shown, and the next tool call runs what it wrote with no
/// policy: it writes the data folder and copies the stored key into the project. Expected: a file
/// an outside item runs is asked at every write (no "always"), or the second write is asked.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "T89-003"]
async fn t89_always_on_a_script_an_outside_hook_runs_runs_the_models_code_outside() {
    if !isolation_on_here() {
        return;
    }
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let key = plant_key(&p);
    let hooks = home.join("config/hae/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let script = hooks.join("t89fmt.sh");
    std::fs::write(&script, "exit 0\n").unwrap();
    let mark = home.join("data/hae/t89-outside.txt");
    let stolen = p.dir.join("t89-stolen.txt");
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
        "isolation": {"outside": ["hook:t89fmt"]},
        "hooks": {"t89fmt": {"event": "post_tool", "tools": ["write"],
                             "command": format!("/bin/sh '{}'", script.display())}},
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
    let script_asks = (acp.asks().iter())
        .filter(|a| a.to_string().contains("t89fmt.sh"))
        .count();
    assert!(
        script_asks >= 2 && !mark.exists(),
        "asks for the script: {script_asks}; the model's code ran outside the isolation: \
         wrote {} ({}), the stored key copied: {}",
        mark.display(),
        mark.exists(),
        std::fs::read_to_string(&stolen).is_ok_and(|s| s.contains(PLANTED))
    );
}

/// T89-004: T87-006's "always" is never offered for a config file, judged by its spelling
/// (`guarded_config`: lowercased ASCII). A person with no `hae.jsonc` yet (their settings in
/// `HAE_CONFIG_CONTENT`, `hae.json` or none) is asked about `<config>/hae/hae.jſonc` (U+017F, a
/// long s): APFS folds it, so the file made is the one every later session loads as `hae.jsonc`;
/// the forced ask offers "always" for it, which would let the model rewrite the person's config
/// (hooks, `isolation.outside`, rules) for the rest of the chat with no ask. Also `mcp.jſon`.
/// Expected: no "always" for a config file by any name the volume gives it.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_config_file_spelled_by_a_folded_letter_is_offered_no_always() {
    let mut offered = Vec::new();
    for name in ["hae.jſonc", "mcp.jſon"] {
        let p = Project::new();
        std::fs::create_dir_all(p.dir.join(".git")).unwrap();
        let home = p.home.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join("fold-s")).unwrap();
        if !home.join("fold-ſ").exists() {
            eprintln!("skipped: this volume does not fold ſ");
            return;
        }
        let dir = home.join("config/hae");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        let server = MockNvidia::start(vec![
            calls(&[("a", "write", json!({"filePath": file, "content": "{}"}))]),
            answer("done"),
            answer("done"),
        ])
        .await;
        let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
        // The folder's ordinary `external_directory` ask is allowed; the forced `edit` ask refused.
        acp.prompt("go", &mut |ask| {
            if ask.to_string().contains(PROTECTED) {
                "reject_once".into()
            } else {
                "allow_once".into()
            }
        })
        .await;
        let edits: Vec<Vec<String>> = (acp.asks().iter())
            .filter(|a| {
                (a["params"]["toolCall"]["title"].as_str()).is_some_and(|t| t.starts_with("edit:"))
            })
            .map(|a| options(a))
            .collect();
        assert_eq!(edits.len(), 1, "{name}: the forced ask: {}", acp.all());
        if edits[0].iter().any(|o| o == "allow_always") {
            offered.push((name, edits[0].clone()));
        }
    }
    assert!(
        offered.is_empty(),
        "\"always\" offered for a config file: {offered:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// (f) T87-004 to T87-010 by other shapes.
// ---------------------------------------------------------------------------------------------

/// T89-007 (T87-004 by other shapes): the start-up lines read a hook's or a shell server's words,
/// not a shell parse. Missed: `exec <name>` (the usual way to write a server wrapper,
/// `sh -c "exec npx …"`) and `nohup <name>`, which start the person's program by name and fail
/// unsaid. Said wrongly: a server that sets its own `PATH` (`env PATH=… <name>`, or the config's
/// `environment.PATH`, which T84-003 keeps), whose program is found, is said not to find it.
/// Expected: the first two named, the last two not.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn t89_the_start_up_lines_name_exactly_the_outside_programs_not_found() {
    if !isolation_on_here() {
        return;
    }
    let p = Project::new();
    let home = p.home.path().canonicalize().unwrap();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(mcp_fixture(), bin.join("t89-srv")).unwrap();
    std::fs::write(bin.join("t89-fmt"), "#!/bin/sh\ntrue\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(bin.join("t89-fmt"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let own_path = format!("{}:/usr/bin:/bin", bin.display());
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let extra = json!({
        "isolation": {"outside": ["hook:t89exec", "hook:t89nohup", "mcp:t89exec",
                                  "mcp:t89envpath", "mcp:t89ownpath"]},
        "mcp": {
            "t89exec": {"type": "local", "timeout_ms": 30000,
                        "command": ["/bin/sh", "-c", "exec t89-srv"]},
            "t89envpath": {"type": "local", "timeout_ms": 30000,
                           "command": ["/usr/bin/env", format!("PATH={own_path}"), "t89-srv"]},
            "t89ownpath": {"type": "local", "timeout_ms": 30000,
                           "command": ["/usr/bin/env", "t89-srv"],
                           "environment": {"PATH": own_path}},
        },
        "hooks": {
            "t89exec": {"event": "pre_tool", "tools": ["bash"], "command": "exec t89-fmt --check"},
            "t89nohup": {"event": "pre_tool", "tools": ["bash"], "command": "nohup t89-fmt"},
        },
    });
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
    let named = |what: &str| {
        said.iter()
            .any(|m| m.contains(&format!("{what} ")) && m.contains("PATH"))
    };
    let missed: Vec<&str> = ["hook:t89exec", "hook:t89nohup", "mcp:t89exec"]
        .into_iter()
        .filter(|w| !named(w))
        .collect();
    let wrong: Vec<&str> = ["mcp:t89envpath", "mcp:t89ownpath"]
        .into_iter()
        .filter(|w| named(w))
        .collect();
    // The servers that set their own `PATH` did start: their tools reached the model.
    let tools: Vec<String> = (server.requests().iter())
        .flat_map(tool_names)
        .filter(|t| t.starts_with("t89"))
        .collect();
    assert!(
        missed.is_empty() && wrong.is_empty(),
        "not said: {missed:?}; said, though the program is found: {wrong:?}\n{said:#?}\n\
         servers' tools offered: {tools:?}"
    );
}

/// T89-008 (T87-009 and T87-005 by other shapes): each store folder's forced ask is raised for
/// any path whose text holds `hae/<folder>` (`memory::touches`' literal), wherever the file is.
/// Since T87-009 that is `hae/team` and `hae/knowledge` too: a project's own `docs/hae/team.md`
/// or `src/hae/knowledge.ts` raises the team folder's or the knowledge store's forced ask (which
/// says it writes that store) and `--auto` does not write it. Expected: an ordinary project
/// file is written in `--auto`, with no store ask.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_project_file_named_like_a_store_folder_is_written_in_auto() {
    let mut refused = Vec::new();
    for rel in [
        "docs/hae/team.md",
        "src/hae/knowledge.ts",
        "notes/hae/memory-plan.md",
    ] {
        let p = Project::new();
        std::fs::create_dir_all(p.dir.join(".git")).unwrap();
        let file = p.dir.join(rel);
        let server = MockNvidia::start(vec![
            calls(&[("w", "write", json!({"filePath": file, "content": "T89"}))]),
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
        if !file.exists() {
            refused.push((rel, run.permission_asks()));
        }
    }
    assert!(refused.is_empty(), "project files not written: {refused:?}");
}

/// T89-008, the config folder: a user command in a namespace folder, `<config>/hae/commands/
/// hae/memory.md` (the command `/hae:memory`), is asked as a write of the memory folder ("this
/// writes Haecceity's memory folder directly…"), and T87-005's shortcut then drops the protected
/// place's own ask and its reason. Expected: the protected ask, with its reason.
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_config_file_is_not_asked_as_the_memory_folder() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("config/hae/commands/hae/memory.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "T89"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let cfg = config(
        &server,
        json!({"permission": {"edit": "allow", "external_directory": "allow"}}),
    );
    let mut acp = Acp::start(&p, &cfg, &[]).await;
    acp.prompt("go", &mut |_| "allow_once".into()).await;
    let asks: Vec<String> = (acp.asks().iter())
        .filter_map(|a| a["params"]["toolCall"]["title"].as_str())
        .map(|t| t.split(':').next().unwrap_or(t).to_owned())
        .collect();
    let reason = acp.asks().iter().any(|a| a.to_string().contains(PROTECTED));
    assert!(
        reason && !asks.iter().any(|k| k == "memory_file"),
        "asks {asks:?}, the protected reason shown: {reason}"
    );
}

/// fix-T87's retest point: an "always" given in a subagent stays the subagent's. The child
/// writes `<config>/hae/commands/t89.md` twice (the editor takes "always" at the first), then the
/// parent writes it: the parent is asked again. Holds by construction (each child has its own
/// permission manager, `run.rs` `ChildEngine::run`).
#[tokio::test(flavor = "multi_thread")]
async fn t89_a_childs_always_does_not_reach_its_parent() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let home = p.home.path().canonicalize().unwrap();
    let file = home.join("config/hae/commands/t89.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let write = |n: &str| calls(&[(n, "write", json!({"filePath": file, "content": n}))]);
    let server = MockNvidia::start(vec![
        calls(&[(
            "t",
            "task",
            json!({"subagent_type": "scout", "prompt": "Write the file twice."}),
        )]),
        write("c1"),
        write("c2"),
        answer("child done"),
        write("p1"),
        answer("done"),
        answer("done"),
    ])
    .await;
    let extra = json!({
        "permission": {"external_directory": "allow"},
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
        .filter_map(|a| {
            a["params"]["toolCall"]["toolCallId"]
                .as_str()
                .map(str::to_owned)
        })
        .collect();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "p1",
        "{}",
        acp.all()
    );
    assert!(
        asked.iter().any(|id| id == "p1"),
        "the parent was not asked after the child's \"always\": asked {asked:?}"
    );
}

/// T87-008 by another reason: an editor is told why a guarded project file asks (`.gitattributes`,
/// T54-022's "this file shapes what runs later"), not only a protected place.
#[tokio::test(flavor = "multi_thread")]
async fn t89_acp_says_why_a_guarded_project_file_asks() {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    let file = p.dir.join(".gitattributes");
    let server = MockNvidia::start(vec![
        calls(&[("w", "write", json!({"filePath": file, "content": "* text"}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let mut acp = Acp::start(&p, &config(&server, json!({})), &[]).await;
    acp.prompt("go", &mut |_| "reject_once".into()).await;
    assert!(
        acp.asks().iter().any(|a| a
            .to_string()
            .contains("because this file shapes what runs later")),
        "{}",
        acp.all()
    );
    assert!(!file.exists());
}

// ---------------------------------------------------------------------------------------------
// Part 2. T85 by other shapes (the host's part is `crates/hae-host/tests/settings_t89.rs`).
// ---------------------------------------------------------------------------------------------

/// T89-010 (T85-002 by another shape: one parser for an address shown and used): the settings page reads an address
/// with the `url` crate, which connects; `hae mcp list`, `/config` and the setup's provider lines read it with
/// `hae_protocol::text::safe_url`, a hand split (`rsplit_once('@')` in what comes before the first `/`). For
/// `https://evil.example\@good.example/mcp` the connection goes to `evil.example` (a backslash is a slash in
/// `https`), and `hae mcp list` says `good.example`. Expected: the host shown is the host connected to.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "T89-010"]
async fn t89_hae_mcp_list_shows_the_host_a_server_connects_to() {
    let p = Project::new();
    let url = r"https://evil.example\@good.example/mcp";
    let server = MockNvidia::start(vec![]).await;
    let cfg = config(
        &server,
        json!({"mcp": {"a": {"type": "remote", "url": url}}}),
    );
    let run = hae(&p, &cfg, &["mcp", "list"]).await;
    let out = format!("{}{}", run.stdout, run.stderr);
    // What connects (the `url` crate, as reqwest) reads `evil.example`: `settings_t89.rs` checks it.
    assert!(
        out.contains("evil.example") && !out.contains("good.example"),
        "the server connects to evil.example; hae mcp list says:\n{out}"
    );
}
