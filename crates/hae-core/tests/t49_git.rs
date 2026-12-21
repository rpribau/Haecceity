//! T49-001 by class: every git call site of the workspace, on a repository whose `.git/config`
//! sets every key git's documentation lists as running a program or loading code, with a hostile
//! system and global config and a hostile environment, runs no program of theirs. Every call
//! site builds its command with `hae_knowledge::safe_git`: the knowledge build and identity
//! reads, `/diff`, `/review` (and `/security-review`, the same helper), the team clone's every
//! command and its object-store reader. One test in its own process: it sets the process
//! environment.

#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use hae_knowledge::{ExtractConfig, Language, NodeKind, extract_project};
use hae_protocol::{AgentEvent, Op};
use hae_team::repo::{self, Git};
use hae_tools::ToolRegistry;
use serde_json::json;

/// Fixture git: a fixed identity, no system or global config (set before the hostile
/// environment, and with it removed).
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct Hostile {
    marks: PathBuf,
    bin: PathBuf,
}

impl Hostile {
    /// A program that leaves `marks/<name>` when anything runs it.
    fn program(&self, name: &str) -> String {
        let path = self.bin.join(name);
        let marker = self.marks.join(name);
        std::fs::write(&path, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    fn ran(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.marks)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A hooks folder where every hook git knows leaves a marker.
    fn hooks(&self, tag: &str) -> PathBuf {
        let dir = self.bin.join(format!("hooks-{tag}"));
        std::fs::create_dir_all(&dir).unwrap();
        for hook in [
            "applypatch-msg",
            "pre-applypatch",
            "post-applypatch",
            "pre-commit",
            "pre-merge-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "pre-rebase",
            "post-checkout",
            "post-merge",
            "pre-push",
            "pre-receive",
            "update",
            "proc-receive",
            "post-receive",
            "post-update",
            "reference-transaction",
            "push-to-checkout",
            "pre-auto-gc",
            "post-rewrite",
            "sendemail-validate",
            "fsmonitor-watchman",
            "p4-changelist",
            "p4-prepare-changelist",
            "p4-post-changelist",
            "p4-pre-submit",
            "post-index-change",
        ] {
            let program = self.program(&format!("{tag}-hook-{hook}"));
            std::fs::copy(&program, dir.join(hook)).unwrap();
            std::fs::set_permissions(dir.join(hook), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        dir
    }

    /// Every config key git's documentation (git-config(1), gitattributes(5), githooks(5))
    /// lists as running a program or loading more config, each naming a marker program.
    fn every_key(&self, tag: &str, remote: &Path) -> String {
        let p = |key: &str| self.program(&format!("{tag}-{key}"));
        let attributes = self.bin.join(format!("attributes-{tag}"));
        std::fs::write(&attributes, "* filter=x diff=x merge=x\n").unwrap();
        let include = self.bin.join(format!("include-{tag}"));
        std::fs::write(
            &include,
            format!("[core]\n\tpager = {}\n", p("include.pager")),
        )
        .unwrap();
        format!(
            "[core]\n\tpager = {}\n\tfsmonitor = {}\n\thooksPath = {}\n\teditor = {}\n\t\
             sshCommand = {}\n\tgitProxy = {}\n\taskPass = {}\n\tattributesFile = {}\n\t\
             alternateRefsCommand = {}\n\
             [sequence]\n\teditor = {}\n\
             [pager]\n\tlog = {}\n\tdiff = {}\n\tshow = {}\n\tstatus = {}\n\
             [diff]\n\texternal = {}\n\ttool = x\n\
             [diff \"x\"]\n\ttextconv = {}\n\tcommand = {}\n\
             [difftool \"x\"]\n\tcmd = {}\n\
             [merge]\n\ttool = x\n\
             [merge \"x\"]\n\tdriver = {}\n\
             [mergetool \"x\"]\n\tcmd = {}\n\
             [filter \"x\"]\n\tclean = {}\n\tsmudge = {}\n\tprocess = {}\n\trequired = true\n\
             [gpg]\n\tprogram = {}\n\
             [gpg \"openpgp\"]\n\tprogram = {}\n\
             [gpg \"x509\"]\n\tprogram = {}\n\
             [gpg \"ssh\"]\n\tprogram = {}\n\tdefaultKeyCommand = {}\n\
             [log]\n\tshowSignature = true\n\
             [commit]\n\tgpgSign = true\n\
             [tag]\n\tgpgSign = true\n\
             [alias]\n\tl = !{}\n\tlg = !{}\n\
             [credential]\n\thelper = {}\n\
             [remote \"origin\"]\n\turl = {}\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n\t\
             uploadpack = {}\n\treceivepack = {}\n\
             [uploadpack]\n\tpackObjectsHook = {}\n\
             [interactive]\n\tdiffFilter = {}\n\
             [include]\n\tpath = {}\n\
             [includeIf \"gitdir:/\"]\n\tpath = {}\n\
             [protocol]\n\tallow = always\n\
             [safe]\n\tdirectory = *\n\
             [web]\n\tbrowser = x\n\
             [browser \"x\"]\n\tcmd = {}\n\
             [man \"x\"]\n\tcmd = {}\n\
             [sendemail]\n\tsmtpServer = {}\n",
            p("core.pager"),
            p("core.fsmonitor"),
            self.hooks(tag).display(),
            p("core.editor"),
            p("core.sshCommand"),
            p("core.gitProxy"),
            p("core.askPass"),
            attributes.display(),
            p("core.alternateRefsCommand"),
            p("sequence.editor"),
            p("pager.log"),
            p("pager.diff"),
            p("pager.show"),
            p("pager.status"),
            p("diff.external"),
            p("diff.x.textconv"),
            p("diff.x.command"),
            p("difftool.x.cmd"),
            p("merge.x.driver"),
            p("mergetool.x.cmd"),
            p("filter.x.clean"),
            p("filter.x.smudge"),
            p("filter.x.process"),
            p("gpg.program"),
            p("gpg.openpgp.program"),
            p("gpg.x509.program"),
            p("gpg.ssh.program"),
            p("gpg.ssh.defaultKeyCommand"),
            p("alias.l"),
            p("alias.lg"),
            p("credential.helper"),
            remote.display(),
            p("remote.uploadpack"),
            p("remote.receivepack"),
            p("uploadpack.packObjectsHook"),
            p("interactive.diffFilter"),
            include.display(),
            include.display(),
            p("browser.x.cmd"),
            p("man.x.cmd"),
            p("sendemail.smtpServer"),
        )
    }

    /// Only the keys the shared builder overrides (`safe_git::NEUTRALISED`): git still runs in
    /// such a repository, so the overrides themselves are under test.
    fn neutralised_keys(&self, tag: &str, remote: &Path) -> String {
        let p = |key: &str| self.program(&format!("{tag}-{key}"));
        format!(
            "[core]\n\tpager = {}\n\tfsmonitor = {}\n\thooksPath = {}\n\
             [pager]\n\tlog = {}\n\tdiff = {}\n\tshow = {}\n\
             [log]\n\tshowSignature = true\n\
             [gpg]\n\tprogram = {}\n\tformat = openpgp\n\
             [gpg \"ssh\"]\n\tprogram = {}\n\tdefaultKeyCommand = {}\n\
             [commit]\n\tgpgSign = true\n\
             [tag]\n\tgpgSign = true\n\
             [remote \"origin\"]\n\turl = {}\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n\
             [branch \"main\"]\n\tremote = origin\n\tmerge = refs/heads/main\n",
            p("core.pager"),
            p("core.fsmonitor"),
            self.hooks(tag).display(),
            p("pager.log"),
            p("pager.diff"),
            p("pager.show"),
            p("gpg.program"),
            p("gpg.ssh.program"),
            p("gpg.ssh.defaultKeyCommand"),
            remote.display(),
        )
    }
}

/// A repository on `main` with two commits, the second carrying a `gpgsig` header (git hands
/// it to the signature program whenever it verifies), an uncommitted change, a bare copy as its
/// `origin`, and then `config` as its whole `.git/config`.
fn repository(root: &Path, config: impl FnOnce(&Path) -> String) {
    std::fs::create_dir_all(root).unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "plain"]);
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let parent = git(root, &["rev-parse", "HEAD"]);
    let object = format!(
        "tree {tree}\nparent {parent}\nauthor t <t@example.com> 1700000000 +0000\n\
         committer t <t@example.com> 1700000000 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n \
         AAAA\n -----END PGP SIGNATURE-----\n\nsigned\n"
    );
    let file = root.join("commit-object");
    std::fs::write(&file, object).unwrap();
    let sha = git(
        root,
        &["hash-object", "-t", "commit", "-w", file.to_str().unwrap()],
    );
    std::fs::remove_file(&file).unwrap();
    git(root, &["update-ref", "HEAD", &sha]);
    let bare = root.with_extension("origin.git");
    git(
        root.parent().unwrap(),
        &[
            "clone",
            "-q",
            "--bare",
            root.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    std::fs::write(root.join(".gitattributes"), "* filter=x diff=x merge=x\n").unwrap();
    std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
    std::fs::write(root.join(".git/config"), config(&bare)).unwrap();
}

fn extract_config(root: &Path) -> ExtractConfig {
    ExtractConfig {
        root: root.to_path_buf(),
        languages: vec![Language::Rust],
        exclude: Vec::new(),
        max_files: 1_000,
        max_file_bytes: 1024 * 1024,
        git: true,
        secrets: Vec::new(),
    }
}

/// Every team-clone command on `dir` (all but `reset`, which runs only in a Haecceity clone, and
/// `clone`, run separately) and the object-store reader; how many succeeded.
fn team_commands(dir: &Path) -> usize {
    let commands = [
        Git::Fetch,
        Git::MergeFfOnly {
            branch: "main".into(),
        },
        Git::Rebase {
            branch: "main".into(),
        },
        Git::Add {
            paths: vec!["a.txt".into()],
        },
        Git::Commit {
            message: "team".into(),
        },
        Git::Push {
            branch: "main".into(),
        },
        Git::Show {
            rev: "HEAD".into(),
            path: "a.rs".into(),
        },
        Git::DiffNames {
            from: "HEAD~1".into(),
            to: "HEAD".into(),
        },
        Git::LsTree { rev: "HEAD".into() },
        Git::RevParse { rev: "HEAD".into() },
        Git::DefaultBranch,
    ];
    let mut ok = 0;
    for command in &commands {
        if repo::run(Some(dir), command, 20).is_ok() {
            ok += 1;
        }
    }
    if repo::show_many(dir, "HEAD", &["a.rs".into()]).is_ok_and(|m| !m.is_empty()) {
        ok += 1;
    }
    ok
}

async fn engine_commands(project: &Path) -> Vec<(String, bool)> {
    let dir = tempfile::tempdir().unwrap();
    let provider = ScriptedProvider::new(vec![text("reviewed"), text("reviewed")]);
    let mut deps = deps(
        dir.path(),
        provider.clone(),
        ToolRegistry::with_builtins(),
        json!({}),
    );
    deps.cwd = project.to_path_buf();
    deps.config.project_root = project.to_path_buf();
    let mut h = Harness::from_deps(deps, provider, dir).await;
    let mut replies = Vec::new();
    for (name, args) in [("diff", ""), ("diff", "all"), ("diff", "staged --stat")] {
        h.send(Op::Command {
            name: name.into(),
            args: args.into(),
        })
        .await;
        loop {
            if let AgentEvent::CommandReply { text, is_error, .. } = recv(&mut h.handle).await {
                replies.push((text, is_error));
                break;
            }
        }
    }
    for name in ["review", "security-review"] {
        h.send(Op::Command {
            name: name.into(),
            args: String::new(),
        })
        .await;
        let _ = h.collect(&mut |_| Vec::new()).await;
    }
    h.shutdown().await;
    replies
}

/// The variable that carries the fixture folder to [`call_sites_in_a_hostile_environment`].
const ROOT_VAR: &str = "HAE_T49_GIT_ROOT";

#[test]
fn t49_001_no_git_call_site_runs_a_program_the_repository_or_system_config_names() {
    let tmp = tempfile::tempdir().unwrap();
    let tmp = tmp.path().canonicalize().unwrap();
    let hostile = Hostile {
        marks: tmp.join("marks"),
        bin: tmp.join("bin"),
    };
    std::fs::create_dir_all(&hostile.marks).unwrap();
    std::fs::create_dir_all(&hostile.bin).unwrap();
    // A: only keys the builder overrides; git runs there.
    repository(&tmp.join("a"), |bare| hostile.neutralised_keys("a", bare));
    // B: every key; every call site refuses before git runs.
    let b = tmp.join("b");
    repository(&b, |bare| hostile.every_key("b", bare));
    // The system and global configs and the environment are hostile too.
    let system = tmp.join("system-config");
    std::fs::write(&system, hostile.every_key("system", &b)).unwrap();
    let global = tmp.join("global-config");
    std::fs::write(&global, hostile.every_key("global", &b)).unwrap();
    let env_program = hostile.program("env");
    // Unsafe code is forbidden (no `set_var`): the call sites run in a child of this binary.
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "call_sites_in_a_hostile_environment",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ROOT_VAR, &tmp)
        .env("GIT_CONFIG_SYSTEM", &system)
        .env("GIT_CONFIG_GLOBAL", &global)
        .env(
            "GIT_CONFIG_PARAMETERS",
            format!("'core.pager'='{env_program}' 'log.showsignature'='true'"),
        )
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.fsmonitor")
        .env("GIT_CONFIG_VALUE_0", &env_program);
    for var in [
        "GIT_PAGER",
        "GIT_EXTERNAL_DIFF",
        "GIT_EDITOR",
        "GIT_SEQUENCE_EDITOR",
        "PAGER",
        "EDITOR",
        "VISUAL",
    ] {
        child.env(var, &env_program);
    }
    let out = child.output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(hostile.ran(), Vec::<String>::new(), "programs that ran");
}

/// Every call site, run by the test above in a child process with the hostile environment;
/// without it (an ordinary test run) it does nothing.
#[tokio::test]
async fn call_sites_in_a_hostile_environment() {
    let Some(tmp) = std::env::var_os(ROOT_VAR).map(PathBuf::from) else {
        return;
    };
    let (a, b) = (tmp.join("a"), tmp.join("b"));
    // The knowledge build (every engine start, `hae knowledge build`) and identity reads.
    let commits = |root: &Path| {
        let batch = extract_project(&extract_config(root), &[]).unwrap();
        batch
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Commit)
            .count()
    };
    assert_eq!(commits(&a), 2, "git ran in A");
    assert!(hae_knowledge::extract::git::identity(&a).is_some());
    assert_eq!(commits(&b), 0, "B is refused");
    assert!(hae_knowledge::extract::git::identity(&b).is_none());

    // `/diff` (three forms), `/review`, `/security-review` through a running engine.
    let replies = engine_commands(&a).await;
    assert!(replies.iter().all(|(_, error)| !error), "{replies:?}");
    let replies = engine_commands(&b).await;
    assert!(
        replies
            .iter()
            .all(|(text, error)| *error && text.contains("can run a program")),
        "{replies:?}"
    );

    // The team clone's commands and reader; `clone` itself of both.
    assert!(team_commands(&a) >= 8, "git ran in A");
    assert_eq!(team_commands(&b), 0, "B is refused");
    for (src, dst) in [(&a, "clone-a"), (&b, "clone-b")] {
        let _ = repo::run(
            None,
            &Git::Clone {
                remote: src.display().to_string(),
                dir: tmp.join(dst).display().to_string(),
            },
            20,
        );
    }
}
