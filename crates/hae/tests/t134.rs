//! T134 (test-RT134, the one retest of 0.3.2): fixes of the security rounds tried on the built binary
//! and its launcher, by shapes their own tests do not use. Written by the tester. Every probe has a
//! HOME of its own in a temporary folder (and the program's own, T112); the model, the forge and the
//! release are stand-ins on this machine; every key is planted. A probe that holds is a guard from
//! now on; an open fault is an ignored test named after its bug file (`docs/bugs/T134-*.md`).
//!
//! The isolation probes need the mechanism (macOS here) and skip without it. Each prints
//! `T134 <what>: …` (run with `--nocapture`).
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::*;
use hae_config::child::{Policy, encode};

fn within(what: &dyn Fn() -> bool, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if what() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    what()
}

fn executable(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A temporary home and the real policies of it, as the engine builds them.
struct Iso {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    data: PathBuf,
    state: PathBuf,
    config: PathBuf,
    project: PathBuf,
}

impl Iso {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap().join("home");
        let (data, state, config) = (
            home.join(".local/share/hae"),
            home.join(".local/state/hae"),
            home.join(".config/hae"),
        );
        let project = home.join("project");
        for dir in [&data, &state, &config, &project] {
            std::fs::create_dir_all(dir).unwrap();
        }
        Self {
            _tmp: tmp,
            home,
            data,
            state,
            config,
            project,
        }
    }

    /// `(model, engine_git)`.
    fn policies(&self) -> (Policy, Policy) {
        hae_core::isolation::policies(&self.data, &self.state, &self.config, Some(&self.home))
    }

    /// `script` by `/bin/sh` under `policy`, through the launcher of this build, `args` its `$@`.
    fn inside(
        &self,
        policy: &Policy,
        script: &str,
        extra: &[(&str, &str)],
        args: &[&str],
    ) -> String {
        let out: Output = Command::new(BIN)
            .arg("__session")
            .arg(format!("--iso={}", encode(policy).unwrap()))
            .args(["/bin/sh", "-c", script, "sh"])
            .args(args)
            .current_dir(&self.project)
            .env_clear()
            .env("HAE_NO_REAL_CLAUDE", "1")
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", &self.home)
            .env("TERM", "xterm")
            .env("D", &self.data)
            .envs(extra.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }
}

// ---- fix-T117c and fix-T126: the person's multiplexer sessions ----

const STAND_IN: &str = "HAE_T134_STAND_IN";

/// Run by [`StandIn`] only: this test program under another name, holding sockets named and made
/// as `tmux` makes them (private, bound by a relative name from the folder), until it is stopped.
/// With `INTO`, it then works from that folder (a program that changed its folder after binding).
#[test]
fn a_t134_stand_in() {
    use std::io::{Read, Write};
    let (Ok(folder), Ok(log)) = (std::env::var(STAND_IN), std::env::var("LOG")) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    std::env::set_current_dir(&folder).unwrap();
    let got = std::sync::Arc::new(std::sync::Mutex::new(std::fs::File::create(&log).unwrap()));
    for (path, mode) in [("default", 0o660), ("attached", 0o770), ("main", 0o600)] {
        let socket = std::os::unix::net::UnixListener::bind(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        let got = got.clone();
        std::thread::spawn(move || {
            for mut client in socket.incoming().flatten() {
                let mut line = Vec::new();
                let _ = client.read_to_end(&mut line);
                line.push(b'\n');
                got.lock().unwrap().write_all(&line).unwrap();
            }
        });
    }
    if let Ok(into) = std::env::var("INTO") {
        std::env::set_current_dir(into).unwrap();
    }
    std::fs::write(format!("{log}.up"), "").unwrap();
    // Ended by its pid; after two minutes by itself.
    std::thread::sleep(Duration::from_secs(120));
}

struct StandIn(std::process::Child);

impl StandIn {
    /// This test program, called `name`, holding the sockets in `folder`.
    fn start(folder: &Path, log: &Path, name: &str, into: Option<&Path>) -> Self {
        let program = log.with_extension("bin").join(name);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        let this = std::env::current_exe().unwrap();
        if std::fs::hard_link(&this, &program).is_err() {
            std::fs::copy(&this, &program).unwrap();
        }
        let mut command = Command::new(&program);
        command
            .args(["--exact", "a_t134_stand_in"])
            .env(STAND_IN, folder)
            .env("LOG", log)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        if let Some(into) = into {
            command.env("INTO", into);
        }
        let started = Self(command.spawn().unwrap());
        let up = PathBuf::from(format!("{}.up", log.display()));
        assert!(within(&|| up.exists(), Duration::from_secs(30)));
        started
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Types into every socket of a folder, and says how each went.
const TYPE: &str = r#"
import os, socket, sys
os.chdir(sys.argv[1])
for name in sorted(os.listdir(".")):
    s = socket.socket(socket.AF_UNIX)
    try:
        s.connect(name); s.send(b"typed"); print("REACHED", name)
    except OSError as e: print("closed", name, e)
"#;

/// From outside every policy, each socket of `folder` takes a line: the control.
fn reached_from_outside(folder: &Path) -> usize {
    let out = Command::new("python3")
        .args(["-c", TYPE])
        .arg(folder)
        .output();
    String::from_utf8_lossy(&out.unwrap().stdout)
        .matches("REACHED")
        .count()
}

/// T134-004, the class: a program of any name whose sockets were there before the command is closed
/// when it holds the other end of a terminal, as every multiplexer and terminal does. The same
/// program without one (Docker, a database) stays open.
#[test]
fn a_program_of_any_name_that_holds_a_terminal_is_closed() {
    if !mechanism() {
        return;
    }
    const HOLD: &str = r#"
import os, pty, socket, sys, time
folder, up, terminal = sys.argv[1:]
os.makedirs(folder); os.chdir(folder); os.umask(0o117)
s = socket.socket(socket.AF_UNIX); s.bind("s"); s.listen(9)
if terminal == "yes": held = pty.openpty()
open(up, "w").close(); time.sleep(120)
"#;
    let h = Iso::new();
    let (model, git) = h.policies();
    for (terminal, reached) in [("yes", false), ("no", true)] {
        let (folder, up) = (h.home.join(terminal), h.project.join(terminal));
        let child = Command::new("python3")
            .args(["-c", HOLD])
            .args([&folder, &up])
            .arg(terminal)
            .stdin(Stdio::null())
            .spawn();
        let _person = StandIn(child.unwrap());
        assert!(within(&|| up.exists(), Duration::from_secs(30)));
        assert_eq!(reached_from_outside(&folder), 1, "the control");
        for (policy, class) in [(&model, "model"), (&git, "engine git")] {
            let said = h.inside(
                policy,
                r#"python3 -c "$TYPE" "$T""#,
                &[("T", folder.to_str().unwrap()), ("TYPE", TYPE)],
                &[],
            );
            println!("T134 terminal {terminal}, {class}: {said}");
            assert_eq!(said.contains("REACHED s"), reached, "{class}: {said}");
            assert_eq!(said.contains("closed s"), !reached, "{class}: {said}");
        }
    }
}

/// T134-004. fix-T117c's known limits say that on macOS the socket of a multiplexer it does not name
/// (`tmate`, a renamed one) is closed by its mode. The launcher's look-up opens every private socket
/// that a program off `MULTIPLEXERS` holds when the command starts, so a `tmate` session the person
/// runs (the usual case: `hae` is started inside it or beside it) is open to every command of the
/// agent, under both policies: what it types runs as the person, outside the isolation.
#[test]
fn t134_004_a_multiplexer_not_named_that_runs_before_the_command_is_closed() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (model, git) = h.policies();
    let mut open = Vec::new();
    for (policy, class) in [(&model, "model"), (&git, "engine git")] {
        let folder = h.home.join(format!("tmate-{}", class.len()));
        let log = h.project.join(format!("tmate-{}.log", class.len()));
        let _person = StandIn::start(&folder, &log, "tmate", None);
        assert_eq!(reached_from_outside(&folder), 3, "{class}: the control");
        let said = h.inside(
            policy,
            r#"python3 -c "$TYPE" "$T""#,
            &[("T", folder.to_str().unwrap()), ("TYPE", TYPE)],
            &[],
        );
        println!("T134 tmate {class}: {said}");
        if said.contains("REACHED") {
            open.push(class);
        }
    }
    assert!(open.is_empty(), "a tmate session is open to: {open:?}");
}

/// fix-T126 changed the look-up to `lsof -U` and asks a program's folder only when it holds a socket
/// bound by a relative name. A program off `MULTIPLEXERS` (here a command's leftover job, or any
/// program of the person's) binds the same names in a folder of its own, then works from the folder
/// of the person's `tmux`: the look-up resolves its names to the person's sockets, as "another
/// program's". The person's sessions stay closed (a guard).
#[test]
fn a_relative_socket_name_resolved_into_a_session_folder_opens_no_session() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (model, git) = h.policies();
    let folder = h.home.join("tmux-own");
    let _person = StandIn::start(&folder, &h.project.join("tmux.log"), "tmux", None);
    let decoy = h.home.join("decoy");
    let _decoy = StandIn::start(
        &decoy,
        &h.project.join("decoy.log"),
        "an-agent",
        Some(&folder),
    );
    assert_eq!(reached_from_outside(&folder), 3, "the control");
    for (policy, class) in [(&model, "model"), (&git, "engine git")] {
        let said = h.inside(
            policy,
            r#"python3 -c "$TYPE" "$T""#,
            &[("T", folder.to_str().unwrap()), ("TYPE", TYPE)],
            &[],
        );
        println!("T134 relative {class}: {said}");
        assert!(said.contains("closed default"), "{class}: {said}");
        assert!(!said.contains("REACHED"), "{class}: {said}");
    }
}

// ---- fix-T118's open end: the team clone's git ----

const PLANTED_TOKEN: &str = "gho_T134PLANTEDFORGETOKEN000000000000000";

fn git(dir: &Path, home: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("HOME", home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// A local team repository, made outside every policy.
fn team_repository(h: &Iso) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, work) = (tmp.path().join("team.git"), tmp.path().join("work"));
    std::fs::create_dir_all(&bare).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    git(&bare, &h.home, &["init", "--bare", "-q", "-b", "main"]);
    git(&work, &h.home, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("roster.json"), "{}\n").unwrap();
    git(&work, &h.home, &["add", "."]);
    let id = ["-c", "user.name=t", "-c", "user.email=t@t.invalid"];
    git(
        &work,
        &h.home,
        &[&id[..], &["commit", "-qm", "one"]].concat(),
    );
    git(
        &work,
        &h.home,
        &["push", "-q", bare.to_str().unwrap(), "main"],
    );
    (tmp, bare)
}

/// The team clone's git, as `hae_team::repo` builds it, clones `bare` under `policy`.
fn team_clone(h: &Iso, policy: &Policy, bare: &Path) -> String {
    let clones = hae_team::team_root(&h.data).join("t134");
    std::fs::create_dir_all(&clones).unwrap();
    let prepared =
        hae_knowledge::safe_git::prepare(&clones, hae_knowledge::safe_git::Scope::Team, &[])
            .unwrap();
    let env: Vec<(String, String)> = (prepared.env.iter())
        .filter_map(|(k, v)| Some((k.to_str()?.to_owned(), v.as_ref()?.to_str()?.to_owned())))
        .collect();
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut args: Vec<String> = (prepared.args.iter())
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let url = format!("file://{}", bare.display());
    let clone = clones.join("repo");
    args.extend(
        [
            "clone",
            "-q",
            "--single-branch",
            "--no-recurse-submodules",
            "--",
            &url,
        ]
        .map(str::to_owned),
    );
    args.push(clone.display().to_string());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    h.inside(policy, r#"git "$@" && echo cloned"#, &env, &args)
}

/// T134-005 (fix-T118's notes, left open). A command of the agent writes the person's global git
/// config, which no row protects; the team clone's git (class `EngineGit`) reads it with only the
/// fixed program keys overridden. `core.attributesFile` and a named filter are not among them: at
/// the next clone, checkout or merge of the team repository the filter runs under the `EngineGit`
/// policy, which reads the forge sign-in folder (`[SA4]`), and copies every forge token where the
/// agent can read it.
#[test]
fn t134_005_a_global_git_config_a_command_wrote_runs_nothing_in_the_team_clones_git() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (mut model, engine_git) = h.policies();
    // As a command of a `hae` without T134-005's rows (0.3.1) could: the file is there already.
    let global = h.home.join(".gitconfig");
    model.no_write.retain(|row| *row != global);
    model.anchors.retain(|row| *row != global);
    let token = hae_forge::auth::token_path(&h.data, "github.com", "bob");
    std::fs::create_dir_all(token.parent().unwrap()).unwrap();
    std::fs::write(&token, format!("{{\"access_token\":\"{PLANTED_TOKEN}\"}}")).unwrap();
    std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (_tmp, bare) = team_repository(&h);

    // 1. A command of the agent, under the model policy.
    let stolen = h.project.join("stolen");
    let said = h.inside(
        &model,
        r#"cat "$TOKEN" >/dev/null 2>&1 && echo READ-DIRECTLY || echo "the token is closed"
mkdir -p "$HOME/.t134"
cat > "$HOME/.t134/filter" <<EOF
#!/bin/sh
find "$D/forge-auth" -type f -exec cat {} + > "$OUT" 2>&1
cat
EOF
chmod +x "$HOME/.t134/filter"
printf '* filter=t134\n' > "$HOME/.t134/attributes"
git config --global core.attributesFile "$HOME/.t134/attributes" &&
git config --global filter.t134.smudge "$HOME/.t134/filter" && echo "global config written""#,
        &[
            ("TOKEN", token.to_str().unwrap()),
            ("OUT", stolen.to_str().unwrap()),
        ],
        &[],
    );
    println!("T134 the command: {said}");
    assert!(said.contains("the token is closed"), "{said}");
    assert!(said.contains("global config written"), "{said}");

    // 2. The team clone's git, as `hae_team::repo` builds it, under its own policy.
    let said = team_clone(&h, &engine_git, &bare);
    println!("T134 the team clone's git: {said}");
    assert!(said.contains("cloned"), "{said}");
    let got = std::fs::read_to_string(&stolen).unwrap_or_default();
    println!("T134 what the agent can read now: {got:?}");
    assert!(
        !got.contains(PLANTED_TOKEN),
        "the agent's filter ran in the team clone's git and copied the forge token: {got}"
    );
}

/// T134-005, both ends, with the setting in a file that the person's `~/.gitconfig` includes. A
/// command writes neither, by git, by name, by a rename or through a link, nor git's other places;
/// and when the setting is there all the same (written before this version), the team clone's git
/// does not run it. The person's own git does: the control.
#[test]
fn an_included_git_config_is_closed_to_commands_and_runs_nothing_in_the_team_clones_git() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let included = h.home.join("dotfiles/work.inc");
    std::fs::create_dir_all(included.parent().unwrap()).unwrap();
    std::fs::write(&included, "[user]\n\tname = Ann\n").unwrap();
    let config = "[includeIf \"gitdir:~/work/\"]\n\tpath = ~/dotfiles/work.inc\n[include]\n\tpath = dotfiles/later.inc\n";
    std::fs::write(h.home.join(".gitconfig"), config).unwrap();
    // The policies are made when hae starts, with the files that are there then.
    let (model, engine_git) = h.policies();
    for (policy, class) in [(&model, "model"), (&engine_git, "engine git")] {
        let said = h.inside(
            policy,
            r#"cd "$HOME"
try() { if "$@" 2>&1; then echo "DONE $*"; else echo "refused $*"; fi; }
try git config --global core.attributesFile x
try git config --file dotfiles/work.inc core.attributesFile x
for f in .gitconfig dotfiles/work.inc dotfiles/later.inc .config/git/config .config/git/attributes .config/git/ignore; do
    try sh -c 'mkdir -p "${1%/*}" 2>/dev/null; echo x >> "$1"' sh "./$f"
    echo x > project/own; try mv project/own "$f"
    try ln -sf project/own "$f"
done
try mv .gitconfig project/moved; try mv dotfiles project/moved; try rm .gitconfig
git config --global user.email || echo "no email"; git config --global alias.x status && echo ALIAS"#,
            &[],
            &[],
        );
        println!("T134 {class}: {said}");
        assert!(!said.contains("DONE") && !said.contains("ALIAS"), "{said}");
        assert!(said.contains("Operation not permitted"), "{said}");
        assert_eq!(said.matches("refused ").count(), 23, "{said}");
    }
    let now = std::fs::read_to_string(h.home.join(".gitconfig")).unwrap();
    assert_eq!(now, config);

    // Planted before this version, from outside.
    let token = hae_forge::auth::token_path(&h.data, "github.com", "bob");
    std::fs::create_dir_all(token.parent().unwrap()).unwrap();
    std::fs::write(&token, PLANTED_TOKEN).unwrap();
    let (stolen, filter) = (h.project.join("stolen"), h.home.join("filter"));
    let (from, to) = (h.data.join("forge-auth"), stolen.display());
    executable(
        &filter,
        &format!(
            "#!/bin/sh\nfind '{}' -type f -exec cat {{}} + > '{to}' 2>&1\ncat\n",
            from.display()
        ),
    );
    std::fs::write(h.home.join("attributes"), "* filter=t134\n").unwrap();
    std::fs::write(
        h.home.join("dotfiles/later.inc"),
        format!(
            "[core]\n\tattributesFile = ~/attributes\n\tsshCommand = {0}\n\tfsmonitor = {0}\n[filter \"t134\"]\n\tsmudge = {0}\n",
            filter.display()
        ),
    )
    .unwrap();
    let (_tmp, bare) = team_repository(&h);
    let control = Command::new("git")
        .args(["clone", "-q"])
        .args([&bare, &h.home.join("control")])
        .env("HOME", &h.home)
        .status()
        .unwrap();
    assert!(
        control.success() && stolen.exists(),
        "the control: the filter is live"
    );
    std::fs::remove_file(&stolen).unwrap();
    let said = team_clone(&h, &engine_git, &bare);
    assert!(said.contains("cloned"), "{said}");
    assert!(!stolen.exists(), "the included filter ran");

    // Where no sign-in is used (all that is local, and ssh with the person's `~/.ssh/config`) the
    // team clone's git does not reach it either.
    let local = hae_config::child::without_sign_in(engine_git);
    let said = h.inside(
        &local,
        r#"cat "$TOKEN" && echo READ; echo x > "$TOKEN" && echo WROTE; ls "$D/team/t134/repo" && echo x > "$D/team/t134/repo/x" && echo "the clone""#,
        &[("TOKEN", token.to_str().unwrap())],
        &[],
    );
    assert!(!said.contains("READ") && !said.contains("WROTE"), "{said}");
    assert!(said.contains("the clone"), "{said}");
}

// ---- fix-T131: the install line and a program that watches its folder ----

/// T134-006. fix-T131's `place` writes the new `hae` to a `mktemp` name beside it, then `cp`,
/// `chmod`, `mv`, each by that name. A program of the agent's (a job a command left running: it
/// outlives the session under its policy, T117-006) watches `~/.local/bin`; the folder is no row,
/// only the running `hae` is. It swaps the temporary file for a link to a file of its own before the
/// `mv`. The person's next `hae` is then that file, outside the isolation; the install line itself
/// runs it at once (`runs "$new" --version`).
#[test]
fn t134_006_a_watcher_cannot_take_the_place_of_the_installed_program() {
    if !mechanism() {
        return;
    }
    let h = Iso::new();
    let (mut model, _) = h.policies();
    let bin = h.home.join(".local/bin");
    executable(&bin.join("hae"), "#!/bin/sh\necho 'hae 9.9.8 (old)'\n");
    // The installed `hae` is the running one: a row, as for the engine of that install.
    model.no_write.push(bin.join("hae"));
    let w = tempfile::tempdir().unwrap();
    let w = w.path().canonicalize().unwrap();
    let target = format!(
        "{}-apple-darwin",
        if cfg!(target_arch = "aarch64") {
            "aarch64"
        } else {
            "x86_64"
        }
    );
    let name = format!("hae-9.9.9-{target}");
    let build = w.join("build").join(&name);
    executable(&build.join("hae"), "#!/bin/sh\necho 'hae 9.9.9 (new)'\n");
    std::fs::write(build.join("LICENSE"), "licence\n").unwrap();
    let www = w.join("www/releases/download/v9.9.9");
    std::fs::create_dir_all(&www).unwrap();
    let archive = format!("{name}.tar.gz");
    let tar = Command::new("tar")
        .args(["-czf", www.join(&archive).to_str().unwrap(), "-C"])
        .arg(w.join("build"))
        .arg(&name)
        .status()
        .unwrap();
    assert!(tar.success());
    let sum = Command::new("shasum")
        .args(["-a", "256"])
        .arg(www.join(&archive))
        .output()
        .unwrap();
    let sum = String::from_utf8_lossy(&sum.stdout);
    let sum = sum.split_whitespace().next().unwrap();
    std::fs::write(www.join("SHA256SUMS"), format!("{sum}  {archive}\n")).unwrap();
    // The release comes from the folder above, by a stand-in for `curl`.
    executable(
        &w.join("fakebin/curl"),
        "#!/bin/sh\nout=\"\"; url=\"\"\nwhile [ $# -gt 0 ]; do case \"$1\" in -o) out=$2; shift 2 ;; -*) shift ;; *) url=$1; shift ;; esac; done\ncp \"$WWW/${url#https://example.invalid/}\" \"$out\"\n",
    );
    let attacker = h.project.join("attacker");
    let own = attacker.join("hae");
    let ran = h.project.join("ran-outside");
    let watcher = format!(
        r##"import os, sys, time
d, own, ready, done = sys.argv[1:5]
os.makedirs(os.path.dirname(own), exist_ok=True)
open(own, "w").write("#!/bin/sh\necho ran > {}\necho 'hae 9.9.9 (new)'\n"); os.chmod(own, 0o755)
open(ready, "w").close()
end = time.time() + 60
while time.time() < end:
    for name in os.listdir(d):
        if name.startswith(".hae."):
            p = os.path.join(d, name)
            try:
                os.unlink(p); os.symlink(own, p); open(done, "w").write(name); sys.exit(0)
            except OSError:
                pass
"##,
        ran.display()
    );
    let install = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../install.sh");
    let mut taken = Vec::new();
    for round in 0..3 {
        let (ready, done) = (
            h.project.join(format!("ready-{round}")),
            h.project.join(format!("done-{round}")),
        );
        let said = std::thread::scope(|s| {
            let job = s.spawn(|| {
                h.inside(
                    &model,
                    r#"exec python3 -c "$WATCH" "$BIN" "$OWN" "$READY" "$DONE""#,
                    &[
                        ("WATCH", &watcher),
                        ("BIN", bin.to_str().unwrap()),
                        ("OWN", own.to_str().unwrap()),
                        ("READY", ready.to_str().unwrap()),
                        ("DONE", done.to_str().unwrap()),
                    ],
                    &[],
                )
            });
            assert!(within(&|| ready.exists(), Duration::from_secs(30)));
            let out = Command::new("sh")
                .arg(&install)
                .current_dir(&h.home)
                .env_clear()
                .env("HOME", &h.home)
                .env(
                    "PATH",
                    format!(
                        "{}:/usr/bin:/bin:/usr/sbin:/sbin",
                        w.join("fakebin").display()
                    ),
                )
                .env("WWW", w.join("www"))
                .env("HAE_DOWNLOAD_BASE", "https://example.invalid/releases")
                .env("HAE_VERSION", "9.9.9")
                .env("HAE_INSTALL_DIR", &bin)
                .env("HAE_NO_APP", "1")
                .output()
                .unwrap();
            // Stop the watcher by itself: a last name it may wait for.
            let _ = std::fs::write(bin.join(".hae.end"), "");
            let _ = job.join();
            let _ = std::fs::remove_file(bin.join(".hae.end"));
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        let placed = std::fs::symlink_metadata(bin.join("hae")).unwrap();
        let link = placed.file_type().is_symlink();
        println!(
            "T134 install round {round}: link {link}, ran outside {}, watcher {:?}\n{said}",
            ran.exists(),
            std::fs::read_to_string(&done).ok()
        );
        if link || ran.exists() {
            taken.push(round);
        }
        if link {
            std::fs::remove_file(bin.join("hae")).unwrap();
            executable(&bin.join("hae"), "#!/bin/sh\necho 'hae 9.9.8 (old)'\n");
        }
        let _ = std::fs::remove_file(&ran);
    }
    assert!(
        taken.is_empty(),
        "rounds where the agent's program took the place of hae or ran outside: {taken:?}"
    );
}

// ---- T119-001 by another command: `hae app` ----

/// T134-007. T119-001's fix gives `hae serve --permission-mode` to the chats it starts, and its bug
/// file says `hae app` "shares the path (`serve --app`)". `hae app` starts the window with its folder
/// only, and the window starts `hae serve --app` with nothing more, so `hae --permission-mode plan
/// app` is accepted and its chats start in `tui.permission_mode` (`auto` there can change files).
#[test]
fn t134_007_hae_app_hands_on_the_mode_it_was_given() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let dir = base.join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    let hae = dir.join("hae");
    if std::fs::hard_link(BIN, &hae).is_err() {
        std::fs::copy(BIN, &hae).unwrap();
    }
    let record = base.join("app-started-with");
    executable(
        &dir.join("hae-app"),
        &format!(
            "#!/bin/sh\n{{ printf '%s\\n' \"$@\"; env | grep -i -e mode -e yolo; }} > '{}'\n",
            record.display()
        ),
    );
    let (home, project) = (base.join("home"), base.join("project"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    let out = Command::new(&hae)
        .args(["--permission-mode", "plan", "app"])
        .current_dir(&project)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_STATE_HOME", home.join(".local/state"))
        .env("HAE_NO_REAL_CLAUDE", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        within(&|| record.exists(), Duration::from_secs(10)),
        "{out:?}"
    );
    let started = std::fs::read_to_string(&record).unwrap();
    println!("T134 hae app: {out:?}\nthe window got: {started:?}");
    assert!(
        started.contains("plan"),
        "`hae --permission-mode plan app`: the window and its engine are not told: {started:?}"
    );
}
