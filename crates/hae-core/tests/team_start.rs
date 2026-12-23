//! TS1 (docs/design/V0.3.1.md §12): a team started and joined from the engine's `/team` verbs,
//! against the fake Gitea over TLS (`forge."localhost:<port>"`) and the fake GitHub (through
//! `HAE_FORGE_TEST_URL`). The team repository is a bare `file://` repository reached through
//! `url.<base>.insteadOf` in `$HOME/.gitconfig` (as in `hae/tests/team_e2e.rs`); several
//! people, each with their own data folder, user config and token file. Each scenario runs in a
//! child of this binary whose HOME, XDG folders and git config are a temporary folder (unsafe
//! code is forbidden: no `set_var`). No real forge, host or model.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use hae_core::EngineHandle;
use hae_fixture_forge::{ALICE_TOKEN, BOB_TOKEN, FakeForge, GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN};
use hae_protocol::{AgentEvent, Op};
use hae_tools::ToolRegistry;
use serde_json::{Value, json};

const ROOT: &str = "HAE_TS1_ROOT";
const PORT: &str = "HAE_TS1_PORT";

/// Runs `test` in a child of this binary with every home folder under a temporary one.
fn in_child(test: &str, env: &[(&str, String)]) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    // The team clone's git reads the person's global config from HOME only (`safe_git`'s team
    // scope drops `GIT_CONFIG_GLOBAL`).
    // Any https git would send goes to a closed loopback port: nothing reaches a real forge.
    std::fs::write(
        home.join(".gitconfig"),
        "[http]\n\tproxy = http://127.0.0.1:9\n",
    )
    .unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(ROOT, &root)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env_remove("GIT_CONFIG_GLOBAL")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove(hae_forge::TEST_URL_ENV)
        .env_remove(hae_protocol::UNDER_SESSION);
    for (k, v) in env {
        child.env(k, v);
    }
    let out = child.output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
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

/// An empty bare repository at `bare`, and `url` mapped to it in the global git config.
fn bare_at(root: &Path, bare: &Path, url: &str) {
    let _ = std::fs::remove_dir_all(bare);
    std::fs::create_dir_all(bare).unwrap();
    git(bare, &["init", "--bare", "-q", "-b", "main"]);
    let config = root.join("home/.gitconfig");
    let mut text = std::fs::read_to_string(&config).unwrap();
    let line = format!("[url \"file://{}\"]\n\tinsteadOf = {url}\n", bare.display());
    if !text.contains(&line) {
        text.push_str(&line);
        std::fs::write(&config, text).unwrap();
    }
}

/// The files at the bare repository's `main`, or none.
fn files(bare: &Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .args(["ls-tree", "-r", "--name-only", "main"])
        .current_dir(bare)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// One person: a data folder, a user config, a project (`origin` = `project_remote`, two
/// authors), a token file for `entry`.
struct Person {
    dir: PathBuf,
    config: Value,
}

impl Person {
    fn new(
        root: &Path,
        name: &str,
        entry: &str,
        token: &str,
        project_remote: &str,
        config: Value,
    ) -> Self {
        let dir = root.join(name);
        let project = dir.join("project");
        std::fs::create_dir_all(&project).unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        git(&project, &["remote", "add", "origin", project_remote]);
        for (author, day) in [("Ann Author", "2026-12-01"), ("Bo Builder", "2026-12-19")] {
            let out = std::process::Command::new("git")
                .args([
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "work",
                ])
                .current_dir(&project)
                .env("GIT_AUTHOR_NAME", author)
                .env("GIT_AUTHOR_EMAIL", "hidden.address@example.com")
                .env("GIT_COMMITTER_NAME", "c")
                .env("GIT_COMMITTER_EMAIL", "c@example.com")
                .env("GIT_AUTHOR_DATE", format!("{day}T10:00:00Z"))
                .output()
                .unwrap();
            assert!(out.status.success());
        }
        let user = dir.join("user");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(user.join("hae.jsonc"), "{}\n").unwrap();
        let stored = hae_forge::auth::stored(
            entry,
            name,
            serde_json::from_value(json!({"access_token": token})).unwrap(),
            now(),
        );
        hae_forge::auth::save(&dir, &stored).unwrap();
        Self { dir, config }
    }

    fn user_file(&self) -> PathBuf {
        self.dir.join("user/hae.jsonc")
    }

    /// An engine for this person (`person`: the TUI's or a paired page's).
    async fn engine(&self, person: bool) -> EngineHandle {
        self.engine_with(person, self.config.clone()).await
    }

    async fn engine_with(&self, person: bool, config: Value) -> EngineHandle {
        let provider = ScriptedProvider::new(vec![]);
        let mut deps = deps(&self.dir, provider, ToolRegistry::with_builtins(), config);
        deps.config.user_dir = Some(self.dir.join("user"));
        deps.trust_screen = person;
        deps.config_write = person;
        let mut handle = hae_core::spawn(deps);
        match recv(&mut handle).await {
            AgentEvent::SessionStarted { .. } => {}
            other => panic!("{other:?}"),
        }
        handle
    }
}

/// `/team <args>`: `(text, is_error, data)`; no reply ever holds one of `secrets`.
async fn team(h: &mut EngineHandle, args: &str, secrets: &[&str]) -> (String, bool, Value) {
    h.ops
        .send(Op::Command {
            name: "team".into(),
            args: args.into(),
        })
        .await
        .unwrap();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(60), h.events.recv())
            .await
            .expect("a reply")
            .expect("the engine");
        let shown = serde_json::to_string(&event).unwrap();
        for s in secrets {
            assert!(!shown.contains(s), "a token in {shown}");
        }
        if let AgentEvent::CommandReply {
            text,
            is_error,
            data,
            ..
        } = event
        {
            assert!(
                !shown.contains("example.com"),
                "an e-mail address in {shown}"
            );
            return (text, is_error, data);
        }
    }
}

/// Look, then confirm: the plan's data and the confirm's.
async fn look_and_confirm(
    h: &mut EngineHandle,
    verb: &str,
    remote: &str,
    secrets: &[&str],
) -> (Value, Value) {
    let (text, error, plan) = team(h, &format!("{verb} {remote} --plan"), secrets).await;
    assert!(!error, "{text}");
    let hash = plan["plan"]["hash"]
        .as_str()
        .unwrap_or_else(|| panic!("{plan}"))
        .to_owned();
    let (text, error, done) = team(h, &format!("{verb} {remote} --confirm {hash}"), secrets).await;
    assert!(!error, "{text}");
    (plan, done)
}

#[test]
fn start_and_join_on_the_fake_gitea() {
    in_child("gitea_scenario", &[]);
}

#[test]
fn start_and_join_on_the_fake_github() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    in_child(
        "github_scenario",
        &[
            (hae_forge::TEST_URL_ENV, format!("http://127.0.0.1:{port}")),
            (PORT, port.to_string()),
        ],
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn gitea_scenario() {
    let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
        return;
    };
    let f = FakeForge::start_tls().await;
    let entry = f.url().trim_start_matches("https://").to_owned();
    const CAROL: &str = "fake-gitea-carol-token-0123";
    const DAVE: &str = "fake-gitea-dave-token-0123";
    const ERIN: &str = "fake-gitea-erin-token-0123";
    f.with(|s| {
        for (login, token, role) in [("carol", CAROL, "write"), ("dave", DAVE, "read"), ("erin", ERIN, "write")] {
            s.tokens.insert(token.into(), login.into());
            s.users.insert(login.into(), json!({"id": 9, "login": login, "username": login, "full_name": "", "email": format!("{login}@noreply.example.com")}));
            s.roles.insert(("alice/team-knowledge".into(), login.into()), role.into());
        }
    });
    let secrets = [GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN, CAROL, DAVE, ERIN];
    let remote = format!("{}/alice/team-knowledge.git", f.url());
    let bare = root.join("team.git");
    bare_at(&root, &bare, &remote);
    let project = format!("{}/acme/billing.git", f.url());
    let config = json!({"forge": {&entry: {"kind": "gitea", "allow_private": true,
                        "ca_file": FakeForge::root_pem_path()}}});
    let alice = Person::new(
        &root,
        "alice",
        &entry,
        GITEA_ALICE_TOKEN,
        &project,
        config.clone(),
    );
    let mut a = alice.engine(true).await;

    // The start data is local: no request reaches the forge.
    let before = f.seen().len();
    let (text, error, data) = team(&mut a, "", &secrets).await;
    assert!(!error && text.starts_with("no team yet"), "{text}");
    assert_eq!(f.seen().len(), before, "no forge request for /team");
    let start = &data["start"];
    assert_eq!(start["state"], "ready", "{data}");
    assert_eq!(start["kind"], "gitea");
    assert_eq!(start["repository"], "localhost/acme/billing");
    assert_eq!(start["signed_in"]["account"], "acct:localhost/alice");
    assert_eq!(
        start["suggested"],
        format!("https://{entry}/acme/team-knowledge")
    );
    assert_eq!(
        start["new_repository"],
        format!("https://{entry}/repo/create")
    );
    assert_eq!(start["sign_in"], format!("hae forge login {entry}"));
    let names: Vec<&str> = (start["authors"]["people"].as_array().unwrap().iter())
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Bo Builder", "Ann Author"]);
    assert_eq!(start["authors"]["people"][0]["last"], "2026-12-19");

    // The gate: no person at the engine, no plan and no write.
    let mut headless = alice.engine(false).await;
    for args in [
        format!("start {remote} --plan"),
        format!("join {remote} --confirm sha256:00"),
    ] {
        let (text, error, _) = team(&mut headless, &args, &secrets).await;
        assert!(error && text.contains("only a person can use it"), "{text}");
    }
    assert!(!alice.dir.join("team").exists(), "nothing on this machine");

    // Look: an empty repository, alice owns it.
    let (text, error, plan) = team(&mut a, &format!("start {remote} --plan"), &secrets).await;
    assert!(!error, "{text}");
    let p = &plan["plan"];
    assert_eq!(
        (&p["found"], &p["role"]),
        (&json!("empty"), &json!("admin")),
        "{p}"
    );
    assert_eq!(p["scope"], json!(["repo:localhost/acme/billing"]));
    let places: Vec<&str> = p["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["where"].as_str().unwrap())
        .collect();
    assert_eq!(places, ["machine", "machine", "forge", "config"]);
    assert!(p["blocked"].is_null() && p["hash"].as_str().unwrap().starts_with("sha256:"));
    let hash = p["hash"].as_str().unwrap().to_owned();

    // The repository changes between the plan and the confirm: refused, nothing pushed.
    let scratch = root.join("scratch");
    git(
        &root,
        &[
            "clone",
            "-q",
            &format!("file://{}", bare.display()),
            scratch.to_str().unwrap(),
        ],
    );
    std::fs::write(scratch.join("notes.md"), "x\n").unwrap();
    git(&scratch, &["add", "."]);
    git(&scratch, &["commit", "-q", "-m", "other"]);
    git(&scratch, &["push", "-q", "origin", "HEAD:main"]);
    let (_, error, data) = team(
        &mut a,
        &format!("start {remote} --confirm {hash}"),
        &secrets,
    )
    .await;
    assert!(!error);
    assert_eq!(data["refused"]["reason"], "stale_plan", "{data}");
    assert_eq!(files(&bare), ["notes.md"]);
    let (_, _, plan) = team(&mut a, &format!("start {remote} --plan"), &secrets).await;
    assert_eq!(plan["plan"]["found"], "not_empty");
    assert_eq!(plan["plan"]["blocked"]["reason"], "not_empty");
    bare_at(&root, &bare, &remote);

    // The forge refuses the push: nothing there, the config byte for byte as it was.
    let hook = bare.join("hooks/pre-receive");
    std::fs::write(
        &hook,
        "#!/bin/sh\necho 'remote words gta_PLANTED' >&2\nexit 1\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (_, done) = look_and_confirm(&mut a, "start", &remote, &secrets).await;
    assert_eq!(done["refused"]["reason"], "push_refused", "{done}");
    assert!(
        !done.to_string().contains("gta_PLANTED"),
        "the forge's words: {done}"
    );
    assert_eq!(std::fs::read_to_string(alice.user_file()).unwrap(), "{}\n");
    assert!(files(&bare).is_empty());
    // T59-002: a refused start deleted its copy: the text must not say it stays.
    let text = done["refused"]["text"].as_str().unwrap();
    assert!(
        text.contains("the key stays") && !text.contains("the copy stay"),
        "{text}"
    );
    std::fs::remove_file(&hook).unwrap();

    // T59-003: an address with user info is refused at Look, with no hash, and never echoed.
    let planted = "gta_PLANTED_USERINFO";
    let with_user = remote.replacen("https://", &format!("https://mallory:{planted}@"), 1);
    let mut loud = secrets.to_vec();
    loud.push(planted);
    let (_, _, plan) = team(&mut a, &format!("start {with_user} --plan"), &loud).await;
    assert!(plan["plan"]["hash"].is_null(), "{plan}");
    assert_eq!(
        plan["plan"]["blocked"]["reason"], "unsupported_forge",
        "{plan}"
    );
    assert!(
        plan["plan"]["blocked"]["text"]
            .as_str()
            .unwrap()
            .contains("plain address")
    );
    let (_, _, done) = team(
        &mut a,
        &format!("start {with_user} --confirm sha256:00"),
        &loud,
    )
    .await;
    assert_eq!(done["refused"]["reason"], "stale_plan", "{done}");
    assert_eq!(std::fs::read_to_string(alice.user_file()).unwrap(), "{}\n");

    // T59-001: the forge accepts the push, then the re-clone fails (the remote is gone): the
    // answer says the team exists, how to finish, and the state is written.
    let post = bare.join("hooks/post-receive");
    std::fs::write(
        &post,
        format!("#!/bin/sh\nmv '{0}' '{0}.moved'\n", bare.display()),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&post, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (_, done) = look_and_confirm(&mut a, "start", &remote, &secrets).await;
    let refused = &done["refused"];
    let text = refused["text"].as_str().unwrap();
    assert!(
        refused["reason"] == "config_failed"
            && text.contains("The team exists on")
            && text.contains("/team join")
            && !text.contains("nothing was written"),
        "{done}"
    );
    assert!(
        done["done"]["next"].to_string().contains("/team join"),
        "{done}"
    );
    assert!(
        std::fs::read_dir(alice.dir.join("team"))
            .unwrap()
            .flatten()
            .any(|e| e.path().join("state.json").is_file()),
        "the state is written before the re-clone"
    );
    bare_at(&root, &bare, &remote);

    // It works: the push, the roster scoped to the working repository, the config.
    let (plan, done) = look_and_confirm(&mut a, "start", &remote, &secrets).await;
    assert!(
        plan["plan"]["steps"][0]["what"]
            .as_str()
            .unwrap()
            .contains("made earlier")
    );
    let d = &done["done"];
    assert_eq!(d["config_written"], true, "{done}");
    assert_eq!(d["account"], "acct:localhost/alice");
    assert!(d["next"].as_array().unwrap().len() > 3);
    let roster: Value =
        serde_json::from_str(&git(&bare, &["show", "main:team/roster.json"])).unwrap();
    assert_eq!(
        roster["scope"],
        json!({"organizations": [], "repositories": ["repo:localhost/acme/billing"]})
    );
    let user = std::fs::read_to_string(alice.user_file()).unwrap();
    assert!(
        user.contains("\"team\"") && user.contains(&format!("\"{remote}\"")),
        "{user}"
    );
    // The next engine opens the team.
    let mut joined = config.clone();
    joined["team"] = json!({"repository": remote});
    let mut a2 = alice.engine_with(true, joined.clone()).await;
    let (_, error, data) = team(&mut a2, "", &secrets).await;
    assert!(
        !error && data["start"].is_null() && data["team"].is_object(),
        "{data}"
    );

    // bob: a team is there, he is not in it; he joins.
    let bob = Person::new(
        &root,
        "bob",
        &entry,
        GITEA_BOB_TOKEN,
        &project,
        config.clone(),
    );
    let mut b = bob.engine(true).await;
    let (_, _, plan) = team(&mut b, &format!("start {remote} --plan"), &secrets).await;
    assert_eq!(plan["plan"]["found"], "team");
    assert_eq!(plan["plan"]["blocked"]["reason"], "already_team");
    assert_eq!(plan["plan"]["team"]["leads"], json!(["alice"]));
    let (plan, done) = look_and_confirm(&mut b, "join", &remote, &secrets).await;
    assert_eq!(plan["plan"]["role"], "write");
    assert_eq!(plan["plan"]["steps"].as_array().unwrap().len(), 4);
    assert_eq!(done["done"]["config_written"], true, "{done}");
    assert!(files(&bare).contains(&"people/bob/identity.json".to_owned()));

    // carol: her config names the team, this machine never joined it; the plan leaves the
    // config out.
    let carol = Person::new(&root, "carol", &entry, CAROL, &project, joined.clone());
    let mut c = carol.engine(true).await;
    let (_, _, data) = team(&mut c, "", &secrets).await;
    assert_eq!(data["start"]["state"], "configured", "{data}");
    let (plan, done) = look_and_confirm(&mut c, "join", &remote, &secrets).await;
    let places: Vec<&str> = plan["plan"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["where"].as_str().unwrap())
        .collect();
    assert_eq!(places, ["machine", "machine", "forge"]);
    assert_eq!(done["done"]["config_written"], true);
    assert_eq!(std::fs::read_to_string(carol.user_file()).unwrap(), "{}\n");

    // dave reads only: no access.
    let dave = Person::new(&root, "dave", &entry, DAVE, &project, config.clone());
    let mut d = dave.engine(true).await;
    let (_, _, plan) = team(&mut d, &format!("join {remote} --plan"), &secrets).await;
    assert_eq!(plan["plan"]["found"], "no_access", "{plan}");
    assert_eq!(plan["plan"]["blocked"]["reason"], "no_access");
    assert!(plan["plan"]["hash"].is_null());

    // erin: her config is a link; the join is pushed, the config not written.
    let erin = Person::new(&root, "erin", &entry, ERIN, &project, config.clone());
    std::fs::remove_file(erin.user_file()).unwrap();
    std::fs::write(erin.dir.join("real.jsonc"), "{}\n").unwrap();
    std::os::unix::fs::symlink(erin.dir.join("real.jsonc"), erin.user_file()).unwrap();
    let mut e = erin.engine(true).await;
    let (_, done) = look_and_confirm(&mut e, "join", &remote, &secrets).await;
    assert_eq!(done["refused"]["reason"], "config_failed", "{done}");
    assert_eq!(done["done"]["config_written"], false);
    assert!(
        done["done"]["next"][0]["copy"]
            .as_str()
            .unwrap()
            .contains(&remote)
    );
    assert!(files(&bare).contains(&"people/erin/identity.json".to_owned()));
    assert_eq!(
        std::fs::read_to_string(erin.dir.join("real.jsonc")).unwrap(),
        "{}\n"
    );

    // The forge's people, on the click only: listed (no e-mail), then a planted refusal, then down.
    let (text, _, data) = team(&mut b, "people --forge", &secrets).await;
    let logins: Vec<&str> = (data["collaborators"]["people"]
        .as_array()
        .unwrap_or_else(|| panic!("{text} {data}"))
        .iter())
    .map(|p| p["login"].as_str().unwrap())
    .collect();
    assert!(
        logins.contains(&"alice") && logins.contains(&"bob"),
        "{logins:?}"
    );
    f.with(|s| s.forbid = Some(format!("denied {GITEA_BOB_TOKEN} gta_PLANTED")));
    let (_, _, data) = team(&mut b, "people --forge", &secrets).await;
    assert_eq!(data["refused"]["reason"], "no_access", "{data}");
    let (_, _, plan) = team(&mut b, &format!("start {remote} --plan"), &secrets).await;
    assert!(!plan.to_string().contains("gta_PLANTED"), "{plan}");
    f.with(|s| s.forbid = None);
    f.down();
    let (_, _, data) = team(&mut b, "people --forge", &secrets).await;
    assert_eq!(data["refused"]["reason"], "offline", "{data}");
}

#[tokio::test(flavor = "multi_thread")]
async fn github_scenario() {
    let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
        return;
    };
    let port: u16 = std::env::var(PORT).unwrap().parse().unwrap();
    let f = FakeForge::start_at(port).await;
    f.with(|s| {
        s.repos.insert(
            "acme/team-knowledge".into(),
            json!({"id": 902, "name": "team-knowledge", "full_name": "acme/team-knowledge",
                   "owner": {"login": "acme", "type": "Organization"},
                   "default_branch": "main", "has_issues": false, "size": 1}),
        );
        s.roles.insert(
            ("acme/team-knowledge".into(), "alice".into()),
            "admin".into(),
        );
        s.roles
            .insert(("acme/team-knowledge".into(), "bob".into()), "write".into());
    });
    let secrets = [ALICE_TOKEN, BOB_TOKEN];
    let remote = "https://github.com/acme/team-knowledge.git";
    let bare = root.join("team.git");
    bare_at(&root, &bare, remote);
    let project = "https://github.com/acme/billing.git";
    let alice = Person::new(
        &root,
        "alice",
        "github.com",
        ALICE_TOKEN,
        project,
        json!({}),
    );
    let mut a = alice.engine(true).await;
    let before = f.seen().len();
    let (_, _, data) = team(&mut a, "", &secrets).await;
    assert_eq!(f.seen().len(), before, "no forge request for /team");
    assert_eq!(data["start"]["state"], "ready", "{data}");
    assert_eq!(data["start"]["kind"], "github");
    assert_eq!(data["start"]["new_repository"], "https://github.com/new");
    assert_eq!(
        data["start"]["suggested"],
        "https://github.com/acme/team-knowledge"
    );

    let (plan, done) = look_and_confirm(&mut a, "start", remote, &secrets).await;
    assert_eq!(plan["plan"]["role"], "admin");
    assert_eq!(
        plan["plan"]["scope"],
        json!(["repo:github.com/acme/billing"])
    );
    assert_eq!(done["done"]["config_written"], true, "{done}");
    let roster: Value =
        serde_json::from_str(&git(&bare, &["show", "main:team/roster.json"])).unwrap();
    assert_eq!(
        roster["scope"]["repositories"],
        json!(["repo:github.com/acme/billing"])
    );
    assert!(
        roster["scope"]["organizations"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let bob = Person::new(&root, "bob", "github.com", BOB_TOKEN, project, json!({}));
    let mut b = bob.engine(true).await;
    let (plan, done) = look_and_confirm(&mut b, "join", remote, &secrets).await;
    assert_eq!(plan["plan"]["found"], "team");
    assert!(
        plan["plan"]["steps"][2]["what"]
            .as_str()
            .unwrap()
            .contains("by the forge")
    );
    assert_eq!(done["done"]["config_written"], true, "{done}");
    assert!(files(&bare).contains(&"people/bob/identity.json".to_owned()));

    // The forge's people: alice (admin of acme/billing) sees them with roles; bob reads only.
    let (_, _, data) = team(&mut a, "people --forge", &secrets).await;
    let people = data["collaborators"]["people"]
        .as_array()
        .unwrap_or_else(|| panic!("{data}"));
    assert!(
        people
            .iter()
            .any(|p| p["login"] == "carol" && p["role"] == "maintain"),
        "{data}"
    );
    let (_, _, data) = team(&mut b, "people --forge", &secrets).await;
    assert_eq!(data["refused"]["reason"], "no_access", "{data}");
    assert!(
        data["refused"]["text"]
            .as_str()
            .unwrap()
            .contains("only to people with push access")
    );
    f.down();
    let (_, _, data) = team(&mut a, "people --forge", &secrets).await;
    assert_eq!(data["refused"]["reason"], "offline", "{data}");
}
