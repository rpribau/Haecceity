//! T134-005: which git of the team clone gets the forge sign-in. The person's own
//! `url.<base>.insteadOf` still decides where git goes; the sign-in goes along over `https` only,
//! since over `ssh` (`~/.ssh/config`) and to a local repository (its hooks) git runs programs that
//! hae did not choose. No real forge: every `https` goes to a closed port of this machine.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use hae_team::repo::{self, Askpass, Git};

const ROOT: &str = "HAE_T134_TEAM_ROOT";

/// Run by the test below only, in a process whose HOME is a temporary folder.
#[test]
fn a_t134_clone() {
    let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
        return;
    };
    repo::set_askpass(Some(Askpass {
        program: Some("/usr/bin/false".into()),
        host: "forge.invalid".into(),
        tickets: Some(root.join("tickets")),
        ca_file: None,
        direct: false,
    }));
    let clone = Git::Clone {
        remote: "https://forge.invalid/acme/team".into(),
        dir: root.join("team/clone").display().to_string(),
    };
    let done = repo::run(None, &clone, 30);
    println!("cloned: {}", done.is_ok());
}

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

#[test]
fn the_sign_in_goes_along_over_https_only() {
    for (base, cloned, ticket) in [
        ("https://mirror.invalid/", false, true),
        ("git@forge.invalid:", false, false),
        ("file://ROOT/bare/", true, false),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (bare, work) = (root.join("bare/acme/team"), root.join("work"));
        for dir in [&bare, &work, &root.join("team")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        git(&bare, &["init", "--bare", "-q", "-b", "main"]);
        git(&work, &["init", "-q", "-b", "main"]);
        let me = ["-c", "user.name=t", "-c", "user.email=t@t.invalid"];
        git(
            &work,
            &[&me[..], &["commit", "-q", "--allow-empty", "-m", "one"]].concat(),
        );
        git(&work, &["push", "-q", bare.to_str().unwrap(), "main"]);
        let base = base.replace("ROOT", root.to_str().unwrap());
        // `core.sshCommand` is a program of the config: never started.
        std::fs::write(
            root.join(".gitconfig"),
            format!(
                "[http]\n\tproxy = http://127.0.0.1:9\n[core]\n\tsshCommand = touch '{0}/config-ran';\n\
                 [url \"{base}\"]\n\tinsteadOf = https://forge.invalid/\n",
                root.display()
            ),
        )
        .unwrap();
        // The person's own environment names the `ssh` of this test: it writes down what it was given.
        let ssh = root.join("ssh");
        std::fs::write(
            &ssh,
            format!("#!/bin/sh\nenv > '{}/ssh-env'\nexit 1\n", root.display()),
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "a_t134_clone", "--nocapture"])
            .env(ROOT, &root)
            .env("HOME", &root)
            .env("GIT_SSH", &ssh);
        for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"] {
            child.env_remove(name);
        }
        let out = child.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            said.contains(&format!("cloned: {cloned}")),
            "{base}: {said}"
        );
        assert_eq!(root.join("tickets").exists(), ticket, "{base}: a ticket");
        assert!(!root.join("config-ran").exists(), "{base}");
        let env = std::fs::read_to_string(root.join("ssh-env"));
        assert_eq!(env.is_ok(), base.starts_with("git@"), "{base}: ssh ran");
        assert!(
            !env.unwrap_or_default().contains("HAE_GIT_ASKPASS"),
            "{base}: ssh was given the sign-in's ticket"
        );
    }
}
