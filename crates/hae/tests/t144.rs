//! T144-001: a program done while another thread makes a pipe inherits it (macOS has no
//! `pipe2`). A long-lived one must not keep it: the launcher and the engine close what they were
//! handed before they go on.
#![cfg(unix)]

use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use hae_config::child::{self, Class, Mode, Policy, Reason};

const THREADS: usize = 12;
const READERS: usize = 24;
const EACH: usize = 80;
/// Longer than [`ENDS`], so a pipe one of them holds is seen as held.
const LIVES: &str = "120";
const ENDS: Duration = Duration::from_secs(30);

/// Kills and reaps them, also when the test fails.
struct LongLived(Vec<Child>);

impl Drop for LongLived {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Through the launcher, with no work of its own between two starts.
fn start(program: &str) -> std::process::Command {
    let mut command = child::std_command_as(program, Class::TeamGit);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    command
}

#[test]
fn t144_001_the_read_of_a_short_program_ends_beside_long_lived_ones() {
    child::set_launcher(env!("CARGO_BIN_EXE_hae").into());
    child::set_isolation(Mode::Off(Reason::Env), Policy::default(), Policy::default());
    let done = AtomicBool::new(false);
    let held = AtomicUsize::new(0);
    let reading = AtomicUsize::new(READERS);
    std::thread::scope(|scope| {
        let long: Vec<_> = (0..THREADS)
            .map(|_| {
                scope.spawn(|| {
                    let mut long = LongLived(Vec::new());
                    for _ in 0..EACH {
                        let mut sleep = start("sleep");
                        sleep.arg(LIVES).stdout(Stdio::null());
                        long.0.push(sleep.spawn().unwrap());
                    }
                    long
                })
            })
            .collect();
        for _ in 0..READERS {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) && held.load(Ordering::Relaxed) == 0 {
                    let mut echo = start("echo");
                    let echo = echo.arg("said").stdout(Stdio::piped()).spawn().unwrap();
                    let (ended, end) = mpsc::channel();
                    std::thread::spawn(move || ended.send(echo.wait_with_output()));
                    match end.recv_timeout(ENDS) {
                        Ok(out) => assert_eq!(out.unwrap().stdout, b"said\n"),
                        Err(_) => {
                            held.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                reading.fetch_sub(1, Ordering::Relaxed);
            });
        }
        // Kept until every read ended: killing them is what would free a held pipe.
        let long: Vec<_> = long.into_iter().map(|t| t.join()).collect();
        done.store(true, Ordering::Relaxed);
        while reading.load(Ordering::Relaxed) > 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(long);
    });
    let held = held.load(Ordering::Relaxed);
    assert_eq!(held, 0, "a long-lived program kept a short one's pipe");
}

/// The same without luck: a pipe that is not yet close-on-exec, as between `pipe` and `fcntl`, is
/// there when a long-lived program starts.
#[test]
fn t144_001_a_started_program_keeps_no_descriptor_it_was_handed() {
    child::set_launcher(env!("CARGO_BIN_EXE_hae").into());
    child::set_isolation(Mode::Off(Reason::Env), Policy::default(), Policy::default());
    let (read, write) = nix::unistd::pipe().unwrap();
    let mut sleep = start("sleep");
    sleep.arg(LIVES).stdout(Stdio::null());
    let long = LongLived(vec![sleep.spawn().unwrap()]);
    drop(write);
    let (ended, end) = mpsc::channel();
    std::thread::spawn(move || ended.send(std::fs::File::from(read).read(&mut [0])));
    let read = end.recv_timeout(ENDS);
    drop(long);
    assert_eq!(
        read.expect("the started program holds the pipe").unwrap(),
        0
    );
}
