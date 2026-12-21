//! TK2: `hae team init|join|roster|sync|status|publish|ontology|directive` against the
//! built binary over a bare `file://` repository (docs/design/KNOWLEDGE-CORE-2.md §12 row
//! Binary): two people, each their own HOME and data directory; `--json` shapes. No API key,
//! no network, no forge, no model.
#![cfg(unix)]

mod common;

use std::process::Command;

use common::*;
use serde_json::{Value, json};

fn bare(p: &Project) -> String {
    let dir = p.home.path().join("team.git");
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new("git")
        .args(["init", "--bare", "-q", "-b", "main"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    format!("file://{}", dir.display())
}

async fn team(p: &Project, config: &Value, args: &[&str]) -> Run {
    let args: Vec<&str> = [&["team"], args].concat();
    hae(p, config, &args).await
}

fn json_line(run: &Run) -> Value {
    serde_json::from_str(run.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {run:?}"))
}

/// `SHA256:…` after `prefix` on one of the lines.
fn fingerprint(run: &Run, prefix: &str) -> String {
    let line = run
        .stdout
        .lines()
        .find(|l| l.contains(prefix))
        .unwrap_or_else(|| panic!("{run:?}"));
    let at = line.find("SHA256:").unwrap();
    line[at..]
        .trim_end_matches([')', ':'])
        .split_whitespace()
        .next()
        .unwrap()
        .trim_end_matches([')', ':'])
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn two_people_init_join_vouch_sync_and_a_directive() {
    let lead = Project::new();
    let alice = Project::new();
    let url = bare(&lead);
    let none = json!({});
    let configured = json!({"team": {"repository": url}});

    let run = team(&lead, &none, &["init", &url, "--as", "github.com/lead"]).await;
    assert!(run.success, "{run:?}");
    let lead_fp = fingerprint(&run, "your lead key");
    assert!(run.stdout.contains("CODEOWNERS"), "{run:?}");
    assert!(
        run.stdout.contains("\"team\": {\"repository\""),
        "the config hint: {run:?}"
    );

    let run = team(
        &alice,
        &none,
        &[
            "join",
            &url,
            "--as",
            "github.com/alice",
            "--name",
            "Alice",
            "--lead-key",
            &lead_fp,
        ],
    )
    .await;
    assert!(run.success, "{run:?}");
    let alice_fp = fingerprint(&run, "your publishing key");
    assert!(run.stdout.contains("ssh-ed25519 "), "{run:?}");
    assert!(
        run.stdout.contains("never add it as an authentication key"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .contains(&format!("hae team roster add alice --key {alice_fp}")),
        "{run:?}"
    );
    // The private key is 0600 under the data directory, never printed.
    assert!(!run.stdout.contains("PRIVATE KEY"));

    let run = team(
        &lead,
        &configured,
        &["roster", "add", "alice", "--key", &alice_fp, "--json"],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert_eq!(json_line(&run)["outcome"], "pushed", "{run:?}");

    let run = team(&alice, &configured, &["sync", "--json"]).await;
    assert!(run.success, "{run:?}");
    let out = json_line(&run);
    assert_eq!(out["withheld"], json!([]), "{out}");
    assert!(out["applied"].as_u64().unwrap() >= 3, "{out}");

    let run = team(&alice, &configured, &["status", "--json"]).await;
    let status: hae_team::TeamStatus = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(status.role, hae_team::Role::Member);
    // TK6: the whole roster, leads first
    let people: Vec<(&str, hae_team::Role)> = status
        .people
        .iter()
        .map(|p| (p.account.as_str(), p.role))
        .collect();
    assert_eq!(
        people,
        [
            ("acct:github.com/lead", hae_team::Role::Lead),
            ("acct:github.com/alice", hae_team::Role::Member)
        ]
    );
    assert_eq!(status.account.as_deref(), Some("acct:github.com/alice"));
    let info = status.team.unwrap();
    assert_eq!(
        (info.roster_version, info.vocabulary_version),
        (Some(2), Some(1))
    );

    // A member may not write the vocabulary or a directive; anyone may propose.
    let run = team(&alice, &configured, &["ontology", "new", "Payments"]).await;
    assert!(
        !run.success && run.stderr.contains("only a lead"),
        "{run:?}"
    );
    let run = team(
        &alice,
        &configured,
        &["ontology", "propose", "Payments", "--json"],
    )
    .await;
    assert_eq!(json_line(&run)["outcome"], "pushed", "{run:?}");

    let run = team(
        &lead,
        &configured,
        &["ontology", "new", "Error model", "--json"],
    )
    .await;
    assert_eq!(json_line(&run)["outcome"], "pushed", "{run:?}");
    let run = team(
        &lead,
        &configured,
        &[
            "directive",
            "new",
            "--title",
            "Use the shared error type",
            "--body",
            "Map errors at the boundary.",
            "--important",
            "--applies-to",
            "concept:error-model",
        ],
    )
    .await;
    assert!(
        run.success && run.stdout.starts_with("directive published"),
        "{run:?}"
    );

    let run = team(&alice, &configured, &["sync"]).await;
    assert!(run.success, "{run:?}");
    assert!(run.stdout.contains("1 new team directive(s)"), "{run:?}");

    // A session this project's store does not hold builds nothing, and says so.
    let run = team(
        &alice,
        &configured,
        &["publish", "--session", "nope", "--json"],
    )
    .await;
    assert!(run.success, "{run:?}");
    assert_eq!(json_line(&run)["outcome"], "none", "{run:?}");

    let run = team(&alice, &configured, &["rebuild", "--json"]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(json_line(&run)["withheld"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_team() {
    let p = Project::new();
    let run = team(&p, &json!({}), &["status"]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.stdout, "no team is configured (team.repository)\n");
    let run = team(&p, &json!({}), &["status", "--json"]).await;
    let status: hae_team::TeamStatus = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!((status.team, status.role), (None, hae_team::Role::None));
    let run = team(&p, &json!({}), &["sync"]).await;
    assert!(
        !run.success && run.stderr.contains("no team is configured"),
        "{run:?}"
    );
    // Joining an empty repository: a lead runs init first.
    let url = bare(&p);
    let run = team(&p, &json!({}), &["join", &url, "--as", "github.com/a"]).await;
    assert!(!run.success && run.stderr.contains("init"), "{run:?}");
}

/// TK6 (audit F13): with an `https` team remote and a stored `hae forge login` token,
/// hae is git's `GIT_ASKPASS` for the clone, fetch and push: git gets the token by asking,
/// and it is in no argument, no environment variable and no output. A prompt for another host
/// gets nothing.
#[tokio::test(flavor = "multi_thread")]
async fn the_team_clone_asks_hae_for_the_forge_token() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let forge = hae_fixture_forge::FakeForge::start().await;
    // A token the fake forge knows (an unknown one is refused and marked so by the adapter).
    let token = hae_fixture_forge::ALICE_TOKEN;
    let auth = p.home.path().join("data/hae/forge-auth/github.com");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::set_permissions(&auth, std::fs::Permissions::from_mode(0o700)).unwrap();
    let file = auth.join("alice.json");
    std::fs::write(
        &file,
        json!({"host": "github.com", "login": "alice", "access_token": token}).to_string(),
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    // A `git` that records what it was given, asks its askpass like git does, then fails. It
    // answers Haecceity's version check (T49-010) as a supported git.
    let bin = p.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = p.home.path().join("git.log");
    let script = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = --version ]; then echo 'git version 2.56.0'; exit 0; fi\n\
         {{ echo \"ARGS $*\"; env; }} >> '{log}'\n\
         if [ -n \"$GIT_ASKPASS\" ]; then\n\
           echo \"USER $(\"$GIT_ASKPASS\" \"Username for 'https://github.com': \")\" >> '{log}'\n\
           echo \"PASS $(\"$GIT_ASKPASS\" \"Password for 'https://x-access-token@github.com': \")\" >> '{log}'\n\
           echo \"EVIL $(\"$GIT_ASKPASS\" \"Password for 'https://evil.example': \")\" >> '{log}'\n\
         fi\n\
         echo 'fatal: repository not found' >&2\n\
         exit 128\n",
        log = log.display()
    );
    let git = bin.join("git");
    std::fs::write(&git, script).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let url = forge.url();
    let run = hae_env(
        &p,
        &json!({}),
        &[
            "team",
            "join",
            "https://github.com/acme/team-knowledge",
            "--as",
            "github.com/alice",
        ],
        &[("PATH", &path), ("HAE_FORGE_TEST_URL", &url)],
    )
    .await;
    assert!(!run.success, "the fake git fails the clone: {run:?}");
    assert!(!run.stdout.contains(token) && !run.stderr.contains(token));
    let log = std::fs::read_to_string(&log).unwrap();
    let (asked, rest): (Vec<&str>, Vec<&str>) = log
        .lines()
        .partition(|l| l.starts_with("USER ") || l.starts_with("PASS ") || l.starts_with("EVIL "));
    assert!(log.contains("ARGS "), "{log}");
    assert!(
        rest.iter()
            .any(|l| *l == format!("GIT_ASKPASS={}", common::BIN)),
        "{log}"
    );
    assert!(rest.contains(&"HAE_GIT_ASKPASS=github.com"), "{log}");
    assert!(
        !rest.iter().any(|l| l.contains(token)),
        "the token in git's argv or environment: {log}"
    );
    assert_eq!(
        asked,
        ["USER x-access-token", &format!("PASS {token}"), "EVIL "]
    );
}

/// TK6 (audit F13): a team repository the forge reports above `team.max_clone_mib` is not
/// cloned.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_repository_above_the_clone_cap_is_refused() {
    let p = Project::new();
    let forge = hae_fixture_forge::FakeForge::start().await;
    forge.with(|s| {
        s.repos.insert(
            "acme/team-knowledge".into(),
            json!({"id": 901, "name": "team-knowledge", "full_name": "acme/team-knowledge",
                   "owner": {"login": "acme", "type": "Organization"},
                   "default_branch": "main", "has_issues": false, "size": 700 * 1024}),
        );
    });
    // A `git` that fails at once: if the check let the clone through, nothing reaches a host.
    let bin = p.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let git = bin.join("git");
    std::fs::write(
        &git,
        "#!/bin/sh\necho 'fatal: the fake git ran' >&2\nexit 128\n",
    )
    .unwrap();
    std::fs::set_permissions(
        &git,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let url = forge.url();
    let config = json!({"forge": {"github.com": {"token_env": "TEAM_PAT"}}});
    let run = hae_env(
        &p,
        &config,
        &[
            "team",
            "join",
            "https://github.com/acme/team-knowledge",
            "--as",
            "github.com/alice",
        ],
        &[
            ("PATH", &path),
            ("HAE_FORGE_TEST_URL", &url),
            ("TEAM_PAT", hae_fixture_forge::ALICE_TOKEN),
        ],
    )
    .await;
    assert!(!run.success, "{run:?}");
    assert!(!run.stderr.contains("the fake git ran"), "{run:?}");
    assert!(
        run.stderr
            .contains("the team repository is 700 MiB, above team.max_clone_mib (512); not cloned"),
        "{run:?}"
    );
    assert!(
        !p.home.path().join("data/hae/team").exists()
            || std::fs::read_dir(p.home.path().join("data/hae/team"))
                .unwrap()
                .flatten()
                .all(|d| !d.path().join("repo").exists()),
        "nothing cloned"
    );
}
