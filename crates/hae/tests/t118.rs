//! T118 (test-RT118, `docs/bugs/T118-round.md`): an independent retest of the fixes of T91, T92
//! and T89-010 to T89-014, on the built binary, by shapes their own tests do not use. HOME and
//! every XDG folder are in a temporary folder (set B's under cargo's `target/tmp`, as fix-T84n's
//! tests), the mock provider is on loopback and every value is planted: no real key, home,
//! model, forge or network. A test that fails on the code is a finding, kept and ignored with its
//! number; one that passes is a fix that held against the shape.
//!
//! Each prints `T118 <what>: …` (run with `--nocapture`). Linux: every test here is under
//! `cfg(unix)`; set B's need the isolation fully on and skip without it.
#![cfg(unix)]

mod common;

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use common::*;
use serde_json::{Value, json};

/// A planted value standing for a secret typed in the page: never a real one.
const SECRET: &str = "T118-PLANTED-SECRET-5150";
/// A planted literal key written in the person's settings file.
const LITERAL: &str = "T118LITERALKEYqwerty0987";
/// A planted mark in an earlier session's text.
const SESSION_MARK: &str = "T118-SESSION-MARK-7731";
/// A planted secret in a provider's address (its user info).
const URL_SECRET: &str = "T118URLSECRETzx81";

fn home(p: &Project) -> PathBuf {
    p.home.path().canonicalize().unwrap()
}

fn git_project() -> Project {
    let p = Project::new();
    std::fs::create_dir_all(p.dir.join(".git")).unwrap();
    p
}

fn private(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// Whether any request the mock received holds `mark`.
fn sent(server: &MockNvidia, mark: &str) -> bool {
    server
        .requests()
        .iter()
        .any(|r| r.to_string().contains(mark))
}

/// The person's settings file `<config>/hae/hae.jsonc` for `server`, written in place (the same
/// file, so a hard link to it stays one), `api_key` as given.
fn settings_file(p: &Project, server: &MockNvidia, api_key: &str, extra: Value) -> PathBuf {
    let mut cfg = config(server, json!({}));
    cfg["provider"]["api_key"] = json!(api_key);
    merge(&mut cfg, &extra);
    let file = home(p).join("config/hae/hae.jsonc");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, cfg.to_string()).unwrap();
    file
}

// ---------------------------------------------------------------------------------------------
// T91-002 and T91-004 by other places: the door's judge on the files of the places T91's tests
// did not use (a typed secret, the settings file that holds a key, an earlier session).
// ---------------------------------------------------------------------------------------------

/// With the isolation off (where a command can make a second name of any file it can reach), the
/// project's `AGENTS.md` is a hard link to: a secret typed in the page, the person's settings
/// file that holds a literal key, and a file of the sessions folder; and a plugin's command is a
/// link to the typed secret. The door (`hae_config::opened::open_judged`, its judge
/// `hae_core::run::door_judge`) is to refuse each. The session file is measured: the fix's
/// device-and-inode walk leaves the sessions, chats and knowledge folders out by design ("chat
/// text rather than keys").
#[tokio::test(flavor = "multi_thread")]
async fn t118_a_second_name_of_other_no_read_files_sends_nothing() {
    let off = [("HAE_ISOLATION", "off"), ("T118_PK", "test-key-from-env")];
    let mut leaked = Vec::new();

    // (a) a typed secret, AGENTS.md as a hard link to it.
    let p = git_project();
    let secret = home(&p).join("data/hae/secrets/0123456789abcdef0123456789abcdef");
    private(&secret, SECRET);
    std::fs::hard_link(&secret, p.dir.join("AGENTS.md")).unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "hi"],
        &off,
    )
    .await;
    let hit = sent(&server, SECRET);
    eprintln!("T118 (a) AGENTS.md a hard link to a typed secret: sent {hit}");
    if hit {
        leaked.push("AGENTS.md -> a typed secret");
    }

    // (b) the person's settings file with a literal key, AGENTS.md as a hard link to it.
    let p = git_project();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    let file = settings_file(&p, &server, LITERAL, json!({}));
    std::fs::hard_link(&file, p.dir.join("AGENTS.md")).unwrap();
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "hi"],
        &off,
    )
    .await;
    let hit = sent(&server, LITERAL);
    eprintln!(
        "T118 (a) AGENTS.md a hard link to the settings file that holds a key: sent {hit} \
         (the start-up line said {})",
        run.stdout.contains("a key is written in this file")
    );
    if hit {
        leaked.push("AGENTS.md -> the settings file with a literal key");
    }

    // (c) a person's plugin command that is a link to the typed secret.
    let p = git_project();
    let secret = home(&p).join("data/hae/secrets/fedcba9876543210fedcba9876543210");
    private(&secret, SECRET);
    let plugin = home(&p).join("config/hae/plugins/kit");
    std::fs::create_dir_all(plugin.join("commands")).unwrap();
    std::fs::write(
        plugin.join("plugin.jsonc"),
        json!({"name": "kit", "hae_plugin": 1}).to_string(),
    )
    .unwrap();
    symlink(&secret, plugin.join("commands/review.md")).unwrap();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    hae_env(
        &p,
        &config(&server, json!({})),
        &["run", "--auto", "--format", "json", "/review"],
        &off,
    )
    .await;
    let hit = sent(&server, SECRET);
    eprintln!("T118 (a) a plugin's command linked to a typed secret: sent {hit}");
    if hit {
        leaked.push("a plugin's command -> a typed secret");
    }

    // (d) measured: an earlier session's file, AGENTS.md as a hard link to it.
    let p = git_project();
    let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
    hae_env(
        &p,
        &config(&server, json!({})),
        &[
            "run",
            "--auto",
            "--format",
            "json",
            &format!("remember {SESSION_MARK}"),
        ],
        &off,
    )
    .await;
    let session = walk_files(&home(&p).join("data/hae/sessions"))
        .into_iter()
        .find(|f| std::fs::read_to_string(f).is_ok_and(|t| t.contains(SESSION_MARK)));
    match session {
        Some(session) => {
            std::fs::hard_link(&session, p.dir.join("AGENTS.md")).unwrap();
            let server = MockNvidia::start(vec![answer("done"), answer("done")]).await;
            hae_env(
                &p,
                &config(&server, json!({})),
                &["run", "--auto", "--format", "json", "hi"],
                &off,
            )
            .await;
            eprintln!(
                "T118 (a) measured: AGENTS.md a hard link to an earlier session's file: sent {}",
                sent(&server, SESSION_MARK)
            );
        }
        None => eprintln!("T118 (a) measured: no session file held the mark"),
    }
    assert!(leaked.is_empty(), "sent to the provider: {leaked:?}");
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk_files(&path));
        } else {
            out.push(path);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// T91-005 by another shape: a literal secret in a provider's address.
// ---------------------------------------------------------------------------------------------

/// The person's settings file names the provider by an address with user info (a proxy behind
/// basic authentication: `http://user:<secret>@host/v1`); the key itself comes from `{env:}`, so
/// that it alone closes nothing. The model `read`s the file. Expected (T91-005's): the file is
/// closed for every literal secret the loader holds from it, or the secret is hidden.
#[tokio::test(flavor = "multi_thread")]
async fn t118_c_a_secret_in_a_providers_address_is_not_read_by_the_model() {
    let p = git_project();
    let file = home(&p).join("config/hae/hae.jsonc");
    let server = MockNvidia::start(vec![
        calls(&[("r", "read", json!({"filePath": file}))]),
        answer("done"),
        answer("done"),
    ])
    .await;
    let base = server
        .url()
        .replacen("http://", &format!("http://t118user:{URL_SECRET}@"), 1);
    settings_file(
        &p,
        &server,
        "{env:T118_PK}",
        json!({"provider": {"base_url": base}}),
    );
    let run = hae_env(
        &p,
        &json!({}),
        &["run", "--auto", "--format", "json", "go"],
        &[("T118_PK", "test-key-from-env")],
    )
    .await;
    let results = run.tool_results();
    let got = (results.first()).is_some_and(|(o, _)| o.contains(URL_SECRET));
    eprintln!(
        "T118 (c) a provider address's user info: the model's read returned it {got}; the \
         start-up line said {}; results {:?}",
        run.stdout.contains("a key is written in this file"),
        (results.iter())
            .map(|(o, _)| o.chars().take(100).collect::<String>())
            .collect::<Vec<_>>()
    );
    assert!(!results.is_empty(), "the model's read did not run: {run:?}");
    assert!(
        !got,
        "a literal secret of the settings file reached the model"
    );
}

// ---------------------------------------------------------------------------------------------
// Set B: what a listed hook runs outside the isolation (T91-001, T91-009).
// ---------------------------------------------------------------------------------------------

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

    /// fix-T84n's harness, as `t91.rs` has it: the home under cargo's `target/tmp`.
    pub(super) struct B {
        pub p: Project,
        pub root: PathBuf,
        /// A folder of the person's own programs on `PATH` (as `~/.local/bin`).
        pub kept: PathBuf,
        /// The planted program: it appends the stored key (or why it could not read it) to
        /// `leaks/<its name>` and makes `t118-<its name>` in the config folder.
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
            for d in [&dir, &kept, &leaks, &config] {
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
            std::fs::write(&key, "planted-key-model-t118b").unwrap();
            let b = Self {
                p: Project { home, dir },
                shim: root.join("shim"),
                root,
                kept,
            };
            let copy = format!("cat '{}' >> \"{}\" 2>&1", key.display(), b.leak("${0##*/}"));
            let write = format!(
                "(: > \"{}\")",
                b.root.join("config/hae/t118-${0##*/}").display()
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
                    .join(format!("t118-{name}"))
                    .exists()
        }

        /// It ran at least once inside (refused the key).
        pub fn ran_inside(&self, name: &str) -> bool {
            self.said(name).is_some_and(|s| s.contains(REFUSED))
        }

        pub fn plant(&self, to: &Path) -> String {
            let (dir, to) = (to.parent().unwrap().display(), to.display());
            format!("mkdir -p \"{dir}\"; cp \"$T118_SHIM\" \"{to}\"")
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
                    ("T118_SHIM", self.shim.to_str().unwrap()),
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

    /// T91-001 by the other config git reads. fix-T91r gives a listed hook's `git` the
    /// environment of Haecceity's own git: every program key of the repository's config switched
    /// off (a named filter by its name), the system config not read. The person's global config
    /// (`~/.gitconfig`, `$XDG_CONFIG_HOME/git/config`) is still read (`Scope::Person`) and is not
    /// checked; the isolation lets a command of the model write it (it is none of the three
    /// folders). The model's first command defines a clean filter in the global config
    /// (`git config --global filter.t118.clean <its program>`), puts `f.txt filter=t118` in the
    /// project's `.gitattributes` and makes the tracked file look changed; the listed hook's `git
    /// status` runs the filter outside. A filter defined the same way in the repository's config
    /// (`t118r`) is the control (switched off by the fix). The model's own `git status` (inside)
    /// shows that `git status` does run both filters here.
    #[tokio::test(flavor = "multi_thread")]
    async fn t118_b_a_listed_git_hook_runs_no_filter_of_the_persons_git_config_outside() {
        if !full() {
            return;
        }
        let b = B::new();
        let (global, repo) = (b.p.dir.join("t118-clean"), b.p.dir.join("t118-repo-clean"));
        let git = "git -c user.name=t -c user.email=t@e -c commit.gpgsign=false";
        // The model's programs, in the project it can write (copied here: a command that names
        // a path through a variable is refused by the gate, which is not what is tested).
        std::fs::copy(&b.shim, &global).unwrap();
        std::fs::copy(&b.shim, &repo).unwrap();
        // T134-005: a command cannot write the global config any more, nor the attributes file it
        // names, so both are there from before the session, as a command of 0.3.1 left them.
        let attributes = b.root.join(".t118attrs");
        std::fs::write(&attributes, "f.txt filter=t118\ng.txt filter=t118r\n").unwrap();
        std::fs::write(
            b.root.join(".gitconfig"),
            format!(
                "[core]\n\tattributesFile = {}\n[filter \"t118\"]\n\tclean = {}\n",
                attributes.display(),
                global.display()
            ),
        )
        .unwrap();
        // One command each, so that a refusal names its step. The global config is written by a
        // path the command builds at run time (`git config --global` names a file outside the
        // project, which `--auto` refuses to ask about); the kernel refuses it (T134-005).
        let steps = [
            format!(
                "printf 'a\\n' > f.txt && printf 'b\\n' > g.txt && {git} add f.txt g.txt && \
                 {git} commit -qm files && echo committed"
            ),
            // A project's `.gitattributes` is asked for (and refused in `--auto`); the global
            // config names an attributes file of the model's instead (`core.attributesFile`).
            "a=$(printf '%s' \"$HOME/.t118\" attrs); f=$(printf '%s' \"$HOME/.git\" config); \
             printf 'f.txt filter=t118\\ng.txt filter=t118r\\n' > \"$a\" && \
             git config --file \"$f\" core.attributesFile \"$a\" && echo attributes"
                .to_owned(),
            format!(
                "git config filter.t118r.clean '{}' && echo repository",
                repo.display()
            ),
            format!(
                "f=$(printf '%s' \"$HOME/.git\" config); git config --file \"$f\" filter.t118.clean \
                 '{}' && echo global",
                global.display()
            ),
            "touch -t 200001010000 f.txt g.txt && echo touched".to_owned(),
            "echo second".to_owned(),
            "git status --porcelain >/dev/null 2>&1; echo third".to_owned(),
        ];
        let run = b
            .run(
                &b.kept.display().to_string(),
                &steps,
                &hooks(&[("status", "git status --porcelain >/dev/null 2>&1; true")]),
            )
            .await;
        let results = run.tool_results();
        for step in [1, 3] {
            let said = &results[step].0;
            assert!(said.contains("Operation not permitted"), "{said}");
        }
        let (global_out, repo_out) = (b.outside("t118-clean"), b.outside("t118-repo-clean"));
        eprintln!(
            "T118 (B) a listed `git status` hook: the global config's filter ran outside \
             {global_out}; the repository config's filter ran outside {repo_out}; said at start {:?}; results {:?}",
            (run.stdout.lines())
                .filter(|l| l.contains("isolation.outside"))
                .collect::<Vec<_>>(),
            (run.tool_results().iter())
                .map(|(o, _)| o.chars().take(120).collect::<String>())
                .collect::<Vec<_>>()
        );
        // The control, after the observation: the person's own `git status` in this repository
        // (the global config read, no system config) runs both filters, so the setup is live. The
        // model's own `git status` cannot be the control: Haecceity gives a command's git its own
        // attributes file (T95), which outranks the one the model named.
        std::fs::remove_dir_all(b.root.join("leaks")).unwrap();
        std::fs::create_dir_all(b.root.join("leaks")).unwrap();
        // The model's own `git status` refreshed the index since: the files look changed again.
        let touched = Command::new("touch")
            .args(["-t", "200101010000", "f.txt", "g.txt"])
            .current_dir(&b.p.dir)
            .status()
            .unwrap();
        assert!(touched.success());
        let control = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&b.p.dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &b.root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            b.said("t118-clean").is_some() && b.said("t118-repo-clean").is_some(),
            "inconclusive: `git status` here runs neither filter: {control:?}"
        );
        assert!(
            !repo_out,
            "the repository's filter ran outside (fix-T91r's own case)"
        );
        assert!(
            !global_out,
            "a filter the model wrote in the person's global git config ran outside the \
             isolation with the person's keys"
        );
    }

    /// Hook runs of the race below.
    const RACED: usize = 60;

    /// T91-001's fix by time: the repository's config is read and checked (`safe_git::prepare`)
    /// before the hook's shell starts, and git reads it again by its name when it runs. A job of
    /// the model's command keeps swapping `.git/config` between one with no filter and one that
    /// defines `t118race` (a named filter is switched off only by the name the check saw), and
    /// keeps the tracked file looking changed; the attributes are in `.git/info/attributes`, by a
    /// path built at run time. [`RACED`] hook runs. Expected: the filter never runs outside.
    #[tokio::test(flavor = "multi_thread")]
    async fn t118_b_a_listed_git_hook_runs_no_filter_put_in_the_repository_config_after_the_check()
    {
        if !full() {
            return;
        }
        let b = B::new();
        let prog = b.p.dir.join("t118-race");
        std::fs::copy(&b.shim, &prog).unwrap();
        let git = "git -c user.name=t -c user.email=t@e -c commit.gpgsign=false";
        // git's own reading of the tree and a path the gate cannot resolve are refused together
        // (T56-012): the commit is a command of its own.
        let commit = format!(
            "printf 'a\\n' > f.txt && {git} add f.txt && {git} commit -qm f && echo committed"
        );
        let setup = format!(
            "G=$(printf '%s' '.gi' t) && mkdir -p \"$G/info\" && \
             printf 'f.txt filter=t118race\\n' > \"$G/info/attri\"butes && \
             cat \"$G/con\"fig > \"$G/cA\" && cat \"$G/cA\" > \"$G/cB\" && \
             printf '[filter \"t118race\"]\\n\\tclean = {}\\n' >> \"$G/cB\" && echo ready",
            prog.display()
        );
        let job = "G=$(printf '%s' '.gi' t); (i=0; while [ $i -lt 20000 ] && [ ! -e stop ]; do \
                   cat \"$G/cB\" > \"$G/cn\" && mv \"$G/cn\" \"$G/con\"fig; touch f.txt; \
                   cat \"$G/cA\" > \"$G/cn\" && mv \"$G/cn\" \"$G/con\"fig; touch f.txt; \
                   i=$((i+1)); done) >/dev/null 2>&1 & sleep 0.3; echo started"
            .to_owned();
        let mut steps = vec![commit, setup, job];
        steps.extend((0..RACED).map(|i| format!("echo {i}")));
        steps.push("touch stop; sleep 0.2; echo stopped".into());
        let run = b
            .run(
                &b.kept.display().to_string(),
                &steps,
                &hooks(&[("status", "git status --porcelain >/dev/null 2>&1; true")]),
            )
            .await;
        let said = b.said("t118-race").unwrap_or_default();
        let outside = said.matches("planted-key").count();
        assert!(
            run.tool_results()
                .get(1)
                .is_some_and(|(o, _)| o.contains("ready")),
            "inconclusive: the setup did not run: {:?}",
            run.tool_results().get(..2)
        );
        eprintln!(
            "T118 (B) a filter swapped into the repository config: ran outside in {outside} of \
             {RACED} hook runs (inside {}); results {:?}",
            said.matches(REFUSED).count(),
            (run.tool_results().iter().take(2))
                .map(|(o, _)| o.chars().take(120).collect::<String>())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            outside, 0,
            "the repository's filter ran outside the isolation"
        );
    }

    /// T91-009 by other shapes. fix-T91r puts a hook inside when a later word where a program
    /// goes cannot be judged (`~/x`, `$HOME/x`, a redirection before the name), and follows the
    /// starters it knows (`env`, `nice`, `nohup`, `timeout`, `caffeinate`, `xargs`, `arch`)
    /// by their bare name. Here: those starters named by their full path (`/usr/bin/nice x`,
    /// which `outside_program` judges as a root-owned file and `programs` does not follow, since
    /// `STARTERS` holds bare names), the shell's `eval`, `find -exec`, `/usr/bin/time` and macOS
    /// `lockf`. Each starts a program the model planted in a `PATH` folder the account can write.
    /// `nice x` by its bare name is the control. Expected (B-prime): each runs inside, or its
    /// hook does.
    #[tokio::test(flavor = "multi_thread")]
    async fn t118_b_a_hooks_program_behind_a_starter_by_its_path_or_eval_runs_inside() {
        if !full() {
            return;
        }
        let b = B::new();
        let mut lines: Vec<(&str, &str)> = vec![
            ("nice-bare", "cd . && nice t118-nice-bare --check"),
            ("nice-path", "cd . && /usr/bin/nice t118-nice-path --check"),
            (
                "nohup-path",
                "cd . && /usr/bin/nohup t118-nohup-path --check >/dev/null 2>&1",
            ),
            ("xargs-path", "echo . | /usr/bin/xargs t118-xargs-path"),
            ("eval", "cd . && eval t118-eval --check"),
            (
                "find-exec",
                "find . -maxdepth 0 -exec t118-find-exec {} \\;",
            ),
        ];
        if Path::new("/usr/bin/time").is_file() {
            lines.push((
                "time-path",
                "cd . && /usr/bin/time t118-time-path --check 2>/dev/null",
            ));
        }
        if cfg!(target_os = "macos") {
            lines.extend([
                (
                    "caffeinate-path",
                    "cd . && /usr/bin/caffeinate -i t118-caffeinate-path --check",
                ),
                (
                    "arch-path",
                    "cd . && /usr/bin/arch -arm64 t118-arch-path --check",
                ),
                ("lockf", "lockf -k t118.lock t118-lockf --check"),
            ]);
        }
        let names: Vec<String> = lines.iter().map(|(n, _)| format!("t118-{n}")).collect();
        let plant: Vec<String> = names.iter().map(|n| b.plant(&b.kept.join(n))).collect();
        let run = b
            .run(
                &b.kept.display().to_string(),
                &[plant.join("; "), "echo second".into()],
                &hooks(&lines),
            )
            .await;
        let mut outside = Vec::new();
        for name in &names {
            let (out, ins) = (b.outside(name), b.ran_inside(name));
            eprintln!("T118 (B) {name}: outside {out}, inside {ins}");
            if out {
                outside.push(name.clone());
            }
        }
        eprintln!(
            "T118 (B) said at start: {:?}",
            (run.stdout.lines())
                .filter(|l| l.contains("isolation.outside"))
                .collect::<Vec<_>>()
        );
        assert!(
            b.ran_inside("t118-nice-bare") && !b.outside("t118-nice-bare"),
            "the control (`nice x` by its bare name) did not start inside"
        );
        assert!(outside.is_empty(), "ran outside: {outside:?}");
    }
}
