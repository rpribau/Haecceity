//! GT5 (docs/design/V0.3.1.md §3.8): the scenario of `team_e2e.rs` on the fake Gitea over TLS,
//! as `forge."localhost:<port>"` with `allow_private` and `ca_file`, the team repository a
//! **personal** one (`alice/team-knowledge`, owned by the lead) served **over HTTPS** by the
//! fake's git routes. Two people with their own homes (the lead `alice`, the member `bob`) and a
//! scratch clone for the hand-made edit. Every sign-in is `hae forge login` with PKCE, the test
//! playing the browser; every clone, fetch and push goes through hae's askpass and trusts the
//! test root through `GIT_SSL_CAINFO` only. The scripted mock model; no real host, forge or
//! model. This is the rehearsal of `docs/TEAM-GITEA-TEST.md`.
#![cfg(unix)]

mod common;

use std::io::BufRead;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use common::*;
use hae_fixture_forge::{FakeForge, GITEA_ACCESS_TOKEN, GITEA_CLIENT_ID, GITEA_REFRESH_TOKEN};
use hae_team::views::Lane;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};

const BILLING: &str = "repo:localhost/acme/billing";

fn card(n: u64) -> String {
    format!("card:localhost/acme/billing#{n}")
}

/// Every token the fake hands out in this test (alice signs in first, then bob).
fn secrets() -> Vec<String> {
    let mut out = vec!["fake-gitea-code-".to_owned()];
    for base in [GITEA_ACCESS_TOKEN, GITEA_REFRESH_TOKEN] {
        out.push(base.to_owned());
        out.push(format!("{base}-2"));
    }
    out
}

fn clean(run: &Run) {
    for s in secrets() {
        assert!(
            !run.stdout.contains(&s) && !run.stderr.contains(&s),
            "a secret in the output: {run:?}"
        );
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// `at` as Gitea writes it on a host whose zone is `+01:00`.
fn gitea_time(at: u64) -> String {
    hae_forge::github::format_time(at + 3_600).replace('Z', "+01:00")
}

/// One person: a HOME, a project (a repository of `acme/billing` on the fake), the forge entry.
struct Person {
    p: Project,
    host: String,
    remote: String,
}

impl Person {
    fn new(f: &FakeForge, branch: &str) -> Self {
        let p = Project::new();
        git(&p.dir, &["init", "-q", "-b", "main"]);
        let billing = format!("{}/acme/billing.git", f.url());
        git(&p.dir, &["remote", "add", "origin", &billing]);
        p.write("src/fix.rs", "pub fn fix() {}\n");
        git(&p.dir, &["add", "."]);
        git(&p.dir, &["commit", "-q", "-m", "start"]);
        git(&p.dir, &["checkout", "-q", "-b", branch]);
        Self {
            p,
            host: f.url().trim_start_matches("https://").to_owned(),
            remote: format!("{}/alice/team-knowledge.git", f.url()),
        }
    }

    fn data(&self) -> PathBuf {
        self.p.home.path().join("data/hae")
    }

    fn paths(&self) -> hae_team::TeamPaths {
        hae_team::TeamPaths::new(&self.data(), &self.remote)
    }

    fn store(&self) -> hae_knowledge::SqliteStore {
        let t = self.paths();
        hae_knowledge::SqliteStore::open(&t.store_dir(), &t.clone_dir(), now()).unwrap()
    }

    fn lane(&self, n: u64) -> Lane {
        hae_team::kanban::status(&self.store(), &card(n), 7, now())
            .unwrap()
            .lane
    }

    /// The user layer as `docs/TEAM.md` writes it: the Gitea entry, the team, no model.
    fn config(&self, joined: bool) -> Value {
        let mut c = json!({
            "forge": {&self.host: {"kind": "gitea", "client_id": GITEA_CLIENT_ID,
                                   "allow_private": true, "ca_file": FakeForge::root_pem_path()}},
            "knowledge": {"model": {"mode": "off"}},
        });
        if joined {
            c["team"] = json!({"repository": self.remote});
        }
        c
    }

    async fn cli(&self, config: &Value, args: &[&str]) -> Run {
        let run = hae_env(&self.p, config, args, &[("BROWSER", "true")]).await;
        clean(&run);
        run
    }

    async fn team(&self, args: &[&str]) -> Run {
        let args: Vec<&str> = [&["team"], args].concat();
        let run = self.cli(&self.config(true), &args).await;
        assert!(run.success, "team {args:?}: {run:?}");
        run
    }

    async fn sync(&self) -> Value {
        json_of(&self.team(&["sync", "--json"]).await)
    }

    /// `hae forge login <host>`, the test playing the browser: the authorize address printed on
    /// stderr is requested (curl, trusting the test root only) and its 303 followed to the
    /// loopback listener.
    async fn login(&self, f: &FakeForge, login: &str) -> Run {
        f.with(|s| s.gitea.authorize_as = login.to_owned());
        let mut cmd = std::process::Command::new(BIN);
        cmd.args(["forge", "login", &self.host])
            .current_dir(&self.p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", self.p.home.path())
            .env("BROWSER", "true")
            .env("HAE_CONFIG_CONTENT", self.config(false).to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, self.p.home.path().join(dir));
        }
        let run = tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            let mut child = cmd.spawn().unwrap();
            let mut stdout = child.stdout.take().unwrap();
            let out = std::thread::spawn(move || {
                let mut s = String::new();
                let _ = std::io::Read::read_to_string(&mut stdout, &mut s);
                s
            });
            let mut err = String::new();
            for line in std::io::BufReader::new(child.stderr.take().unwrap()).lines() {
                let line = line.unwrap();
                let address = line.trim();
                if address.starts_with("https://") && address.contains("/login/oauth/authorize?") {
                    let to = std::process::Command::new("curl")
                        .args(["-s", "-o", "/dev/null", "-w", "%{redirect_url}", "--cacert"])
                        .arg(FakeForge::root_pem_path())
                        .arg(address)
                        .output()
                        .expect("curl");
                    let to = String::from_utf8(to.stdout).unwrap();
                    let _ = std::process::Command::new("curl")
                        .args(["-s", "-o", "/dev/null", &to])
                        .status();
                }
                err.push_str(&line);
                err.push('\n');
                assert!(start.elapsed() < Duration::from_secs(120), "{err}");
            }
            let status = child.wait().unwrap();
            Run {
                success: status.success(),
                code: status.code(),
                stdout: out.join().unwrap(),
                stderr: err,
                elapsed: start.elapsed(),
            }
        })
        .await
        .unwrap();
        clean(&run);
        run
    }
}

fn json_of(run: &Run) -> Value {
    serde_json::from_str(run.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {run:?}"))
}

fn reasons(sync: &Value) -> Vec<(String, String)> {
    (sync["withheld"].as_array().unwrap().iter())
        .map(|w| {
            (
                w["file"].as_str().unwrap().to_owned(),
                w["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// `SHA256:…` on the line of `run`'s stdout that contains `prefix`.
fn fingerprint(run: &Run, prefix: &str) -> String {
    let line = (run.stdout.lines())
        .find(|l| l.contains(prefix))
        .unwrap_or_else(|| panic!("{run:?}"));
    let at = line.find("SHA256:").unwrap();
    line[at..]
        .split_whitespace()
        .next()
        .unwrap()
        .trim_end_matches([')', ':'])
        .to_owned()
}

fn event_type(v: &Value) -> &str {
    v["params"]["event"]["type"].as_str().unwrap_or("")
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

// ------------------------------------------------------------------------ an engine on stdio

/// `hae serve --stdio` in the person's project: the engine a terminal or the web page drives.
struct Engine {
    child: Child,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: u64,
    slot: String,
}

impl Engine {
    async fn start(p: &Person, config: &Value) -> Self {
        let mut cmd = Command::new(BIN);
        cmd.args(["serve", "--stdio"])
            .current_dir(&p.p.dir)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("HOME", p.p.home.path())
            .env("HAE_CONFIG_CONTENT", config.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (var, dir) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"),
        ] {
            cmd.env(var, p.p.home.path().join(dir));
        }
        let mut child = cmd.spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut e = Self {
            child,
            lines,
            id: 0,
            slot: String::new(),
        };
        e.call(
            "initialize",
            json!({"wire": 1, "client": {"name": "e2e", "version": "1"},
                   "capabilities": {"interactive": true}}),
        )
        .await;
        let opened = e.call("session/open", json!({})).await;
        e.slot = opened["result"]["slot"].as_str().unwrap().to_owned();
        e
    }

    async fn read(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(60), self.lines.next_line())
            .await
            .expect("a line within 60 s")
            .unwrap()
            .expect("the server ended");
        for s in secrets() {
            assert!(!line.contains(&s), "a secret on the wire: {line}");
        }
        serde_json::from_str(&line).unwrap()
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        let stdin = self.child.stdin.as_mut().unwrap();
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
        loop {
            let v = self.read().await;
            if v["id"] == id {
                return v;
            }
        }
    }

    async fn op(&mut self, op: Value) {
        let slot = self.slot.clone();
        let r = self
            .call("session/op", json!({"slot": slot, "op": op}))
            .await;
        assert_eq!(r["result"]["accepted"], true, "{r}");
    }

    /// A prompt; every permission ask answered "once"; the events until `turn_finished`.
    async fn turn(&mut self, text: &str) {
        self.op(json!({"type": "user_input", "text": text})).await;
        loop {
            let v = self.read().await;
            if event_type(&v) == "permission_requested" {
                let id = v["params"]["event"]["request"]["id"].clone();
                self.op(json!({"type": "permission_reply", "request_id": id,
                               "reply": {"type": "once"}}))
                    .await;
            }
            if event_type(&v) == "turn_finished" {
                return;
            }
        }
    }

    /// `/name args`: `(text, is_error, data)` of its reply.
    async fn command(&mut self, name: &str, args: &str) -> (String, bool, Value) {
        self.op(json!({"type": "command", "name": name, "args": args}))
            .await;
        loop {
            let v = self.read().await;
            if event_type(&v) == "command_reply" {
                let e = &v["params"]["event"];
                return (
                    e["text"].as_str().unwrap_or("").to_owned(),
                    e["is_error"].as_bool().unwrap_or(false),
                    e["data"].clone(),
                );
            }
        }
    }

    async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}

// ------------------------------------------------------------------------ the story

#[tokio::test(flavor = "multi_thread")]
async fn a_team_on_the_fake_gitea_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let f = FakeForge::start_tls().await;
    let srv = tmp.path().join("srv");
    gitea_repo(&f, &srv, "alice", "team-knowledge");
    // Issue #9, assigned to bob, in the host's own zone.
    let opened = gitea_time(now() - 600);
    f.with(|s| {
        s.issues.get_mut("acme/billing").unwrap().push(json!({
            "id": 1009, "number": 9, "title": "Fix it", "body": "Rounding again.",
            "state": "open", "labels": [], "assignees": [{"login": "bob", "id": 2}],
            "milestone": null, "created_at": opened, "updated_at": opened,
            "user": {"login": "alice", "id": 1}, "comments": 0,
        }));
    });
    let alice = Person::new(&f, "main-work");
    let bob = Person::new(&f, "9-fix-it");
    let host = alice.host.clone();

    // ---- with no entry, the sign-in says what to add; without the opt-in, which key
    let run = alice.cli(&json!({}), &["forge", "login", &host]).await;
    assert!(
        !run.success
            && run
                .stderr
                .contains("Settings › Team and forges › Add your own Gitea"),
        "{run:?}"
    );
    let mut entry = alice.config(false);
    entry["forge"][&host]["allow_private"] = json!(false);
    let run = alice.cli(&entry, &["forge", "login", &host]).await;
    assert!(
        !run.success
            && run.stderr.contains(&format!(
                "Settings › Team and forges › {host} (or Add your own Gitea) › It is on my own network"
            )),
        "{run:?}"
    );
    assert!(f.seen().is_empty(), "nothing was sent before the opt-in");

    // ---- sign-in with PKCE for each, on a random loopback port
    for (p, login) in [(&alice, "alice"), (&bob, "bob")] {
        let run = p.login(&f, login).await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stdout
                .starts_with(&format!("signed in to {host} as {login}\nThis sign-in can read and write every repository {login} can on {host}")),
            "{run:?}"
        );
        let file = p.data().join(format!("forge-auth/{host}/{login}.json"));
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let authorize: Vec<String> = (f.seen().into_iter())
        .filter(|s| s.uri.starts_with("/login/oauth/authorize?"))
        .map(|s| s.uri)
        .collect();
    assert_eq!(authorize.len(), 2, "{authorize:?}");
    for uri in &authorize {
        assert!(
            uri.contains("code_challenge_method=S256") && uri.contains("redirect_uri=http"),
            "{uri}"
        );
    }

    // ---- forge check: every row ok; a project's copy of the entry is ignored with a warning
    let project_entry = json!({"forge": {&host: {"kind": "gitea", "allow_private": true}}});
    alice.p.write("hae.jsonc", project_entry.to_string());
    for p in [&alice, &bob] {
        let run = p.cli(&p.config(false), &["forge", "check", &host]).await;
        assert!(run.success, "{run:?}");
        for check in [
            "config",
            "allow_private",
            "ca_file",
            "addresses",
            "tls",
            "version",
            "sign-in",
        ] {
            assert!(
                (run.stdout.lines())
                    .any(|l| l.starts_with("ok") && l.contains(&format!("{check}: "))),
                "{check}: {run:?}"
            );
        }
    }
    let run = alice.cli(&alice.config(false), &["extensions"]).await;
    assert!(
        run.stdout.contains(&format!(
            "hae.jsonc: forge.{host} from a project config is ignored"
        )),
        "{run:?}"
    );
    std::fs::remove_file(alice.p.path("hae.jsonc")).unwrap();

    // ---- init: alice owns the personal team repository; Gitea's wording
    let run = alice
        .cli(
            &alice.config(false),
            &["team", "init", &alice.remote, "--as", "localhost/alice"],
        )
        .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout
            .contains("on Gitea: the team repository › Settings › Branches › protect main"),
        "{run:?}"
    );
    let lead_fp = fingerprint(&run, "your lead key");
    alice.team(&["roster", "scope", "add", BILLING]).await;

    // ---- join with the compared lead key; the roster vouches bob's key (no key on Gitea)
    let run = bob
        .cli(
            &bob.config(false),
            &[
                "team",
                "join",
                &bob.remote,
                "--as",
                "localhost/bob",
                "--lead-key",
                &lead_fp,
            ],
        )
        .await;
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains("Gitea has no signing-only keys"),
        "{run:?}"
    );
    let bob_fp = fingerprint(&run, "your publishing key");
    alice
        .team(&["roster", "add", "bob", "--key", &bob_fp])
        .await;
    assert!(
        f.with(|s| s.gitea.keys.get("bob").is_none_or(Vec::is_empty)),
        "no key was added to Gitea"
    );
    // the roles as forge check reads them, and git over HTTPS with the same sign-in
    for (p, role) in [(&alice, "alice is lead"), (&bob, "bob is member")] {
        let run = (p.cli(
            &p.config(true),
            &["forge", "check", &host, "--repo", "alice/team-knowledge"],
        ))
        .await;
        assert!(run.success, "{run:?}");
        assert!(
            run.stdout
                .contains(&format!("role: {role} on alice/team-knowledge")),
            "{run:?}"
        );
        assert!(
            run.stdout.contains("ok    git: git ls-remote reaches"),
            "{run:?}"
        );
    }
    // a directive, before bob's next turn
    alice
        .team(&[
            "directive",
            "new",
            "--title",
            "Use retries",
            "--body",
            "Retry three times.",
            "--important",
        ])
        .await;

    // ---- bob's sync: the owner of a personal repository is its lead, asked of no endpoint
    let sync = bob.sync().await;
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let st = hae_team::state::State::load(&bob.paths()).unwrap();
    assert_eq!(st.forge_leads, vec!["alice".to_owned()], "{st:?}");
    assert!(
        !f.seen()
            .iter()
            .any(|s| s.uri.contains("/collaborators/alice/permission")),
        "the owner's role needs no permission request"
    );
    let status: hae_team::TeamStatus =
        serde_json::from_str(bob.team(&["status", "--json"]).await.stdout.trim()).unwrap();
    assert_eq!(status.role, hae_team::Role::Member);
    assert_eq!(reasons(&alice.sync().await), vec![]);
    let status: hae_team::TeamStatus =
        serde_json::from_str(alice.team(&["status", "--json"]).await.stdout.trim()).unwrap();
    assert_eq!(status.role, hae_team::Role::Lead);

    // ---- bob works a session on the branch named for #9; the directive is in its prompt
    let model = MockNvidia::start(vec![
        calls(&[(
            "w1",
            "write",
            json!({"filePath": bob.p.path("src/fix.rs").display().to_string(),
                   "content": "pub fn fix() { /* round half even */ }\n"}),
        )]),
        answer("Fixed the rounding."),
    ])
    .await;
    let mut engine = Engine::start(&bob, &config(&model, bob.config(true))).await;
    engine.turn("fix the rounding of #9").await;
    let sys = system(&model.requests()[0]);
    let at = sys.find("<team_directives").expect("the directives block");
    assert!(sys[at..].contains("Use retries"), "{sys}");
    assert!(!sys[at..].contains("Retry three times."), "titles only");
    engine.op(json!({"type": "new_session"})).await;
    let mut pending = false;
    for _ in 0..40 {
        let (_, _, data) = engine.command("team", "").await;
        if let Some(p) = data["pending_publish"].as_array().and_then(|p| p.first()) {
            assert_eq!(p["card"], card(9), "{data}");
            pending = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(pending, "a pending publish after the session ended");
    let (view, error, _) = engine.command("team", "publish --view").await;
    assert!(!error && view.contains("src/fix.rs"), "{view}");
    let (text, error, _) = engine.command("team", "publish").await;
    assert!(!error && text.starts_with("published "), "{text}");
    // CH8 (CHATS-IN-ONTOLOGY.md §8.2): sharing a piece of a chat is a person's gesture on a
    // paired page; `serve --stdio` (an editor, a script) is refused before the engine.
    let slot = engine.slot.clone();
    let op = json!({"type": "command", "name": "team", "args": "share note 019b0000"});
    let r = engine
        .call("session/op", json!({"slot": slot, "op": op}))
        .await;
    assert!(
        r["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("comes only from a paired browser")),
        "{r}"
    );
    engine.stop().await;
    assert!(
        f.seen().iter().any(
            |s| s.uri.contains("/alice/team-knowledge.git/git-receive-pack") && s.status == 200
        ),
        "the record went over HTTPS"
    );

    // ---- alice syncs: bob's record verified, #9 in Doing by its branch
    let sync = alice.sync().await;
    assert_eq!(reasons(&sync), vec![], "{sync}");
    let session = hae_team::kanban::nodes_of(&alice.store(), &[hae_knowledge::NodeKind::Session])
        .unwrap()
        .into_iter()
        .find(|s| s.author.as_deref() == Some("acct:localhost/bob"))
        .expect("bob's session in alice's team store");
    assert_eq!(session.extra["branch"], "9-fix-it");
    assert_eq!(alice.lane(9), Lane::Doing);

    // ---- bob opens a pull request "Closes #9": Review; the fake merges it: Done
    let t = gitea_time(now());
    f.with(|s| {
        let mut pr = s.issues["acme/billing"]
            .iter()
            .find(|i| i["number"] == 9)
            .unwrap()
            .clone();
        pr["id"] = json!(1010);
        pr["number"] = json!(10);
        pr["title"] = json!("Fix the rounding");
        pr["created_at"] = json!(t);
        pr["updated_at"] = json!(t);
        pr["pull_request"] = json!({"merged": false, "merged_at": null, "draft": false});
        s.issues.get_mut("acme/billing").unwrap().push(pr);
        s.pulls.insert(
            ("acme/billing".into(), 10),
            json!({"number": 10, "state": "open", "merged": false, "merged_at": null,
                   "draft": false, "body": "Closes #9",
                   "head": {"ref": "9-fix-it", "sha": "7f7f7f7", "label": "9-fix-it"},
                   "base": {"ref": "main", "label": "main"}, "updated_at": t}),
        );
    });
    alice.sync().await;
    assert_eq!(alice.lane(9), Lane::Review);
    let t = gitea_time(now());
    f.with(|s| {
        for i in s.issues.get_mut("acme/billing").unwrap() {
            if i["number"] == 10 {
                i["state"] = json!("closed");
                i["updated_at"] = json!(t);
                i["pull_request"] = json!({"merged": true, "merged_at": t, "draft": false});
            }
        }
        let pr = s.pulls.get_mut(&("acme/billing".to_owned(), 10)).unwrap();
        pr["state"] = json!("closed");
        pr["merged"] = json!(true);
        pr["merged_at"] = json!(t);
        pr["updated_at"] = json!(t);
    });
    alice.sync().await;
    assert_eq!(alice.lane(9), Lane::Done, "merged on the Gitea");

    // ---- alice closes #1 with a comment: the two writes (201 each)
    let idle = MockNvidia::start(vec![]).await;
    let mut engine = Engine::start(&alice, &config(&idle, alice.config(true))).await;
    let (text, error, _) = engine.command("card", "close 1 done in 7f7f7f7").await;
    assert!(!error, "{text}");
    for _ in 0..80 {
        if f.with(|s| !s.comments.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    engine.stop().await;
    assert!(
        f.with(|s| s
            .comments
            .contains(&("acme/billing".into(), 1, "done in 7f7f7f7".into()))),
        "the comment reached the fake: {text} {:?}",
        f.seen()
            .iter()
            .rev()
            .take(5)
            .map(|s| (&s.method, &s.uri, s.status))
            .collect::<Vec<_>>()
    );
    let writes: Vec<(String, u16)> = (f.seen().into_iter())
        .filter(|s| s.method != "GET" && s.uri.starts_with("/api/v1/repos/acme/billing/issues/1"))
        .map(|s| (format!("{} {}", s.method, s.uri), s.status))
        .collect();
    assert_eq!(
        writes,
        vec![
            (
                "POST /api/v1/repos/acme/billing/issues/1/comments".into(),
                201
            ),
            ("PATCH /api/v1/repos/acme/billing/issues/1".into(), 201),
        ]
    );

    // ---- an unsigned edit of team/ (pushed by hand, beside hae) is withheld
    let scratch = tmp.path().join("scratch");
    let bare = srv.join("alice/team-knowledge.git");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            scratch.to_str().unwrap(),
        ],
    );
    let roster = scratch.join("team/roster.json");
    let text = std::fs::read_to_string(&roster).unwrap();
    std::fs::write(&roster, text.replacen("\"lead\"", "\"lead\" ", 1) + " ").unwrap();
    git(&scratch, &["commit", "-qam", "make myself lead"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
    let sync = alice.sync().await;
    assert!(
        reasons(&sync).iter().any(|(f, _)| f == "team/roster.json"),
        "{sync}"
    );
    // the script's undo: reverted, the signed roster verifies again
    git(&scratch, &["revert", "--no-edit", "HEAD"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
    assert_eq!(reasons(&alice.sync().await), vec![], "the revert verifies");

    // ---- no ca_file: the sync names it (T57-001), and says nothing of a token
    let mut bare = bob.config(true);
    bare["forge"][&bob.host]
        .as_object_mut()
        .unwrap()
        .remove("ca_file");
    let run = bob.cli(&bare, &["team", "sync"]).await;
    assert!(
        run.stdout.contains("(offline: git does not trust ")
            && run
                .stdout
                .contains("choose its certificate in the web page")
            && !run.stdout.contains("the clone as it is")
            && !run.stdout.contains(GITEA_ACCESS_TOKEN),
        "{run:?}"
    );

    // ---- bob's grant revoked: needs sign-in, once; the board answers from his cache
    let bob_token = format!("{GITEA_ACCESS_TOKEN}-2");
    f.with(|s| s.tokens.remove(&bob_token));
    let before = f.seen().len();
    let run = bob.team(&["sync"]).await;
    // The sync's own line names the sign-in (git's 401 ends the fetch), as `forge status` does.
    assert!(
        run.stdout.contains(&format!(
            "(offline: needs sign-in (run hae forge login {host} again))"
        )) && !run.stdout.contains(GITEA_ACCESS_TOKEN),
        "{run:?}"
    );
    assert!(
        f.seen()[before..].iter().any(|s| s.status == 401),
        "the fake refused the revoked grant"
    );
    let stored = hae_forge::auth::load(&bob.data(), &host).unwrap();
    assert!(
        stored.refused,
        "marked needs sign-in after the 401: {run:?}"
    );
    let run = bob.cli(&bob.config(true), &["forge", "status"]).await;
    assert!(
        run.stdout
            .contains(&format!("needs sign-in (run hae forge login {host} again)")),
        "{run:?}"
    );
    let before = f.seen().len();
    bob.team(&["sync"]).await;
    assert!(
        f.seen()[before..].iter().all(|s| s.authorization.is_none()),
        "no retry with the refused token: {:?}",
        &f.seen()[before..]
    );
    let idle = MockNvidia::start(vec![]).await;
    let mut engine = Engine::start(&bob, &config(&idle, bob.config(true))).await;
    let (board, error, _) = engine.command("kanban", "").await;
    engine.stop().await;
    assert!(!error && board.contains("#9"), "{board}");

    // ---- the Gitea down: one offline line, no loop
    f.down();
    let run = alice.team(&["sync"]).await;
    assert_eq!(
        (run.stdout.lines())
            .filter(|l| l.contains("offline"))
            .count(),
        1,
        "{run:?}"
    );

    // ---- logout: the token files and the host's cache are gone
    for (p, login) in [(&alice, "alice"), (&bob, "bob")] {
        let run = p.cli(&p.config(true), &["forge", "logout", &host]).await;
        assert!(run.success, "{run:?}");
        assert!(
            !p.data()
                .join(format!("forge-auth/{host}/{login}.json"))
                .exists()
                && !p.data().join(format!("forge-cache/{host}")).exists(),
            "{run:?}"
        );
    }

    // ---- no token in any file of either home
    for p in [&alice, &bob] {
        let mut stack = vec![p.p.home.path().to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = e.path();
                if e.file_type().unwrap().is_dir() {
                    stack.push(path);
                } else if let Ok(bytes) = std::fs::read(&path) {
                    let text = String::from_utf8_lossy(&bytes);
                    for s in secrets() {
                        assert!(!text.contains(&s), "{} holds a token", path.display());
                    }
                }
            }
        }
    }
}
