//! T114: stopping a command stops everything it started, by pid. A signal to the process group is
//! not enough (a child may leave it) and may be refused (inside an OpenShell sandbox).
//!
//! A tree is the started process (leader of its own session, `child::OwnGroup`), the members of its
//! group or session, and every descendant of those. SIGTERM, then SIGKILL after [`GRACE`]; no wait
//! is without a bound. A process is remembered with its start time, so a reused number is never
//! signalled, and a group number counts only while a remembered member still holds it.
//
// shortcut: a process that forked twice into a new session before the first look has no link left to
// the command (Linux without the supervisor, macOS); a cgroup, or a job object, is the fix.
// shortcut: between the look and the signal a number can still be reused (microseconds); Linux
// pidfds would close it.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;

/// From SIGTERM to SIGKILL.
pub const GRACE: Duration = Duration::from_millis(500);
/// How long the SIGKILLed are waited for.
const KILL_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Proc {
    pid: i32,
    ppid: i32,
    pgid: i32,
    /// The session (Linux); 0 where it cannot be read.
    sid: i32,
    zombie: bool,
    start: String,
}

#[cfg(target_os = "linux")]
fn table() -> Vec<Proc> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            parse_stat(pid, &stat)
        })
        .collect()
}

/// `/proc/<pid>/stat`: after the name's last `)`, the state, ppid, pgrp, session and, as the 20th
/// of those, the start time.
#[cfg(any(test, target_os = "linux"))]
fn parse_stat(pid: i32, stat: &str) -> Option<Proc> {
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some(Proc {
        pid,
        zombie: matches!(*fields.first()?, "Z" | "X"),
        ppid: fields.get(1)?.parse().ok()?,
        pgid: fields.get(2)?.parse().ok()?,
        sid: fields.get(3)?.parse().ok()?,
        start: (*fields.get(19)?).to_owned(),
    })
}

/// macOS has no `/proc`: the system's `ps`, by its fixed path.
#[cfg(not(target_os = "linux"))]
fn table() -> Vec<Proc> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,ppid=,pgid=,stat=,lstart="])
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(parse_ps)
        .collect()
}

#[cfg(any(test, not(target_os = "linux")))]
fn parse_ps(line: &str) -> Option<Proc> {
    let mut fields = line.split_whitespace();
    let mut number = || fields.next()?.parse::<i32>().ok();
    let (pid, ppid, pgid) = (number()?, number()?, number()?);
    let zombie = fields.next()?.starts_with('Z');
    let start = fields.collect::<Vec<_>>().join(" ");
    Some(Proc {
        pid,
        ppid,
        pgid,
        sid: 0,
        zombie,
        start,
    })
}

/// What one started command still runs.
#[derive(Debug)]
pub struct Tree {
    group: i32,
    /// Every member ever seen, with its start time.
    seen: BTreeMap<i32, String>,
    /// No look yet: the caller has just held or reaped the leader, so the group is its.
    fresh: bool,
}

impl Tree {
    fn new(group: i32) -> Self {
        Self {
            group,
            seen: BTreeMap::new(),
            fresh: true,
        }
    }

    /// The live members in `table`, remembered.
    fn members(&mut self, table: &[Proc]) -> Vec<i32> {
        let me = std::process::id() as i32;
        let group = self.group;
        let known = |p: &Proc| self.seen.get(&p.pid) == Some(&p.start);
        let in_group = |p: &Proc| p.pgid == group || p.sid == group;
        // A number with no member left may be another program's now.
        let trusted = self.fresh || table.iter().any(|p| in_group(p) && known(p));
        let mut found: BTreeMap<i32, &Proc> = table
            .iter()
            .filter(|p| known(p) || (trusted && (in_group(p) || p.pid == group)))
            .map(|p| (p.pid, p))
            .collect();
        loop {
            let more: Vec<&Proc> = table
                .iter()
                .filter(|p| !found.contains_key(&p.pid) && found.contains_key(&p.ppid))
                .collect();
            if more.is_empty() {
                break;
            }
            found.extend(more.into_iter().map(|p| (p.pid, p)));
        }
        found.retain(|pid, _| *pid > 1 && *pid != me);
        self.fresh &= found.is_empty();
        self.seen
            .extend(found.iter().map(|(pid, p)| (*pid, p.start.clone())));
        found
            .values()
            .filter(|p| !p.zombie)
            .map(|p| p.pid)
            .collect()
    }

    /// SIGTERM, then SIGKILL after [`GRACE`], again for whatever appears meanwhile. Returns the
    /// pids still there after [`KILL_WAIT`]. Blocks for at most their sum.
    fn stop(mut self) -> Vec<i32> {
        let start = Instant::now();
        let mut told = std::collections::BTreeSet::new();
        loop {
            let table = table();
            if table.is_empty() {
                // No list of processes: the group is all there is to name.
                let _ = killpg(Pid::from_raw(self.group), Signal::SIGKILL);
                return Vec::new();
            }
            let alive = self.members(&table);
            let past = start.elapsed();
            if alive.is_empty() || past > GRACE + KILL_WAIT {
                return alive;
            }
            for pid in alive {
                let pid_ = Pid::from_raw(pid);
                if past >= GRACE {
                    let _ = kill(pid_, Signal::SIGKILL);
                } else if told.insert(pid) {
                    let _ = kill(pid_, Signal::SIGTERM);
                    // A stopped process takes its SIGTERM only when it goes on.
                    let _ = kill(pid_, Signal::SIGCONT);
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The commands that run now, by their leader, and those left behind by a shell that ended.
static LIVE: Mutex<Vec<i32>> = Mutex::new(Vec::new());
static BACKGROUND: Mutex<Vec<Tree>> = Mutex::new(Vec::new());
/// Stops under way, so `hae` does not end before them.
static STOPPING: AtomicUsize = AtomicUsize::new(0);
/// [`stop_all`] ran: a command started after it is stopped at once.
static ENDING: AtomicBool = AtomicBool::new(false);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stops `tree` on a thread of its own: a dropped call never waits for a process to end.
pub fn stop_detached(tree: Tree) -> Option<JoinHandle<Vec<i32>>> {
    STOPPING.fetch_add(1, Ordering::SeqCst);
    let work = move || {
        let left = tree.stop();
        if !left.is_empty() {
            report_left(&left);
        }
        STOPPING.fetch_sub(1, Ordering::SeqCst);
        left
    };
    thread::Builder::new().spawn(work).ok()
}

/// Standard error may be a closed pipe or the TUI's screen: written only when it is not a terminal.
fn report_left(left: &[i32]) {
    use std::io::{IsTerminal, Write};
    let mut err = std::io::stderr();
    if !err.is_terminal() {
        let _ = writeln!(err, "hae: could not stop process(es) {left:?}");
    }
}

/// A command from its start to the end of its call. Dropped before [`Running::ended`] (Esc, a Steer,
/// a session's end), it is stopped.
#[derive(Debug)]
pub struct Running(Option<i32>);

impl Running {
    /// `pid`: the just started leader (`child::OwnGroup`), not yet reaped.
    pub fn new(pid: Option<u32>) -> Self {
        let pid = pid.and_then(|p| i32::try_from(p).ok()).filter(|p| *p > 1);
        lock(&LIVE).extend(pid);
        let mut running = Self(pid);
        if ENDING.load(Ordering::SeqCst) {
            let _ = running.stop();
        }
        running
    }

    /// The leader's number, once: `None` when the stop at `hae`'s exit already has it.
    fn take(&mut self) -> Option<i32> {
        let pid = self.0.take()?;
        let mut live = lock(&LIVE);
        let at = live.iter().position(|p| *p == pid)?;
        live.swap_remove(at);
        Some(pid)
    }

    /// Stops the tree on a thread; the handle gives the pids that could not be stopped.
    pub fn stop(&mut self) -> Option<JoinHandle<Vec<i32>>> {
        stop_detached(Tree::new(self.take()?))
    }

    /// The call ended by itself and the leader is reaped: what it left behind, if anything.
    pub fn ended(&mut self) -> Option<Tree> {
        let pid = self.take()?;
        // ESRCH alone says the group is empty (a sandbox may refuse even signal 0).
        if killpg(Pid::from_raw(pid), None) == Err(nix::errno::Errno::ESRCH) {
            return None;
        }
        let mut tree = Tree::new(pid);
        (!tree.members(&table()).is_empty()).then_some(tree)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Remembers what a command left running, to stop it when `hae` ends.
pub fn keep(tree: Tree) {
    let mut jobs = lock(&BACKGROUND);
    let now = table();
    if !now.is_empty() {
        jobs.retain_mut(|t| !t.members(&now).is_empty());
    }
    jobs.push(tree);
}

fn stop_every(trees: Vec<Tree>) {
    let handles: Vec<_> = trees.into_iter().filter_map(stop_detached).collect();
    for handle in handles {
        let _ = handle.join();
    }
    // Stops begun by dropped calls.
    let start = Instant::now();
    while STOPPING.load(Ordering::SeqCst) > 0 && start.elapsed() < GRACE + KILL_WAIT {
        thread::sleep(Duration::from_millis(20));
    }
}

/// Stops the background jobs, and waits for the stops under way. Blocks, within a bound.
pub fn stop_background() {
    stop_every(std::mem::take(&mut *lock(&BACKGROUND)));
}

/// At `hae`'s end: the commands that still run as well.
pub fn stop_all() {
    ENDING.store(true, Ordering::SeqCst);
    let mut trees = std::mem::take(&mut *lock(&BACKGROUND));
    trees.extend(lock(&LIVE).drain(..).map(Tree::new));
    stop_every(trees);
}

/// Every live process descended from `root`, not `root` itself.
pub fn descendants(root: i32) -> Vec<i32> {
    let table = table();
    let mut found = vec![root];
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        let children: Vec<i32> = table
            .iter()
            .filter(|p| p.ppid == parent && !p.zombie && !found.contains(&p.pid))
            .map(|p| p.pid)
            .collect();
        found.extend(children);
        at += 1;
    }
    found.split_off(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: i32, ppid: i32, pgid: i32, start: &str) -> Proc {
        Proc {
            pid,
            ppid,
            pgid,
            sid: 0,
            zombie: false,
            start: start.to_owned(),
        }
    }

    #[test]
    fn a_reused_group_number_is_never_signalled() {
        let mut tree = Tree::new(100);
        // The leader is reaped; its job and the job's own-group child are left.
        let first = [p(101, 1, 100, "a"), p(102, 101, 102, "b")];
        assert_eq!(tree.members(&first), [101, 102]);
        // All ended, and another program got the number 100.
        assert!(
            tree.members(&[p(100, 1, 100, "z"), p(103, 100, 100, "z")])
                .is_empty()
        );
        // A reused pid with another start time is a stranger too.
        assert!(tree.members(&[p(101, 1, 101, "z")]).is_empty());
        // While a remembered member holds the group, its new members are ours.
        let still = [p(101, 1, 100, "a"), p(104, 1, 100, "c")];
        assert_eq!(tree.members(&still), [101, 104]);
    }

    #[test]
    fn the_process_lists_are_read() {
        let ps = parse_ps("  12   1  12 Ss   Mon Dec 28 10:00:00 2026").unwrap();
        assert_eq!((ps.pid, ps.ppid, ps.pgid, ps.zombie), (12, 1, 12, false));
        assert_eq!(ps.start, "Mon Dec 28 10:00:00 2026");
        let line = "12 (a) b) Z 1 12 12 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 777 0 0";
        let stat = parse_stat(12, line).unwrap();
        assert_eq!(
            (stat.ppid, stat.pgid, stat.sid, stat.zombie),
            (1, 12, 12, true)
        );
        assert_eq!(stat.start, "777");
    }
}
