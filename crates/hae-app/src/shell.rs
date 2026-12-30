//! The login shell's environment (DESKTOP-APP.md §3.3). An app started from its icon has neither the
//! keys nor the `PATH` the person set in their shell, so the shell is asked once: it starts as in a
//! terminal and runs this program, which prints the environment it was given.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// How long the shell may take.
pub const LIMIT: Duration = Duration::from_secs(10);
/// The argument that makes this program print its environment.
pub const PRINT: &str = "--print-environment";

/// Names and values. They may hold the person's keys: never shown, never written.
pub type Env = Vec<(OsString, OsString)>;

/// Carries the mark of one start to the program that prints.
const MARK: &str = "HAE_APP_MARK";
/// The most that is read, with what the shell's files print.
const MOST: u64 = 2 * 1024 * 1024;
const PROGRAM: &str = "HAE_APP_PROGRAM";
/// The shell's own, not the person's settings.
const NOT_KEPT: [&str; 6] = [MARK, PROGRAM, "PWD", "OLDPWD", "SHLVL", "_"];

/// Around the environment: what the shell's own files print is not taken for it. `random` is new at each
/// start (T131-004), so text a file prints cannot hold it.
fn mark(random: &OsStr) -> Vec<u8> {
    [b"\0hae-app-environment-", random.as_bytes(), b"\0"].concat()
}

/// For [`PRINT`].
pub fn print() -> std::io::Result<()> {
    let mark = mark(&std::env::var_os(MARK).unwrap_or_default());
    let mut text = mark.clone();
    for (name, value) in std::env::vars_os() {
        text.extend_from_slice(name.as_bytes());
        text.push(b'=');
        text.extend_from_slice(value.as_bytes());
        text.push(0);
    }
    text.extend_from_slice(&mark);
    let mut out = std::io::stdout();
    out.write_all(&text)?;
    out.flush()
}

/// What the person's login shell says; `None`: it could not be read. Blocks for [`LIMIT`] at most.
pub fn login() -> Option<Env> {
    // The system gives a graphical session `SHELL` from the account.
    let shell = std::env::var_os("SHELL").filter(|s| Path::new(s).is_absolute())?;
    ask(Path::new(&shell), &std::env::current_exe().ok()?, LIMIT)
}

/// Starts `shell` as a login and interactive one, which reads every settings file a terminal would,
/// to run `program` with [`PRINT`]. After `limit` it is stopped, with what it started.
pub fn ask(shell: &Path, program: &Path, limit: Duration) -> Option<Env> {
    // Through `env` and a variable: every shell reads this the same way, whatever the path holds.
    let line = format!("/usr/bin/env \"${PROGRAM}\" {PRINT}");
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).ok()?;
    let random = OsString::from(format!("{:032x}", u128::from_ne_bytes(bytes)));
    let mut command = Command::new(shell);
    command
        .args(["-l", "-i", "-c", &line])
        .env(PROGRAM, program)
        .env(MARK, &random)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(home) = std::env::home_dir().filter(|home| home.is_dir()) {
        command.current_dir(home);
    }
    let mut child = command.spawn().ok()?;
    let mut tree = hae_config::tree::Running::new(Some(child.id()));
    let out = child.stdout.take()?;
    let (said, answer) = mpsc::channel();
    let mark = mark(&random);
    std::thread::spawn(move || drop(said.send(read(out, &mark))));
    let env = answer.recv_timeout(limit).ok().flatten();
    if env.is_none() {
        // On a thread of its own.
        let _ = tree.stop();
    }
    std::thread::spawn(move || {
        let _ = child.wait();
        // An agent its files started (for ssh, say) is the person's, and stays.
        let _ = tree.ended();
    });
    env
}

/// Up to the second mark, not to the end: a program left in the background may hold the pipe open.
fn read(out: impl Read, mark: &[u8]) -> Option<Env> {
    let (mut out, mut text, mut buf) = (out.take(MOST), Vec::new(), [0; 8192]);
    loop {
        match out.read(&mut buf) {
            Ok(n @ 1..) => text.extend_from_slice(&buf[..n]),
            _ => return None,
        }
        // The rest of a long text is searched once more a read: 2 MB at most, for one answer.
        if let Some(env) = between(&text, mark) {
            return Some(parse(env));
        }
    }
}

fn between<'a>(text: &'a [u8], mark: &[u8]) -> Option<&'a [u8]> {
    let find = |text: &[u8]| text.windows(mark.len()).position(|part| part == mark);
    let rest = &text[find(text)? + mark.len()..];
    Some(&rest[..find(rest)?])
}

fn parse(text: &[u8]) -> Env {
    text.split(|byte| *byte == 0)
        .filter_map(|entry| {
            let at = entry
                .iter()
                .position(|byte| *byte == b'=')
                .filter(|at| *at > 0)?;
            let name = OsStr::from_bytes(&entry[..at]);
            let kept = !NOT_KEPT.iter().any(|not| name == *not);
            kept.then(|| {
                (
                    name.to_owned(),
                    OsString::from_vec(entry[at + 1..].to_vec()),
                )
            })
        })
        .collect()
}
