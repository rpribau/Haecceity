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
    // T107-010: a lead approves it by the id `/ontology` lists
    assert!(team(&lead, &configured, &["sync"]).await.success);
    let lead_paths = hae_team::TeamPaths::new(&lead.home.path().join("data/hae"), &url);
    let proposals = || hae_team::build::proposals(&lead_paths, 1).unwrap();
    let id = proposals()[0].id.clone();
    let run = team(&lead, &configured, &["ontology", "approve", &id, "--json"]).await;
    assert_eq!(json_line(&run)["outcome"], "pushed", "{run:?}");
    assert!(proposals().is_empty());
    let vocabulary = hae_team::build::vocabulary(&lead_paths, 1)
        .unwrap()
        .unwrap();
    assert!(vocabulary.concept("payments").is_some());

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

    // A session this project's store does not hold builds nothing, and says so (T103-010).
    let run = team(
        &alice,
        &configured,
        &["publish", "--session", "nope", "--json"],
    )
    .await;
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(json_line(&run)["outcome"], "none", "{run:?}");
    // Nor is a withdraw or a replacement of what the team does not have (T98-001, T98-002).
    let run = team(&alice, &configured, &["withdraw", "nope"]).await;
    assert!(
        !run.success && run.stderr.contains("has no record nope"),
        "{run:?}"
    );
    let run = team(
        &lead,
        &configured,
        &[
            "directive",
            "new",
            "--title",
            "T",
            "--body",
            "B",
            "--supersedes",
            "nope",
        ],
    )
    .await;
    assert!(
        !run.success && run.stderr.contains("no directive nope"),
        "{run:?}"
    );

    let run = team(&alice, &configured, &["rebuild", "--json"]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(json_line(&run)["withheld"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_team() {
    let p = Project::new();
    let run = team(&p, &json!({}), &["status"]).await;
    assert!(run.success, "{run:?}");
    assert_eq!(run.stdout, "no team yet\n");
    let run = team(&p, &json!({}), &["status", "--json"]).await;
    let status: hae_team::TeamStatus = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!((status.team, status.role), (None, hae_team::Role::None));
    let run = team(&p, &json!({}), &["sync"]).await;
    assert!(
        !run.success && run.stderr.contains("no team yet"),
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
    // A `git` that records each call in a file of its own (arguments and environment), answers
    // Haecceity's version check (T49-010) as a supported git and the config reads before the
    // clone as a git with nothing set (T134-005), and asks its askpass like git does when it was
    // given one, then fails.
    let bin = p.home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let calls = p.home.path().join("git-calls");
    std::fs::create_dir_all(&calls).unwrap();
    let script = format!(
        "#!/bin/sh\n\
         log='{calls}'/$$\n\
         {{ echo \"ARGS $*\"; env; }} >> \"$log\"\n\
         if [ \"$1\" = --version ]; then echo 'git version 2.56.0'; exit 0; fi\n\
         case \" $* \" in\n\
           *' config '*) exit 0 ;;\n\
           *' ls-remote --get-url '*) for last; do :; done; echo \"$last\"; exit 0 ;;\n\
         esac\n\
         if [ -n \"$GIT_ASKPASS\" ]; then\n\
           echo \"USER $(\"$GIT_ASKPASS\" \"Username for 'https://github.com': \")\" >> \"$log\"\n\
           echo \"PASS $(\"$GIT_ASKPASS\" \"Password for 'https://x-access-token@github.com': \")\" >> \"$log\"\n\
           echo \"EVIL $(\"$GIT_ASKPASS\" \"Password for 'https://evil.example': \")\" >> \"$log\"\n\
         fi\n\
         echo 'fatal: repository not found' >&2\n\
         exit 128\n",
        calls = calls.display()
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
    // The sign-in goes to the clone and to no other call, whatever was run before it.
    let mut signed_in = 0;
    for entry in std::fs::read_dir(&calls).unwrap() {
        let log = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let (asked, rest): (Vec<&str>, Vec<&str>) = log.lines().partition(|l| {
            l.starts_with("USER ") || l.starts_with("PASS ") || l.starts_with("EVIL ")
        });
        assert!(
            !rest.iter().any(|l| l.contains(token)),
            "the token in git's argv or environment: {log}"
        );
        if !rest.iter().any(|l| l.starts_with("HAE_GIT_ASKPASS")) {
            assert!(!rest.iter().any(|l| l.starts_with("GIT_ASKPASS=")), "{log}");
            assert!(asked.is_empty(), "{log}");
            continue;
        }
        signed_in += 1;
        assert!(
            rest[0].contains(" clone ")
                && rest[0].contains(" https://github.com/acme/team-knowledge "),
            "{log}"
        );
        assert!(
            rest.iter()
                .any(|l| *l == format!("GIT_ASKPASS={}", common::BIN)),
            "{log}"
        );
        assert!(rest.contains(&"HAE_GIT_ASKPASS=github.com"), "{log}");
        assert_eq!(
            asked,
            ["USER x-access-token", &format!("PASS {token}"), "EVIL "]
        );
    }
    assert_eq!(signed_in, 1, "one clone with the sign-in");
    // No file holds the token but the sign-in itself (and this test's record of the answers).
    let mut folders = vec![p.home.path().to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() && path != calls {
                folders.push(path);
            } else if kind.is_file() && path != file {
                let bytes = std::fs::read(&path).unwrap();
                assert!(
                    !bytes.windows(token.len()).any(|w| w == token.as_bytes()),
                    "the token in {}",
                    path.display()
                );
            }
        }
    }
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

/// GT4 (§3.7 items 1 to 4, audit findings 10 and 11): the team on a Gitea over HTTPS with a
/// private root, as the owner's exit test runs it. The fake Gitea over TLS as
/// `forge."localhost:<port>"` (`allow_private`, `ca_file`), its git routes behind
/// `git http-backend`, an organisation's team repository, two members with their own homes.
/// `init`, `join` and `roster add` clone, commit and push through hae's askpass; git trusts the
/// test root through `GIT_SSL_CAINFO` only; the repository key has no port and still finds its
/// forge entry; alice's push after her sign-in expired is refreshed through the Gitea path;
/// bob's sync anchors the roster by the compared fingerprint though the Gitea will not tell
/// him alice's role (403); a token without `write:repository` clones and its push names the
/// scope; without the root git's refusal names `ca_file`. No token in any output or file.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_on_a_gitea_over_https_with_a_private_root() {
    use hae_fixture_forge::{
        FakeForge, GITEA_ALICE_TOKEN, GITEA_BOB_TOKEN, GITEA_CLIENT_ID, GITEA_REFRESH_TOKEN, Grant,
    };
    let (alice, bob, carol) = (Project::new(), Project::new(), Project::new());
    let f = FakeForge::start_tls().await;
    gitea_repo(&f, &alice.home.path().join("srv"), "acme", "team-knowledge");
    let carol_token = "eyJhbGciOiJSUzI1NiJ9.eyJjYXJvbCJ9.fake-gitea-carol-read-only";
    let planted = "eyJhbGciOiJSUzI1NiJ9.eyJvbGQifQ.planted-expired-access";
    f.with(|s| {
        let mut repo = s.repos["alice/team-knowledge"].clone();
        repo["full_name"] = json!("acme/team-knowledge");
        repo["owner"] =
            json!({"id": 3, "login": "acme", "username": "acme", "type": "Organization"});
        s.repos.insert("acme/team-knowledge".into(), repo);
        for (login, role) in [("alice", "admin"), ("bob", "write"), ("carol", "write")] {
            s.roles
                .insert(("acme/team-knowledge".into(), login.into()), role.into());
        }
        s.tokens.insert(carol_token.into(), "carol".into());
        s.gitea
            .scopes
            .insert(carol_token.into(), "read:user read:repository".into());
        s.gitea.refresh.insert(
            GITEA_REFRESH_TOKEN.into(),
            Grant {
                login: "alice".into(),
                scope: String::new(),
                used: false,
            },
        );
    });
    let host = f.url().trim_start_matches("https://").to_owned();
    let remote = format!("{}/acme/team-knowledge.git", f.url());
    let entry = json!({"kind": "gitea", "client_id": GITEA_CLIENT_ID, "allow_private": true,
                       "ca_file": FakeForge::root_pem_path()});
    let none = json!({"forge": {&host: entry}});
    let configured = json!({"forge": {&host: entry}, "team": {"repository": remote}});
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    gitea_sign_in(&alice, &host, "alice", GITEA_ALICE_TOKEN, None, None);
    gitea_sign_in(&bob, &host, "bob", GITEA_BOB_TOKEN, None, None);
    gitea_sign_in(&carol, &host, "carol", carol_token, None, None);
    let secrets = [
        GITEA_ALICE_TOKEN,
        GITEA_BOB_TOKEN,
        GITEA_REFRESH_TOKEN,
        carol_token,
        planted,
    ];
    let clean = |run: &Run| {
        for s in secrets {
            assert!(
                !run.stdout.contains(s) && !run.stderr.contains(s),
                "{run:?}"
            );
        }
    };

    // alice: init over HTTPS, Gitea's wording (the remote's key has no port, its entry has).
    let run = team(&alice, &none, &["init", &remote, "--as", "localhost/alice"]).await;
    clean(&run);
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains("on Gitea: the team repository › Settings › Branches › protect main: allow pushes, no force push, no protected file patterns, no required signed commits"),
        "{run:?}"
    );
    assert!(!run.stdout.contains("CODEOWNERS"), "{run:?}");
    let alice_fp = fingerprint(&run, "your lead key");

    // bob: join with the compared lead key; Gitea's key advice, the roster first.
    let run = team(
        &bob,
        &none,
        &[
            "join",
            &remote,
            "--as",
            "localhost/bob",
            "--lead-key",
            &alice_fp,
        ],
    )
    .await;
    clean(&run);
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains("Gitea has no signing-only keys"),
        "{run:?}"
    );
    assert!(
        !run.stdout.contains("never add it as an authentication key"),
        "{run:?}"
    );
    let bob_fp = fingerprint(&run, "your publishing key");

    // alice's sign-in has expired: the askpass refreshes it through the Gitea's own rule.
    gitea_sign_in(
        &alice,
        &host,
        "alice",
        planted,
        Some(GITEA_REFRESH_TOKEN),
        Some(now - 10),
    );
    let run = team(
        &alice,
        &configured,
        &["roster", "add", "bob", "--key", &bob_fp, "--json"],
    )
    .await;
    clean(&run);
    assert!(run.success, "{run:?}");
    assert_eq!(json_line(&run)["outcome"], "pushed", "{run:?}");
    let kept: Value = serde_json::from_str(
        &std::fs::read_to_string(
            alice
                .home
                .path()
                .join(format!("data/hae/forge-auth/{host}/alice.json")),
        )
        .unwrap(),
    )
    .unwrap();
    let fresh = kept["access_token"].as_str().unwrap().to_owned();
    assert!(
        fresh != planted && f.with(|s| s.tokens.get(&fresh).cloned()).as_deref() == Some("alice"),
        "{kept}"
    );
    assert_ne!(
        kept["refresh_token"], GITEA_REFRESH_TOKEN,
        "the new pair is kept: {kept}"
    );
    assert!(kept["expires_at"].as_u64().unwrap() > now + 3_000, "{kept}");

    // bob: the sync finds the forge from the portless key, is refused alice's role, and the
    // roster anchored by the compared fingerprint decides.
    let run = team(&bob, &configured, &["sync", "--json"]).await;
    clean(&run);
    assert!(run.success, "{run:?}");
    assert_eq!(json_line(&run)["withheld"], json!([]), "{run:?}");
    assert!(
        f.seen().iter().any(|s| s
            .uri
            .contains("/repos/acme/team-knowledge/collaborators/alice/permission")
            && s.status == 403),
        "the forge was asked and said no: {:?}",
        f.seen()
            .iter()
            .map(|s| (&s.uri, s.status))
            .collect::<Vec<_>>()
    );
    let run = team(&bob, &configured, &["status", "--json"]).await;
    let status: hae_team::TeamStatus = serde_json::from_str(run.stdout.trim()).unwrap();
    assert_eq!(status.role, hae_team::Role::Member, "{run:?}");

    // carol: a token without write:repository clones, and the push names the scope.
    let run = team(&carol, &none, &["join", &remote, "--as", "localhost/carol"]).await;
    clean(&run);
    assert!(run.success, "{run:?}");
    assert!(
        run.stdout.contains("joined locally")
            && run
                .stdout
                .contains("the token lacks scope write:repository"),
        "{run:?}"
    );

    // Without the root git's refusal names ca_file (and never turns verification off).
    let carol2 = Project::new();
    gitea_sign_in(&carol2, &host, "carol", carol_token, None, None);
    let bare = json!({"forge": {&host: {"kind": "gitea", "client_id": GITEA_CLIENT_ID, "allow_private": true}}});
    let run = team(
        &carol2,
        &bare,
        &["join", &remote, "--as", "localhost/carol"],
    )
    .await;
    clean(&run);
    assert!(!run.success, "{run:?}");
    assert!(
        run.stderr.contains(&format!(
            "git does not trust {host}'s certificate: choose its certificate in the web page (Settings › Team and forges › {host})"
        )),
        "{run:?}"
    );
    assert!(!run.stderr.contains("sslVerify"), "{run:?}");

    // No token in any file of any home but the sign-in files themselves.
    for p in [&alice, &bob, &carol, &carol2] {
        let mut stack = vec![p.home.path().to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = e.path();
                if path.ends_with("forge-auth") || path.ends_with("srv") {
                    continue;
                }
                if e.file_type().unwrap().is_dir() {
                    stack.push(path);
                } else if let Ok(bytes) = std::fs::read(&path) {
                    let text = String::from_utf8_lossy(&bytes);
                    for s in secrets.iter().copied().chain([fresh.as_str()]) {
                        assert!(!text.contains(s), "{} holds a token", path.display());
                    }
                }
            }
        }
    }
}

/// T58-003: a forge's redirect is an error for the team clone's git too, and the second host
/// sees nothing. T58-004: without a sign-in git still gets the host's root and the advice names
/// no placeholder.
#[tokio::test(flavor = "multi_thread")]
async fn git_follows_no_redirect_and_keeps_the_root_without_a_sign_in() {
    use hae_fixture_forge::{FakeForge, GITEA_ALICE_TOKEN, GITEA_CLIENT_ID};
    let p = Project::new();
    let a = FakeForge::start_tls().await;
    let b = FakeForge::start_tls().await;
    gitea_repo(&b, &p.home.path().join("srvb"), "alice", "team-knowledge");
    gitea_repo(&a, &p.home.path().join("srva"), "alice", "team-knowledge");
    let host = a.url().trim_start_matches("https://").to_owned();
    let remote = format!("{}/alice/team-knowledge.git", a.url());
    let entry = json!({"kind": "gitea", "client_id": GITEA_CLIENT_ID, "allow_private": true,
                       "ca_file": FakeForge::root_pem_path()});
    let config = json!({"forge": {&host: entry}});
    let args = ["team", "init", &remote, "--as", "localhost/alice"];
    // No sign-in: git trusts the root, reaches the forge, and its refusal is not about a certificate.
    let run = hae(&p, &config, &args).await;
    assert!(
        !run.stderr.contains("<host>") && !run.stderr.contains("trust"),
        "{}",
        run.stderr
    );
    assert!(
        a.seen().iter().any(|s| s.uri.contains("info/refs")),
        "{:?}",
        a.seen()
    );
    gitea_sign_in(&p, &host, "alice", GITEA_ALICE_TOKEN, None, None);
    a.with(|s| s.gitea.redirect_everything_to = Some(b.url()));
    let run = hae(&p, &config, &args).await;
    assert!(!run.success);
    assert!(run.stderr.contains("redirect"), "{}", run.stderr);
    assert!(b.seen().is_empty(), "{:?}", b.seen());
}

/// TS1 (V0.3.1 §12.1, the gap): a session's child cannot run `hae team init` or `join`; nothing
/// is cloned and no key is made.
#[tokio::test(flavor = "multi_thread")]
async fn init_and_join_refuse_under_a_session() {
    let p = Project::new();
    let url = bare(&p);
    for verb in ["init", "join"] {
        let run = hae_env(
            &p,
            &json!({}),
            &["team", verb, &url, "--as", "github.com/a"],
            &[(hae_protocol::UNDER_SESSION, "1")],
        )
        .await;
        assert!(!run.success, "{verb}: {run:?}");
        assert!(run.stderr.contains("session"), "{verb}: {run:?}");
    }
    assert!(!p.home.path().join("data/hae/team").exists());
}

/// T78-001: `hae team init` at a terminal writes the config line itself; without a terminal (every
/// other test here) it prints the line for the person to add.
#[tokio::test(flavor = "multi_thread")]
async fn init_at_a_terminal_writes_the_team_to_the_user_config() {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::io::Read;

    let p = Project::new();
    let url = bare(&p);
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 200,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut cmd = CommandBuilder::new(common::BIN);
    cmd.args(["team", "init", &url, "--as", "github.com/bob"]);
    cmd.cwd(&p.dir);
    cmd.env_clear();
    cmd.env("PATH", std::env::var("PATH").unwrap_or_default());
    cmd.env("HOME", p.home.path());
    for (var, dir) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(var, p.home.path().join(dir));
    }
    let mut child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    let output = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let _ = reader.read_to_end(&mut out); // ends with an error on Linux once the child exits
        String::from_utf8_lossy(&out).into_owned()
    });
    assert!(child.wait().unwrap().success());
    let output = output.await.unwrap();
    assert!(output.contains("wrote `\"team\""), "{output}");
    let written = std::fs::read_to_string(p.home.path().join("config/hae/hae.jsonc")).unwrap();
    assert!(written.contains(&url), "{written}");
}

// ── TX1 (docs/design/V0.3.2-PART-B.md §2): `hae team export` ──

/// A team of one with two cards on this machine; its config.
async fn board(p: &Project) -> Value {
    use hae_knowledge::{Batch, Evidence, NewEdge, NewNode, NodeKind, Origin, Relation};
    use hae_knowledge::{SqliteStore, Store, Trust};
    let url = bare(p);
    let run = team(p, &json!({}), &["init", &url, "--as", "github.com/lead"]).await;
    assert!(run.success, "{run:?}");
    let config = json!({"team": {"repository": url}});
    let run = team(p, &config, &["sync"]).await;
    assert!(run.success, "{run:?}");
    let paths = hae_team::TeamPaths::new(&p.home.path().join("data/hae"), &url);
    let store = SqliteStore::open(&paths.store_dir(), &paths.clone_dir(), 1).unwrap();
    let mut batch = Batch::default();
    for n in [7, 8] {
        batch.nodes.push(NewNode {
            key: format!("card:github.com/acme/billing#{n}"),
            kind: NodeKind::Card,
            label: format!("Card <{n}>"),
            text: String::new(),
            origin: Origin::Det,
            source: "team".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: 1,
            extra: json!({"number": n}),
            trust: Trust::Structural,
            author: None,
            packet: None,
        });
        batch.edges.push(NewEdge {
            src_key: format!("card:github.com/acme/billing#{n}"),
            dst_key: paths.key(),
            relation: Relation::MemberOf,
            origin: Origin::Det,
            source: "team".into(),
            confidence: 1.0,
            evidence: Evidence::default(),
            valid_from: 1,
            trust: Trust::Structural,
            author: None,
            packet: None,
            extra: json!({}),
        });
    }
    store.apply(batch, 1).unwrap();
    config
}

#[tokio::test(flavor = "multi_thread")]
async fn export_writes_the_file_and_refuses_to_replace_one() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    let run = team(&p, &json!({}), &["export"]).await;
    assert!(
        !run.success && run.stderr.contains("no team yet"),
        "{run:?}"
    );
    let config = board(&p).await;
    let files = || {
        let mut names: Vec<String> = (std::fs::read_dir(&p.dir).unwrap())
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.contains("html"))
            .collect();
        names.sort();
        names
    };
    let run = team(&p, &config, &["export"]).await;
    assert!(run.success, "{run:?}");
    let [name] = &files()[..] else {
        panic!("{:?}", files())
    };
    assert_eq!(
        run.stdout,
        format!("wrote {name} (2 cards in 5 lanes; the forge was never read)\n")
    );
    assert!(name.starts_with("hae-board-"), "{name}");
    let html = std::fs::read_to_string(p.path(name)).unwrap();
    assert!(html.contains("Card &lt;7&gt;") && html.contains("Card &lt;8&gt;"));
    let mode = |n: &str| p.path(n).metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(name) & !0o644, 0, "{:o}", mode(name));

    // There already: the default name and a named one are refused, and stay as they are.
    let run = team(&p, &config, &["export"]).await;
    assert!(
        !run.success && run.stderr.contains("already there"),
        "{run:?}"
    );
    p.write("mine.html", "mine");
    let run = team(&p, &config, &["export", "--out", "mine.html"]).await;
    assert!(!run.success && run.stderr.contains("--force"), "{run:?}");
    assert_eq!(
        std::fs::read_to_string(p.path("mine.html")).unwrap(),
        "mine"
    );
    let run = team(&p, &config, &["export", "--out", "mine.html", "--force"]).await;
    assert!(run.success, "{run:?}");
    let now = std::fs::read_to_string(p.path("mine.html")).unwrap();
    assert!(now.starts_with("<!doctype html>"));
    // Nothing is left beside them.
    assert_eq!(files(), [name.clone(), "mine.html".into()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn export_under_a_session_is_refused() {
    let p = Project::new();
    let config = board(&p).await;
    let mark = [(hae_protocol::UNDER_SESSION, "1")];
    let args = ["team", "export", "--out", "board.html"];
    let run = hae_env(&p, &config, &args, &mark).await;
    assert!(!run.success && run.stderr.contains("session"), "{run:?}");
    assert!(!p.path("board.html").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn export_through_a_link_is_refused() {
    let p = Project::new();
    let config = board(&p).await;
    p.write("target.txt", "kept");
    for (link, to) in [
        ("to-a-file.html", "target.txt"),
        ("to-nothing.html", "new.txt"),
    ] {
        std::os::unix::fs::symlink(p.path(to), p.path(link)).unwrap();
        for force in [&[][..], &["--force"]] {
            let args = [&["export", "--out", link], force].concat();
            let run = team(&p, &config, &args).await;
            assert!(!run.success && run.stderr.contains("is a link"), "{run:?}");
        }
        assert!(p.path(link).is_symlink());
    }
    assert_eq!(
        std::fs::read_to_string(p.path("target.txt")).unwrap(),
        "kept"
    );
    assert!(!p.path("new.txt").exists());
}
