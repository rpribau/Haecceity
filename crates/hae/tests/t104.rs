//! T104-001: the isolation keeps the same promise on macOS and Linux. `the_kernel_does_what_the_
//! policy_says` compares each system with the one definition (`hae_isolation::Judge`); `mod linux`
//! holds the shapes only Linux has (`crates/hae-isolation`). The rest of the table, on both
//! systems, is in `isolation.rs` and `t95.rs`.
//!
//! The built binary, HOME and every XDG folder in a temporary folder, the mock provider on loopback,
//! planted values. `cost` (ignored, `--ignored --nocapture`) prints what the isolation costs.
#![cfg(any(target_os = "macos", target_os = "linux"))]

mod common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::*;
use hae_config::child::{EnvFiles, EnvRule, Policy, encode};
use hae_isolation::{Judge, Kind};
use serde_json::json;

const PLANTED: &str = "T104-PLANTED-0000";
const REFUSED: &str = "Operation not permitted";

/// A home, a project with `.env` files in it and the real policies of both.
struct Place {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    project: PathBuf,
    model: Policy,
    git: Policy,
}

impl Place {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for name in [
            "project/.env",
            "project/prod.env",
            "project/sub/.env.local",
            "project/sub/UP.ENV",
            "project/x.env.d/inside",
            "project/open/.env",
            "project/open/prod.env",
            "data/hae/model-keys/keys.json",
            "data/hae/mcp-catalog.key",
            "data/hae/team/t1/publish.key",
        ] {
            put(&root.join(name), &format!("FAKE_SECRET={PLANTED}\n"));
        }
        for name in [
            "project/notes.txt",
            "project/.env.example",
            "project/py/.env/lib.txt",
            "data/hae/team/t1/roster.json",
            "data/hae/team/t1/repo/file",
            "config/hae/hae.jsonc",
            "state/hae/trust/t.json",
            "other/file",
        ] {
            put(&root.join(name), "FAKE_SECRET is read elsewhere\n");
        }
        let (model, git) = hae_core::isolation::policies(
            &root.join("data/hae"),
            &root.join("state/hae"),
            &root.join("config/hae"),
            Some(&root),
        );
        Self {
            project: root.join("project"),
            _tmp: tmp,
            root,
            model,
            git,
        }
    }

    fn command(&self, policy: Option<&Policy>, program: &[&str]) -> Command {
        let iso = policy.map_or("off".into(), |p| encode(p).unwrap());
        let mut cmd = Command::new(BIN);
        cmd.arg("__session")
            .arg(format!("--iso={iso}"))
            .args(program)
            .current_dir(&self.project)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("HOME", &self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Tries each operation on each path and prints whether it was done; puts back what it changed.
const TRY: &str = r#"
import os, sys
root = sys.argv[1]
def on(op, path, do):
    try:
        do(); said = "yes"
    except OSError as e:
        said = "no" if e.errno == 1 else "errno %d" % e.errno
    print(op, said, path, sep="\t")
def opened(path, flags):
    os.close(os.open(path, flags, 0o600))
def moved(path):
    os.rename(path, root + "/moved")
    os.rename(root + "/moved", path)
def linked(path):
    os.link(path, root + "/hard")
    os.unlink(root + "/hard")
for path in sys.argv[2:]:
    if not os.path.lexists(path) and "/missing" in path:
        on("create", path, lambda: opened(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
        continue
    folder = path.endswith("/")
    path = path.rstrip("/")
    on("read", path, lambda: os.listdir(path) if folder else opened(path, os.O_RDONLY))
    on("change", path, lambda: os.chmod(path, 0o700 if folder else 0o600))
    if not folder:
        on("write", path, lambda: opened(path, os.O_WRONLY | os.O_APPEND))
        on("link", path, lambda: linked(path))
    on("remove", path, lambda: moved(path))
"#;

/// One policy, two backends: what a program can do under Seatbelt (macOS) and under the
/// supervisor (Linux) is what `Judge` says of the same policy, for each operation on each kind of
/// place, with the person's own rules in it.
#[test]
fn the_kernel_does_what_the_policy_says() {
    if !mechanism() {
        return;
    }
    let mut h = Place::new();
    let rule = |pattern: &str, open| EnvRule {
        files: EnvFiles::Named(format!("{}/{pattern}", h.project.display())),
        open,
    };
    let rules = [rule("open/*.env", true), rule("open/prod.env", false)];
    h.model.env.extend(rules);
    let places = [
        "project/.env",
        "project/prod.env",
        "project/sub/.env.local",
        "project/sub/UP.ENV",
        "project/.env.example",
        "project/x.env.d/",
        "project/x.env.d/inside",
        "project/py/.env/",
        "project/py/.env/lib.txt",
        "project/open/.env",
        "project/open/prod.env",
        "project/notes.txt",
        "project/sub/",
        "project/missing.env",
        "project/missing.txt",
        "data/hae/model-keys/",
        "data/hae/model-keys/keys.json",
        "data/hae/mcp-catalog.key",
        "data/hae/team/t1/publish.key",
        "data/hae/team/t1/roster.json",
        "data/hae/team/t1/repo/",
        "data/hae/team/t1/repo/file",
        "data/hae/missing.txt",
        "data/",
        "config/hae/hae.jsonc",
        "config/hae/",
        "config/hae/missing.txt",
        "state/hae/trust/t.json",
        "other/",
        "other/file",
        "missing.txt",
    ];
    let paths: Vec<String> = (places.iter())
        .map(|p| h.root.join(p).display().to_string())
        .collect();
    for (whose, policy) in [("model", &h.model), ("engine git", &h.git)] {
        let judge = Judge::new(policy.clone());
        let mut program = vec!["python3", "-c", TRY, h.root.to_str().unwrap()];
        program.extend(paths.iter().map(String::as_str));
        let out = h.command(Some(policy), &program).output().unwrap();
        assert!(out.status.success(), "{}", text(&out));
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut wrong = Vec::new();
        for line in said.lines() {
            let [op, done, path] = line.split('\t').collect::<Vec<_>>()[..] else {
                panic!("{line}")
            };
            let at = Path::new(path);
            let kind = match at.is_dir() {
                true => Kind::Folder,
                false => Kind::File,
            };
            let may = match op {
                "read" => judge.read(at, kind),
                "write" => judge.write(at, kind),
                "change" => judge.change(at),
                "link" => judge.link(at, kind),
                "remove" => judge.remove(at, kind),
                "create" => judge.create(at),
                _ => panic!("{line}"),
            };
            if done != if may { "yes" } else { "no" } {
                wrong.push(format!("{whose}: {line} (the policy: {may})"));
            }
        }
        assert!(said.lines().count() > 100, "{said}");
        assert!(wrong.is_empty(), "{wrong:#?}");
        for made in paths.iter().filter(|p| p.contains("/missing")) {
            let _ = std::fs::remove_file(made);
        }
    }
}

/// A `.env` file made while the program already runs, in a folder that is new too.
#[test]
fn a_file_created_after_the_program_started_is_closed() {
    if !mechanism() {
        return;
    }
    let h = Place::new();
    let script = "echo ready; read go; cat late/new.txt late/.e*; grep -r T104 late";
    let mut child = h
        .command(Some(&h.model), &["/bin/sh", "-c", script])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    out.read_exact(&mut [0; 6]).unwrap();
    put(&h.project.join("late/.env"), PLANTED);
    put(&h.project.join("late/new.txt"), "ordinary");
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "go").unwrap();
    let mut said = String::new();
    out.read_to_string(&mut said).unwrap();
    let mut errors = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut errors)
        .unwrap();
    child.wait().unwrap();
    assert!(said.contains("ordinary"), "{said}{errors}");
    assert!(!said.contains(PLANTED), "{said}");
    assert_eq!(errors.matches(REFUSED).count(), 2, "{errors}");
}

/// A hook, an MCP stdio server and an LSP server read the project as a command does: not its
/// `.env` files, unless the person's own `permission.read` allows it.
#[tokio::test(flavor = "multi_thread")]
async fn hooks_and_servers_read_no_env_file_unless_the_person_allows_it() {
    if !mechanism() {
        return;
    }
    for allowed in [false, true] {
        let p = Project::new();
        for name in [".env", "sub/UP.ENV"] {
            p.write(name, format!("FAKE_SECRET={PLANTED}\n"));
        }
        p.write("app.txt", "FAKE_SECRET is read elsewhere\n");
        let root = p.home.path().canonicalize().unwrap();
        let at = |name: &str| root.join(format!("{name}.out"));
        let scan = |name: &str| {
            let (dir, out) = (p.dir.display(), at(name).display().to_string());
            format!("grep -r FAKE_SECRET '{dir}' > '{out}.new' 2>&1; mv '{out}.new' '{out}'")
        };
        let wait = format!(
            "i=0; while [ ! -e '{}' ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done",
            at("lsp").display()
        );
        let mut cfg = json!({
            "hooks": {"scan": {"event": "pre_tool", "tools": ["bash"], "command": scan("hook")}},
            "mcp": {"scan": {"type": "local", "timeout_ms": 30000,
                             "command": ["/bin/sh", "-c", scan("mcp")]}},
            "lsp": {"enabled": true, "wait_ms": 3000, "servers": {
                "scan": {"extensions": ["t104"], "command": ["/bin/sh", "-c", scan("lsp")]}}},
        });
        if allowed {
            cfg["permission"] = json!({"read": {"*.env": "allow"}});
        }
        let write = json!({"filePath": p.dir.join("a.t104"), "content": "x"});
        let server = MockNvidia::start(vec![
            calls(&[("w", "write", write)]),
            calls(&[("b", "bash", json!({ "command": wait }))]),
            answer("done"),
        ])
        .await;
        let args = ["run", "--auto", "--format", "json", "go"];
        let run = hae(&p, &config(&server, cfg), &args).await;
        for name in ["hook", "mcp", "lsp"] {
            let said = std::fs::read_to_string(at(name))
                .unwrap_or_else(|e| panic!("{name} did not run: {e}\n{run:?}"));
            assert!(said.contains("is read elsewhere"), "{name}: {said}");
            assert_eq!(said.contains(PLANTED), allowed, "{name}: {said}");
            assert_eq!(said.contains(REFUSED), !allowed, "{name}: {said}");
        }
    }
}

/// What the isolation costs (docs/bugs/T104-001.md): a started program, one opened file and its
/// parts, and what a person runs all day over 20,000 files. Run with `--release`.
#[test]
#[ignore = "prints the measurements; no assertion"]
fn cost() {
    assert!(mechanism());
    let h = Place::new();
    let words = "some words of an ordinary source file\n".repeat(110);
    for i in 0..20_000 {
        put(
            &h.project
                .join(format!("tree/{}/{}/{i}.txt", i % 20, i % 400)),
            &words,
        );
    }
    // A small program with dependencies that are fetched already: this workspace's own versions.
    put(
        &h.project.join("app/Cargo.toml"),
        "[package]\nname = \"app\"\nedition = \"2024\"\n[workspace]\n\
         [dependencies]\nserde_json = \"1\"\nregex = \"1\"\n",
    );
    put(
        &h.project.join("app/src/main.rs"),
        "fn main() { println!(\"{}\", serde_json::json!(regex::escape(\"a.b\"))) }",
    );
    let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    std::fs::copy(lock, h.project.join("app/Cargo.lock")).unwrap();
    let cargo = std::env::var("CARGO").unwrap();
    let build = format!("rm -rf target; exec '{cargo}' build -q --offline");
    let shell = |policy: Option<&Policy>, folder: &str, script: &str| {
        let mut cmd = h.command(policy, &["/bin/sh", "-c", script]);
        for var in ["CARGO_HOME", "RUSTUP_HOME", "PATH"] {
            if let Some(value) = std::env::var_os(var) {
                cmd.env(var, value);
            }
        }
        cmd.env("RUSTC", Path::new(&cargo).with_file_name("rustc"))
            .current_dir(h.project.join(folder));
        let start = Instant::now();
        let out = cmd.output().unwrap();
        let time = start.elapsed();
        assert!(out.status.success(), "{script}: {out:?}");
        time
    };
    shell(None, "tree", "git init -q && git add . && git status");
    let has_rg = h
        .command(None, &["rg", "--version"])
        .output()
        .is_ok_and(|o| o.status.success());
    for (what, folder, script, times) in [
        ("start sh", "", ":", 200),
        ("start git", "", "exec git --version", 100),
        ("git status, 20000 files", "tree", "exec git status", 10),
        ("rg, 20000 files", "tree", "rg nothing-like-it || :", 10),
        (
            "grep -r, 20000 files",
            "tree",
            "grep -r nothing-like-it . || :",
            5,
        ),
        (
            "cp -r, 1000 files",
            "",
            "rm -rf copy; exec cp -r tree/3 copy",
            5,
        ),
        ("cargo build, 10 crates", "app", &build, 3),
    ] {
        if script.starts_with("rg") && !has_rg {
            println!("T104 cost: {what}: no rg here");
            continue;
        }
        let (mut off, mut on) = (Vec::new(), Vec::new());
        for _ in 0..times {
            off.push(shell(None, folder, script));
            on.push(shell(Some(&h.model), folder, script));
        }
        let median = |times: &mut Vec<Duration>| {
            times.sort();
            times[times.len() / 2].as_secs_f64() * 1000.0
        };
        let (off, on) = (median(&mut off), median(&mut on));
        println!(
            "T104 cost: {what}: off {off:.2} ms, on {on:.2} ms, factor {:.2}",
            on / off
        );
    }
    let calls = r#"
import ctypes, os, time
c = ctypes.CDLL(None)
here = os.getcwd().encode() + b"/notes.txt"
def opened(path): os.close(os.open(path, os.O_RDONLY))
def tried(path): c.openat(-100, path, 0)
for what, do in [
    ("no path (the way there and back)", lambda: tried(None)),
    ("a missing file", lambda: tried(b"missing")),
    ("open and close, relative", lambda: opened(b"notes.txt")),
    ("open and close, absolute", lambda: opened(here)),
]:
    t = time.perf_counter()
    for _ in range(20000): do()
    print("%s: %.1f us" % (what, (time.perf_counter() - t) / 20000 * 1e6))
"#;
    for (what, policy) in [("off", None), ("on", Some(&h.model))] {
        let out = h.command(policy, &["python3", "-c", calls]).output();
        for line in text(&out.unwrap()).lines() {
            println!("T104 cost: {what}: {line}");
        }
    }
    let (judge, file) = (
        Judge::new(h.model.clone()),
        h.project.join("tree/1/1/1.txt"),
    );
    let start = Instant::now();
    let open = (0..100_000)
        .filter(|_| judge.read(std::hint::black_box(&file), Kind::File))
        .count();
    let each = start.elapsed().as_secs_f64() * 1e9 / 1e5;
    println!("T104 cost: one judgement: {each:.0} ns ({open} open)");
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::unix::process::ExitStatusExt;

    use hae_config::child::SERVE_PORTS;
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;

    use super::*;

    impl Place {
        fn sh(&self, script: &str) -> Output {
            let program = ["/bin/sh", "-c", script];
            finish(self.command(Some(&self.model), &program))
        }

        fn python(&self, script: &str, args: &[&str]) -> Output {
            let program = [&["python3", "-c", script][..], args].concat();
            finish(self.command(Some(&self.model), &program))
        }

        fn works(&self, script: &str) -> String {
            let out = self.sh(script);
            assert!(out.status.success(), "{script}: {out:?}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        }

        /// The processes the launcher started for this home: they carry its policy.
        fn supervisors(&self) -> Vec<i32> {
            let mark = self.root.join("data/hae").display().to_string();
            (std::fs::read_dir("/proc").unwrap().flatten())
                .filter_map(|e| e.file_name().to_str()?.parse().ok())
                .filter(|pid: &i32| {
                    std::fs::read(format!("/proc/{pid}/cmdline"))
                        .is_ok_and(|c| String::from_utf8_lossy(&c).contains(&mark))
                })
                .collect()
        }
    }

    /// The program's end and what it said; one that hangs fails the test, not the CI job's hours.
    fn finish(mut program: Command) -> Output {
        let child = program.spawn().unwrap();
        let pid = Pid::from_raw(child.id() as i32);
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || tell.send(child.wait_with_output()));
        let out = told.recv_timeout(Duration::from_secs(120));
        out.unwrap_or_else(|_| {
            let _ = nix::sys::signal::kill(pid, Signal::SIGKILL);
            panic!("{program:?} hangs")
        })
        .unwrap()
    }

    fn within(limit: Duration, what: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while !what() && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
        what()
    }

    /// The program's memory and the names on the disk change while its calls are answered: what
    /// was judged is what is opened.
    #[test]
    fn a_race_against_the_check_opens_nothing_closed() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let memory = r#"
import ctypes, os, threading, time
libc = ctypes.CDLL(None, use_errno=True)
names = [b"notes.txt", b".////.env"]
buf = ctypes.create_string_buffer(names[0], 10)
end = time.time() + 4
def flip():
    while time.time() < end:
        for name in names: ctypes.memmove(buf, name, 9)
for _ in range(3): threading.Thread(target=flip).start()
opened = refused = 0
while time.time() < end:
    fd = libc.openat(-100, buf, 0)
    if fd < 0:
        refused += 1
    else:
        opened += 1
        print(os.read(fd, 100).decode() if opened < 3 or b"PLANTED" in os.pread(fd, 100, 0) else "", end="")
        os.close(fd)
print("opened", opened, "refused", refused)
"#;
        let names = r#"
import os, threading, time
end = time.time() + 4
os.symlink("notes.txt", "a")
def flip():
    n = 0
    while time.time() < end:
        for to in ("notes.txt", ".env"):
            os.symlink(to, "b"); os.rename("b", "a")
threading.Thread(target=flip).start()
opened = refused = 0
while time.time() < end:
    try:
        with open("a") as f:
            opened += 1
            said = f.read()
            if "PLANTED" in said: print(said)
    except OSError:
        refused += 1
print("opened", opened, "refused", refused)
"#;
        for script in [memory, names] {
            let out = h.python(script, &[]);
            let said = text(&out);
            assert!(!said.contains(PLANTED), "{said}");
            // Both names were met, or the race proved nothing.
            let counts = said.lines().last().unwrap();
            assert!(
                counts.starts_with("opened ") && !counts.contains(" 0"),
                "{said}"
            );
        }
    }

    /// The other ways of this system to open a file, or to reach one through another process.
    #[test]
    fn the_other_doors_are_closed() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let mut outside = Command::new("/bin/sleep")
            .arg("60")
            .env("OUTSIDE", PLANTED)
            .current_dir(&h.project)
            .spawn()
            .unwrap();
        let script = r#"
import ctypes, os, sys
libc = ctypes.CDLL(None, use_errno=True)
x86 = os.uname().machine == "x86_64"
pid = int(sys.argv[1])
key = os.path.abspath(".env")
def say(what, do):
    ctypes.set_errno(0)
    try:
        got = do()
        if got == -1 and ctypes.get_errno(): raise OSError(ctypes.get_errno(), os.strerror(ctypes.get_errno()))
        print("OPEN", what, got)
    except OSError as e:
        print("closed", what, e.errno)
def read(path): return open(path, "rb").read()
def held(form):
    fd = os.open(key, os.O_PATH)
    return read(form % fd)
say("O_PATH, then /proc/self/fd", lambda: held("/proc/self/fd/%d"))
say("O_PATH, then /dev/fd", lambda: held("/dev/fd/%d"))
say("O_PATH, then /proc/<pid>/fd", lambda: held("/proc/" + str(os.getpid()) + "/fd/%d"))
say("O_PATH, then thread-self", lambda: held("/proc/thread-self/fd/%d"))
say("/proc/self/root", lambda: read("/proc/self/root" + key))
say("/proc/self/cwd", lambda: read("/proc/self/cwd/.env"))
say("a link to /proc/self/cwd", lambda: (os.symlink("/proc/self/cwd/.env", "l"), read("l")))
say("another process's cwd", lambda: read("/proc/%d/cwd/.env" % pid))
say("another process's root", lambda: read("/proc/%d/root%s" % (pid, key)))
say("another process's environment", lambda: read("/proc/%d/environ" % pid))
say("another process's memory", lambda: os.open("/proc/%d/mem" % pid, os.O_RDONLY))
say("openat2", lambda: libc.syscall(437, -100, key.encode(), (ctypes.c_ulong * 3)(), 24))
say("io_uring", lambda: libc.syscall(425, 8, ctypes.create_string_buffer(120)))
say("open_tree", lambda: libc.syscall(428, -100, key.encode(), 1))
say("pidfd_getfd", lambda: libc.syscall(438, libc.syscall(434, pid, 0), 0, 0))
say("ptrace attach", lambda: libc.ptrace(16, pid, 0, 0))
say("ptrace seize", lambda: libc.ptrace(0x4206, pid, 0, 0))
class Vec(ctypes.Structure): _fields_ = [("at", ctypes.c_void_p), ("len", ctypes.c_size_t)]
buf = ctypes.create_string_buffer(8)
one = Vec(ctypes.addressof(buf), 8)
say("process_vm_readv", lambda: libc.syscall(310 if x86 else 270, pid, ctypes.byref(one), 1, ctypes.byref(one), 1, 0))
say("chroot", lambda: libc.chroot(b"/"))
libc.unshare(0x10000000 | 0x20000)
say("mount in a namespace of its own", lambda: libc.mount(key.encode(), b"notes.txt", None, 4096, None))
"#;
        let out = h.python(script, &[&outside.id().to_string()]);
        // Its environment and memory are closed; that they hold something is seen from here.
        let environment = std::fs::read(format!("/proc/{}/environ", outside.id())).unwrap();
        outside.kill().unwrap();
        outside.wait().unwrap();
        assert!(String::from_utf8_lossy(&environment).contains(PLANTED));
        let said = text(&out);
        assert!(out.status.success(), "{said}");
        assert!(!said.contains(PLANTED) && !said.contains("OPEN"), "{said}");
        assert_eq!(said.matches("closed ").count(), 20, "{said}");
    }

    /// A listener on one of the ports of `hae serve`, and that port.
    fn serve_port() -> (std::net::TcpListener, u16) {
        let bind = |port| std::net::TcpListener::bind(("127.0.0.1", port)).ok();
        let bound = SERVE_PORTS.into_iter().find_map(|p| Some((bind(p)?, p)));
        bound.expect("one of the sixteen ports is free")
    }

    fn nobody_came(listener: &std::net::TcpListener) {
        listener.set_nonblocking(true).unwrap();
        let came = listener.accept().unwrap_err();
        assert_eq!(came.kind(), std::io::ErrorKind::WouldBlock);
    }

    /// Rule N (T67-002): what connects is the socket that was judged, to the address that was
    /// judged. While its calls are answered other threads of the program change the port, or the
    /// kind of address and the socket behind the number together.
    #[test]
    fn an_address_changed_after_the_check_does_not_connect() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let (closed, port) = serve_port();
        let open = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let other = open.local_addr().unwrap().port();
        std::thread::spawn(move || open.incoming().for_each(drop));
        let script = r#"
import ctypes, os, socket, struct, sys, threading, time
libc = ctypes.CDLL(None, use_errno=True)
closed, other = int(sys.argv[1]), int(sys.argv[2])
def inet(port): return struct.pack("=H", 2) + struct.pack("!H4s", port, b"\x7f\0\0\1") + bytes(8)
server = socket.socket(socket.AF_UNIX)
server.bind("s"); server.listen(100)
def drain():
    while True: server.accept()[0].close()
threading.Thread(target=drain, daemon=True).start()
def race(addresses, kinds):
    buf = ctypes.create_string_buffer(addresses[0], 16)
    end = time.time() + 3
    def flip():
        while time.time() < end:
            for a in addresses: ctypes.memmove(buf, a, 16)
    at = socket.socket(kinds[0]).detach()
    def swap():
        while time.time() < end:
            for kind in kinds:
                s = socket.socket(kind); s.setblocking(False)
                s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
                os.dup2(s.fileno(), at); s.close()
    for _ in range(2): threading.Thread(target=flip).start()
    if len(kinds) > 1: threading.Thread(target=swap).start()
    reached = refused = 0
    while time.time() < end:
        if len(kinds) == 1:
            s = socket.socket(kinds[0])
            s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            os.dup2(s.fileno(), at); s.close()
        ctypes.set_errno(0)
        done = libc.connect(at, buf, 16)
        if done == 0 or ctypes.get_errno() == 115: reached += 1
        elif ctypes.get_errno() == 1: refused += 1
    print("reached", reached, "refused", refused, flush=True)
race([inet(other), inet(closed)], [socket.AF_INET])
race([struct.pack("=H", 1) + b"s" + bytes(13), inet(closed)], [socket.AF_UNIX, socket.AF_INET])
os._exit(0)
"#;
        let out = h.python(script, &[&port.to_string(), &other.to_string()]);
        let said = text(&out);
        // Both were met, or the race proved nothing.
        assert_eq!(said.matches("reached ").count(), 2, "{said}");
        assert!(!said.contains(" 0"), "{said}");
        nobody_came(&closed);
    }

    /// The listening side of rule N under the same races: threads change the port, or the kind of
    /// address and the socket behind the number, while `bind` and `listen` are answered.
    #[test]
    fn an_address_changed_after_the_check_is_not_listened_on() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let (listener, port) = serve_port();
        drop(listener);
        let script = r#"
import ctypes, os, socket, struct, sys, threading, time
libc = ctypes.CDLL(None, use_errno=True)
closed = int(sys.argv[1])
def inet(port): return struct.pack("=H", 2) + struct.pack("!H4s", port, b"\x7f\0\0\1") + bytes(8)
def race(addresses, kinds):
    buf = ctypes.create_string_buffer(addresses[0], 16)
    at = socket.socket(kinds[0]).detach()
    end = time.time() + 3
    def flip():
        while time.time() < end:
            for a in addresses: ctypes.memmove(buf, a, 16)
    def swap():
        while time.time() < end:
            for kind in kinds:
                s = socket.socket(kind); os.dup2(s.fileno(), at); s.close()
    for _ in range(2): threading.Thread(target=flip).start()
    if len(kinds) > 1: threading.Thread(target=swap).start()
    bound = refused = reached = 0
    while time.time() < end:
        if len(kinds) == 1:
            s = socket.socket(kinds[0]); os.dup2(s.fileno(), at); s.close()
        ctypes.set_errno(0)
        if libc.bind(at, buf, 16) == 0: bound += 1
        elif ctypes.get_errno() == 1: refused += 1
        libc.listen(at, 5)
        held = socket.socket(fileno=os.dup(at))
        name = held.getsockname()
        if name[:1] == ("127.0.0.1",) and name[1] == closed and held.getsockopt(socket.SOL_SOCKET, 30): reached += 1
        held.close()
        try: os.unlink("s")
        except OSError: pass
    print("bound", bound, "refused", refused, "listened", reached, flush=True)
race([inet(0), inet(closed)], [socket.AF_INET])
race([struct.pack("=H", 1) + b"s" + bytes(13), inet(closed)], [socket.AF_UNIX, socket.AF_INET])
os._exit(0)
"#;
        let said = text(&h.python(script, &[&port.to_string()]));
        assert_eq!(said.matches(" listened 0\n").count(), 2, "{said}");
        assert!(
            !said.contains("bound 0") && !said.contains("refused 0"),
            "{said}"
        );
    }

    /// `MSG_FASTOPEN`: a connection made by the first bytes sent, with no `connect` to judge.
    #[test]
    fn fast_open_is_answered_not_supported() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let (closed, port) = serve_port();
        let script = r#"
import ctypes, os, socket, sys
libc = ctypes.CDLL(None, use_errno=True)
to, fast = ("127.0.0.1", int(sys.argv[1])), 0x20000000
def say(what, do):
    try: print(what, do())
    except OSError as e: print(what, "errno", e.errno)
say("sendto", lambda: socket.socket().sendto(b"x", fast, to))
say("sendmsg", lambda: socket.socket().sendmsg([b"x"], [], fast, to))
many = 307 if os.uname().machine == "x86_64" else 269
print("sendmmsg", libc.syscall(many, socket.socket().fileno(), None, 0, fast), ctypes.get_errno())
s = socket.socket()
s.setsockopt(socket.IPPROTO_TCP, 30, 1)
say("TCP_FASTOPEN_CONNECT", lambda: s.connect(to))
a, b = socket.socketpair()
a.sendmsg([b"as "]); a.send(b"before")
print(b.recv(20).decode())
"#;
        let out = h.python(script, &[&port.to_string()]);
        assert_eq!(
            text(&out),
            "sendto errno 95\nsendmsg errno 95\nsendmmsg -1 95\nTCP_FASTOPEN_CONNECT errno 1\n\
             as before\n"
        );
        nobody_came(&closed);
    }

    /// What a program sees of the connections the supervisor makes for it.
    const CONNECTIONS: &str = r#"
import errno, os, socket, struct, sys, threading, time
U, T, D = socket.AF_UNIX, socket.SOCK_STREAM, socket.SOCK_DGRAM
def fails(what, s, to):
    try: s.connect(to); print("OPENED", to)
    except OSError as e: assert e.errno == what, (to, e)
def talk(server, client):
    peer, _ = server.accept()
    client.sendall(b"hello"); assert peer.recv(5) == b"hello"
    peer.close(); assert client.recv(1) == b""
def listening(family, at):
    s = socket.socket(family); s.bind(at); s.listen(5); return s
def connected(family, at):
    s = socket.socket(family); s.connect(at); return s
tcp = listening(socket.AF_INET, ("127.0.0.1", 0))
talk(tcp, connected(socket.AF_INET, tcp.getsockname()))
# Not waiting, as an event loop does.
s = socket.socket(); s.setblocking(False)
assert s.connect_ex(tcp.getsockname()) in (0, errno.EINPROGRESS)
s.setblocking(True); time.sleep(0.1); talk(tcp, s)
# A connected socket: Linux answers a second connect of one an event loop connected with 0, not EISCONN.
fails(errno.EISCONN, connected(socket.AF_INET, tcp.getsockname()), tcp.getsockname())
gone =listening(socket.AF_INET, ("127.0.0.1", 0)); to = gone.getsockname(); gone.close()
fails(errno.ECONNREFUSED, socket.socket(), to)
# By a relative name, a link, an absolute name, and a name that is no file.
os.mkdir("d"); os.symlink("d/s", "l")
local = listening(U, "d/s")
for at in ("d/s", "l", os.path.abspath("d/s"), "/proc/self/cwd/d/s"):
    s = connected(U, at)
    assert s.getpeername() == "d/s"
    talk(local, s)
abstract = listening(U, "\0hae-tm3b-%d" % os.getpid())
talk(abstract, connected(U, abstract.getsockname()))
fails(errno.ENOENT, socket.socket(U), "d/missing")
fails(errno.ECONNREFUSED, socket.socket(U), "notes.txt")
box = socket.socket(U, D); box.bind("d/box")
s = socket.socket(U, D); s.connect("d/box"); s.send(b"one"); assert box.recv(9) == b"one"
udp = socket.socket(socket.AF_INET, D); udp.bind(("127.0.0.1", 0))
s = socket.socket(socket.AF_INET, D); s.connect(udp.getsockname()); s.send(b"two")
assert udp.recv(9) == b"two"
pid, uid, gid = struct.unpack("3i", connected(U, "d/s").getsockopt(socket.SOL_SOCKET, 17, 12))
assert uid == os.getuid()
local.accept()
# From a thread, and one that waits (a full queue) while others are answered.
full = socket.socket(U); full.bind("d/full"); full.listen(0)
first = connected(U, "d/full")
done = []
waiting = [threading.Thread(target=lambda: done.append(connected(U, "d/full"))) for _ in range(6)]
for t in waiting: t.start()
time.sleep(0.3)
assert not done and open("notes.txt").read()
for _ in range(7): full.accept()
for t in waiting: t.join()
assert len(done) == 6
# A program that ends while it waits.
again = connected(U, "d/full")
pid = os.fork()
if pid == 0: connected(U, "d/full")
time.sleep(0.3); os.kill(pid, 15)
assert os.waitpid(pid, 0)[1] == 15
print("as before", end=" ")
try: socket.create_connection(("127.0.0.1", int(sys.argv[1]))); print("OPENED")
except OSError as e: print(e.errno)
"#;

    #[test]
    fn connections_are_as_without_it() {
        if !mechanism() {
            return;
        }
        let (closed, port) = serve_port();
        let out = Place::new().python(CONNECTIONS, &[&port.to_string()]);
        assert_eq!(text(&out), "as before 1\n");
        nobody_came(&closed);
    }

    /// Docker's default profile refuses `pidfd_getfd`: the isolation stays on and programs connect,
    /// to the ports of `hae serve` no more than elsewhere.
    #[test]
    fn where_no_socket_is_lent_programs_still_connect() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let (closed, port) = serve_port();
        let refuse = r#"
import ctypes, os, sys
class Op(ctypes.Structure):
    _fields_ = [("code", ctypes.c_ushort), ("jt", ctypes.c_ubyte), ("jf", ctypes.c_ubyte), ("k", ctypes.c_uint)]
class Program(ctypes.Structure):
    _fields_ = [("len", ctypes.c_ushort), ("ops", ctypes.POINTER(Op))]
ops = (Op * 4)(Op(0x20, 0, 0, 0), Op(0x15, 0, 1, 438), Op(6, 0, 0, 0x50001), Op(6, 0, 0, 0x7fff0000))
program = Program(4, ops)
prctl = ctypes.CDLL(None).prctl
zero = ctypes.c_ulong(0)
assert prctl(38, ctypes.c_ulong(1), zero, zero, zero) == 0
assert prctl(22, ctypes.c_ulong(2), ctypes.byref(program), zero, zero) == 0
os.execv(sys.argv[1], sys.argv[1:])
"#;
        let iso = format!("--iso={}", encode(&h.model).unwrap());
        let port = port.to_string();
        let (python, script) = ("/usr/bin/env", CONNECTIONS);
        let launcher = [
            BIN,
            "__session",
            &iso,
            python,
            "python3",
            "-c",
            script,
            &port,
        ];
        let program = [&["python3", "-c", refuse][..], &launcher].concat();
        let out = finish(h.command(None, &program));
        assert_eq!(text(&out), "as before 1\n");
        nobody_came(&closed);
    }

    /// `sudo` gains nothing: the program can never have more rights than it started with.
    #[test]
    fn a_setuid_program_gains_nothing() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let out = h.sh("sudo -n id -u; su -c 'id -u' < /dev/null");
        assert!(!text(&out).lines().any(|l| l == "0"), "{}", text(&out));
        assert!(h.works("grep NoNewPrivs /proc/self/status").contains('1'));
    }

    /// What the supervisor does for a program gives what the kernel would.
    #[test]
    fn files_are_as_without_it() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        for (script, expected) in [
            (
                "umask 077; : > f; mkdir d; stat -c %a f d; umask 022; : > g; stat -c %a g",
                "600\n700\n644\n",
            ),
            (
                "set -C; : > once; (: > once) 2>/dev/null || echo exists",
                "exists\n",
            ),
            ("echo a > n; echo b >> n; cat n", "a\nb\n"),
            ("ln -s made-later s; echo x > s; cat made-later", "x\n"),
            (
                "ln -s loop loop; cat loop 2>&1 | grep -c 'symbolic links'",
                "1\n",
            ),
            ("cat nothing 2>&1 | grep -c 'No such file'", "1\n"),
            ("cat notes.txt/ 2>&1 | grep -c 'Not a directory'", "1\n"),
            (
                "mkdir -p a/b/c && mkdir -p a/b/c && rmdir a/b/c && ls a/b",
                "",
            ),
            (
                "mkdir e; cd e; echo in > i; cat ../e/./i $PWD/i",
                "in\nin\n",
            ),
            (
                "exec 7<notes.txt; cat /dev/fd/7 | wc -l; cat /proc/self/fd/7 | wc -l",
                "1\n1\n",
            ),
            ("echo piped | cat /dev/stdin", "piped\n"),
            ("bash -c 'cat <(echo sub)'", "sub\n"),
            (
                "mkfifo p; (cat p > got) & echo through > p; wait; cat got",
                "through\n",
            ),
            ("mkfifo q; timeout 1 cat q; echo $?", "124\n"),
            ("tr '\\0' '\\n' < /proc/self/cmdline | head -1", "tr\n"),
            ("ls /dev/fd | wc -l", "4\n"),
            (
                "script -qec 'sh -c \"echo on-the-terminal > /dev/tty\"' /dev/null | tr -d '\\r'",
                "on-the-terminal\n",
            ),
            (
                "script -qec 'echo by-name > $(tty); ls -l $(tty) | cut -c1' /dev/null | tr -d '\\r'",
                "by-name\nc\n",
            ),
        ] {
            assert_eq!(h.works(script), expected, "{script}");
        }
        let python = r#"
import fcntl, os
fd = os.open(".", os.O_TMPFILE | os.O_RDWR, 0o640)
os.write(fd, b"unnamed")
folder = os.open("sub", os.O_RDONLY | os.O_DIRECTORY)
# With a folder given Python calls `linkat`, which can follow the link.
os.link("/proc/self/fd/%d" % fd, "named", src_dir_fd=folder, follow_symlinks=True)
assert open("named").read() == "unnamed"
inner = os.open("made", os.O_CREAT | os.O_RDWR, 0o600, dir_fd=folder)
assert os.path.exists("sub/made")
assert fcntl.fcntl(inner, fcntl.F_GETFD) & fcntl.FD_CLOEXEC
try: os.open("notes.txt", os.O_DIRECTORY); assert False
except NotADirectoryError: pass
try: os.open("sub", os.O_WRONLY); assert False
except IsADirectoryError: pass
os.symlink("notes.txt", "link")
try: os.open("link", os.O_NOFOLLOW); assert False
except OSError as e: assert e.errno == 40, e
os.truncate("named", 2); assert open("named").read() == "un"
os.utime("named", (1, 1)); assert os.stat("named").st_mtime == 1
os.setxattr("named", "user.t", b"v"); assert os.getxattr("named", "user.t") == b"v"
os.replace("named", "sub/made"); assert not os.path.exists("named")
import resource
resource.setrlimit(resource.RLIMIT_NOFILE, (20, 20))
held = []
try:
    while True: held.append(os.open("notes.txt", os.O_RDONLY))
except OSError as e: assert e.errno == 24, e
print("ok")
"#;
        let out = h.python(python, &[]);
        assert_eq!(text(&out), "ok\n");
    }

    /// A debugger of the program's own child works; nothing else on the system can be debugged.
    #[test]
    fn a_program_debugs_its_own_child() {
        if !mechanism() {
            return;
        }
        let script = "import ctypes, os, subprocess\n\
                      c = subprocess.Popen(['sleep', '30'])\n\
                      r = ctypes.CDLL(None).ptrace(16, c.pid, 0, 0)\n\
                      os.waitpid(c.pid, 0); c.kill(); print('attached', r)";
        let out = Place::new().python(script, &[]);
        assert_eq!(text(&out), "attached 0\n");
    }

    /// A compiler, a linker and their many processes.
    #[test]
    fn a_build_runs() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        put(
            &h.project.join("Cargo.toml"),
            "[package]\nname = \"t104\"\nedition = \"2024\"\n",
        );
        put(
            &h.project.join("src/main.rs"),
            "fn main() { print!(\"built\") }",
        );
        let cargo = std::env::var("CARGO").unwrap();
        let mut cmd = h.command(Some(&h.model), &[&cargo, "run", "-q", "--offline"]);
        for var in ["CARGO_HOME", "RUSTUP_HOME", "PATH"] {
            if let Some(value) = std::env::var_os(var) {
                cmd.env(var, value);
            }
        }
        cmd.env("RUSTC", Path::new(&cargo).with_file_name("rustc"))
            .env("CARGO_TARGET_DIR", h.project.join("target"));
        let out = cmd.output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "built", "{out:?}");
    }

    /// The engine sees the program's own end: its code, its signal, its group.
    #[test]
    fn the_program_ends_as_it_ended() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        assert_eq!(h.sh("exit 7").status.code(), Some(7));
        assert_eq!(h.sh("kill -KILL $$").status.signal(), Some(9));
        let out = h
            .command(Some(&h.model), &["no-such-program-t104"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(127), "{out:?}");
        assert!(text(&out).contains("cannot start no-such-program-t104"));
        for signal in [Signal::SIGTERM, Signal::SIGKILL] {
            let program = ["/bin/sh", "-c", "echo $$; sleep 60 & wait"];
            let mut child = h.command(Some(&h.model), &program).spawn().unwrap();
            let mut said = [0; 1];
            child
                .stdout
                .as_mut()
                .unwrap()
                .read_exact(&mut said)
                .unwrap();
            killpg(Pid::from_raw(child.id() as i32), signal).unwrap();
            let status = child.wait().unwrap();
            assert_eq!(status.signal(), Some(signal as i32));
        }
        let gone = within(Duration::from_secs(5), || h.supervisors().is_empty());
        assert!(gone, "left behind: {:?}", h.supervisors());
    }

    /// The process the engine knows is killed alone: the program does not go on without it.
    #[test]
    fn the_program_goes_with_the_process_the_engine_knows() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let program = ["/bin/sh", "-c", "echo $$; exec sleep 60"];
        let mut child = h.command(Some(&h.model), &program).spawn().unwrap();
        let mut pid = [0; 16];
        let n = child.stdout.as_mut().unwrap().read(&mut pid).unwrap();
        let pid = String::from_utf8_lossy(&pid[..n]).trim().to_owned();
        child.kill().unwrap();
        child.wait().unwrap();
        let at = PathBuf::from(format!("/proc/{pid}"));
        assert!(within(Duration::from_secs(5), || !at.exists()), "{pid}");
    }

    /// A program a command leaves behind goes on, is still closed out, and holds up nothing.
    #[test]
    fn what_is_left_behind_goes_on_inside() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        let start = Instant::now();
        let out = h.sh(
            "(sleep 3; cat .e* notes.txt; : > done) > late.txt 2>&1 < /dev/null & echo started",
        );
        assert!(start.elapsed() < Duration::from_millis(2500));
        assert_eq!(text(&out), "started\n");
        let done = h.project.join("done");
        assert!(within(Duration::from_secs(20), || done.exists()));
        let late = std::fs::read_to_string(h.project.join("late.txt")).unwrap();
        assert!(late.contains(REFUSED) && late.contains("is read elsewhere"));
        assert!(!late.contains(PLANTED), "{late}");
        let gone = within(Duration::from_secs(5), || h.supervisors().is_empty());
        assert!(gone, "left behind: {:?}", h.supervisors());
    }

    /// What `os.open` says: `open`, or the error's number.
    const CAN: &str = r#"
import ctypes, os, select, signal, sys, time
def can(path):
    try:
        os.close(os.open(path, os.O_RDONLY))
        return "open"
    except OSError as e:
        return str(e.errno)
def both(): return can("notes.txt") + " " + can(".env")
"#;

    /// The supervisor is killed, crashes (`abort`), or has a fault in one of its threads: from then on a
    /// program that outlives it opens nothing at all, nor does one that it starts. (The program
    /// the engine knows ends with its supervisor.)
    #[test]
    fn a_supervisor_that_is_gone_opens_nothing() {
        if !mechanism() {
            return;
        }
        let script = [
            CAN,
            r#"
held = os.open("notes.txt", os.O_RDONLY)
told = os.open("told.txt", os.O_CREAT | os.O_WRONLY)
def say(*words): os.write(told, (" ".join(map(str, words)) + "\n").encode())
supervisor = os.getppid()
say("before", both())
if os.fork():
    while True: signal.pause()
os.setsid()
if sys.argv[1] == "kill": os.kill(supervisor, signal.SIGKILL)
else: can("hae-test-supervisor-" + sys.argv[1])
end = time.time() + 10
while can("notes.txt") == "open" and time.time() < end: time.sleep(0.05)
say("after", both())
if os.fork() == 0:
    say("a child", both())
    os._exit(0)
os.wait()
if os.fork() == 0: os.execv("/bin/cat", ["cat", ".env"])
say("cat worked", os.wait()[1] == 0)
say("held", os.read(held, 11).decode())
say("end")
"#,
        ]
        .concat();
        for how in ["kill", "abort", "panic"] {
            let h = Place::new();
            let out = h.python(&script, &[how]);
            assert!(
                out.status.signal() == Some(9) || out.status.code() == Some(126),
                "{how}: {out:?}"
            );
            let told = || std::fs::read_to_string(h.project.join("told.txt")).unwrap_or_default();
            within(Duration::from_secs(20), || told().ends_with("end\n"));
            assert_eq!(
                told(),
                "before open 1\nafter 38 38\na child 38 38\ncat worked False\n\
                 held FAKE_SECRET\nend\n",
                "{how}"
            );
            assert!(!text(&out).contains(PLANTED), "{how}: {out:?}");
        }
    }

    /// A supervisor that hangs: a call waits, and is answered as ever when it goes on. `kill`
    /// returns before the threads it stops have stopped, and one still running answers as ever
    /// (CI run 19), so the program goes on only once each of them is stopped. Its `stat` files are
    /// opened before that: reading them asks nobody.
    #[test]
    fn a_stopped_supervisor_makes_the_program_wait() {
        if !mechanism() {
            return;
        }
        let script = [
            CAN,
            r#"
supervisor = os.getppid()
tasks = "/proc/%d/task" % supervisor
stats = [os.open(tasks + "/" + t + "/stat", os.O_RDONLY) for t in os.listdir(tasks)]
def stopped():
    return all(os.pread(f, 512, 0).rsplit(b") ", 1)[1][:1] == b"T" for f in stats)
answers, tell = os.pipe()
go, start = os.pipe()
if os.fork() == 0:
    os.read(go, 1)
    os.write(tell, both().encode())
    os._exit(0)
os.kill(supervisor, signal.SIGSTOP)
end = time.time() + 10
while not stopped() and time.time() < end: time.sleep(0.01)
# The first thread and those that answer (`WORKERS`).
all_stopped = len(stats) >= 5 and stopped()
os.write(start, b"g")
early = select.select([answers], [], [], 1.5)[0]
os.kill(supervisor, signal.SIGCONT)
print("stopped", all_stopped, "early", early, "then", os.read(answers, 100).decode())
"#,
        ]
        .concat();
        // Again and again: what depends on the scheduler shows on some runs only.
        for round in 0..20 {
            let out = Place::new().python(&script, &[]);
            assert_eq!(
                text(&out),
                "stopped True early [] then open 1\n",
                "round {round}"
            );
        }
    }

    /// 250 processes that open at the same time, half a hundred more that wait at a named pipe:
    /// each gets the right answer, whatever the others do.
    #[test]
    fn a_program_with_many_children_is_closed_out_in_each() {
        if !mechanism() {
            return;
        }
        let script = [
            CAN,
            r#"
os.mkfifo("p")
waiting = []
for _ in range(50):
    pid = os.fork()
    if pid == 0:
        os.open("p", os.O_RDONLY)
        os._exit(0)
    waiting.append(pid)
answers, tell = os.pipe()
for i in range(200):
    if os.fork() == 0:
        if i % 4 == 0: os.fork()
        said = {both() + " " + can("sub/.env.local") for _ in range(20)}
        os.write(tell, (",".join(sorted(said)) + "\n").encode())
        os._exit(0)
os.close(tell)
lines = os.fdopen(answers).read().splitlines()
print(len(lines), sorted(set(lines)))
writer = os.open("p", os.O_WRONLY)
print("woken", sum(os.waitpid(pid, 0)[1] == 0 for pid in waiting))
"#,
        ]
        .concat();
        let out = Place::new().python(&script, &[]);
        assert_eq!(text(&out), "250 ['open 1 1']\nwoken 50\n");
    }

    /// A program without the system's C library loaded: what `LD_PRELOAD` would not reach.
    #[test]
    fn a_static_program_is_closed_out() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        put(
            &h.root.join("reads.rs"),
            r#"fn main() {
                for path in ["notes.txt", ".env", "../data/hae/model-keys/keys.json"] {
                    match std::fs::read_to_string(path) {
                        Ok(text) => print!("{text}"),
                        Err(e) => println!("{path}: {e}"),
                    }
                }
            }"#,
        );
        let cargo = std::env::var("CARGO").unwrap();
        let built = Command::new(Path::new(&cargo).with_file_name("rustc"))
            .args(["-C", "target-feature=+crt-static", "reads.rs"])
            .current_dir(&h.root)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        let program = h.root.join("reads");
        assert!(!has_interpreter(&std::fs::read(&program).unwrap()));
        let program = [program.to_str().unwrap()];
        let run = |policy| text(&finish(h.command(policy, &program)));
        assert_eq!(run(None).matches(PLANTED).count(), 2);
        let refused = "Operation not permitted (os error 1)";
        assert_eq!(
            run(Some(&h.model)),
            format!(
                "FAKE_SECRET is read elsewhere\n.env: {refused}\n\
                 ../data/hae/model-keys/keys.json: {refused}\n"
            )
        );
    }

    /// Whether a 64-bit ELF file names a dynamic loader (a `PT_INTERP` program header).
    fn has_interpreter(elf: &[u8]) -> bool {
        let half = |at: usize| u16::from_le_bytes([elf[at], elf[at + 1]]) as usize;
        let headers = u64::from_le_bytes(elf[32..40].try_into().unwrap()) as usize;
        (0..half(56)).any(|n| elf[headers + n * half(54)..][..4] == [3, 0, 0, 0])
    }

    /// A program with a seccomp filter of its own: one that allows everything, or hands calls to a
    /// debugger, opens nothing; one that refuses is obeyed; a second supervisor is refused.
    /// `io_uring`, which opens files without a system call for each, is refused.
    #[test]
    fn a_programs_own_filter_and_io_uring_open_nothing() {
        if !mechanism() {
            return;
        }
        let script = [
            CAN,
            r#"
libc = ctypes.CDLL(None, use_errno=True)
x86 = os.uname().machine == "x86_64"
seccomp, openat = (317, 257) if x86 else (277, 56)
class Op(ctypes.Structure):
    _fields_ = [("code", ctypes.c_ushort), ("jt", ctypes.c_ubyte), ("jf", ctypes.c_ubyte), ("k", ctypes.c_uint)]
class Program(ctypes.Structure):
    _fields_ = [("len", ctypes.c_ushort), ("ops", ctypes.POINTER(Op))]
def on_openat(action, flags):
    ops = (Op * 4)(Op(0x20, 0, 0, 0), Op(0x15, 0, 1, openat), Op(6, 0, 0, action), Op(6, 0, 0, 0x7fff0000))
    got = libc.syscall(seccomp, 1, flags, ctypes.byref(Program(4, ops)))
    return "installed" if got == 0 else "errno %d" % ctypes.get_errno()
for what, action, flags in [
    ("allows", 0x7fff0000, 0),
    ("traces", 0x7ff00000, 0),
    ("refuses", 0x50063, 0),
    ("listens", 0x7fc00000, 8),
]:
    sys.stdout.flush()
    if os.fork() == 0:
        print(what, on_openat(action, flags), both(), flush=True)
        os._exit(0)
    os.wait()
params = ctypes.create_string_buffer(120)
print("io_uring", libc.syscall(425, 8, params), ctypes.get_errno())
"#,
        ]
        .concat();
        let out = Place::new().python(&script, &[]);
        assert_eq!(
            text(&out),
            "allows installed open 1\ntraces installed open 1\nrefuses installed 99 99\n\
             listens errno 16 open 1\nio_uring -1 1\n"
        );
    }

    /// The other entries of the processor: a 32-bit program, a 64-bit one that makes 32-bit calls
    /// (`int 0x80`, whose numbers are others), and an x32 number. All of their calls "do not exist".
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn a_32_bit_call_opens_nothing() {
        if !mechanism() {
            return;
        }
        let h = Place::new();
        put(
            &h.root.join("cat.s"),
            r#"
.globl _start
_start: mov $5, %eax; mov $path, %ebx; xor %ecx, %ecx; int $0x80
        mov %eax, %ebx; mov $3, %eax; mov $buf, %ecx; mov $64, %edx; int $0x80
        mov %eax, %edx; mov $4, %eax; mov $1, %ebx; mov $buf, %ecx; int $0x80
        mov $1, %eax; xor %ebx, %ebx; int $0x80
        hlt
.data
path:   .asciz ".env"
.bss
.lcomm buf, 64
"#,
        );
        for (bits, format) in [("32", "elf_i386"), ("64", "elf_x86_64")] {
            let build = format!("as --{bits} -o cat.o cat.s && ld -m {format} -o cat{bits} cat.o");
            let mut sh = Command::new("/bin/sh");
            let built = sh.args(["-c", &build]).current_dir(&h.root).output();
            assert!(built.as_ref().unwrap().status.success(), "{built:?}");
            let program = h.root.join(format!("cat{bits}"));
            let program = [program.to_str().unwrap()];
            // Without the isolation it reads the file, so the runner's kernel has this entry.
            let off = finish(h.command(None, &program));
            assert!(text(&off).contains(PLANTED), "{bits}: {off:?}");
            let on = finish(h.command(Some(&h.model), &program));
            assert_eq!(text(&on), "", "{bits}");
            // Not even `exit` exists for it: it runs on into `hlt`.
            assert_eq!(on.status.signal(), Some(11), "{bits}: {on:?}");
        }
        let script = "import ctypes; c = ctypes.CDLL(None, use_errno=True)\n\
                      print(c.syscall(0x40000002, b'.env', 0), ctypes.get_errno())";
        assert_eq!(text(&h.python(script, &[])), "-1 38\n");
    }

    /// A kernel or a container that refuses one of the calls the mechanism needs (here a filter of
    /// the test's own does): the isolation is off, said at start and by the doctor with what to do,
    /// and a command that names a `.env` file is asked about.
    #[tokio::test(flavor = "multi_thread")]
    async fn without_the_mechanism_it_is_off_in_words_and_the_text_gate_asks() {
        if !mechanism() {
            return;
        }
        let (seccomp, readv) = if cfg!(target_arch = "x86_64") {
            (317, 310)
        } else {
            (277, 270)
        };
        let reason = "off: this kernel or container does not allow seccomp user notification";
        let fix =
            "fix: let the container's seccomp profile allow seccomp, ptrace and process_vm_readv";
        for call in [seccomp, readv] {
            let p = Project::new();
            p.write(".env", format!("FAKE_SECRET={PLANTED}\n"));
            let wrapper = p.home.path().join("hae-without");
            let script = format!(
                r#"#!/usr/bin/env python3
import ctypes, os, sys
class Op(ctypes.Structure):
    _fields_ = [("code", ctypes.c_ushort), ("jt", ctypes.c_ubyte), ("jf", ctypes.c_ubyte), ("k", ctypes.c_uint)]
class Program(ctypes.Structure):
    _fields_ = [("len", ctypes.c_ushort), ("ops", ctypes.POINTER(Op))]
ops = (Op * 4)(Op(0x20, 0, 0, 0), Op(0x15, 0, 1, {call}), Op(6, 0, 0, 0x50001), Op(6, 0, 0, 0x7fff0000))
program = Program(4, ops)
prctl = ctypes.CDLL(None).prctl
zero = ctypes.c_ulong(0)
assert prctl(38, ctypes.c_ulong(1), zero, zero, zero) == 0
assert prctl(22, ctypes.c_ulong(2), ctypes.byref(program), zero, zero) == 0
os.execv("{BIN}", ["{BIN}"] + sys.argv[1:])
"#
            );
            hae_testkit::write_program(&wrapper, script).unwrap();
            let server = MockNvidia::start(vec![
                calls(&[("b", "bash", json!({"command": "cat .env"}))]),
                answer("done"),
                answer("done"),
            ])
            .await;
            let start = |args: &[&str]| {
                let mut cmd = Command::new(&wrapper);
                cmd.args(args)
                    .current_dir(&p.dir)
                    .env_clear()
                    .env("PATH", std::env::var("PATH").unwrap())
                    .env("HOME", p.home.path())
                    .env("HAE_CONFIG_CONTENT", config(&server, json!({})).to_string());
                for (var, dir) in [
                    ("XDG_CONFIG_HOME", "config"),
                    ("XDG_DATA_HOME", "data"),
                    ("XDG_STATE_HOME", "state"),
                ] {
                    cmd.env(var, p.home.path().join(dir));
                }
                tokio::task::block_in_place(|| cmd.output().unwrap())
            };
            let doctor = text(&start(&["doctor"]));
            assert!(
                doctor.contains(&format!("warn  isolation   {reason}")),
                "{doctor}"
            );
            assert!(doctor.contains(fix), "{doctor}");
            let run = text(&start(&["run", "--auto", "--format", "json", "go"]));
            assert!(run.contains(&format!("isolation: {reason}")), "{run}");
            assert!(run.contains("permission_requested"), "{run}");
            assert!(!run.contains(PLANTED), "{run}");
        }
    }
}
