//! T114: stopping a command stops everything it started, by pid. A signal to the process group is
//! not enough (a child may leave it) and may be refused (inside an OpenShell sandbox).
//!
//! A tree is the started process (leader of its own session, `child::OwnGroup`), the members of its
//! group or session, every descendant of those, and whatever has the command's output pipe as its
//! own output (T117-006). The members are frozen (SIGSTOP) before they are signalled, so none
//! starts another that the look missed. SIGTERM, then SIGKILL after [`GRACE`]; no wait
//! is without a bound. A process is remembered with its start time, so a reused number is never
//! signalled, and a group number counts only while a remembered member still holds it.
//
// shortcut: a process that forked twice into a new session with its output sent elsewhere has no
// link left to the command (Linux and macOS); a cgroup, or a job object, is the fix.
// shortcut: between the look and the signal a number can still be reused (microseconds); Linux
// pidfds would close it.

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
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

/// Our read ends of a command's output pipes, held so their numbers name these pipes.
type Outputs = Vec<OwnedFd>;

/// The processes whose standard output or error is one of `outputs`.
#[cfg(target_os = "linux")]
fn holders(outputs: &[OwnedFd]) -> Vec<i32> {
    let link = |path: String| std::fs::read_link(path).ok();
    let pipes: Vec<_> = (outputs.iter())
        .filter_map(|fd| link(format!("/proc/self/fd/{}", fd.as_raw_fd())))
        .collect();
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            (1..=2)
                .any(|fd| link(format!("/proc/{pid}/fd/{fd}")).is_some_and(|l| pipes.contains(&l)))
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn holders(outputs: &[OwnedFd]) -> Vec<i32> {
    let ours: Vec<String> = outputs
        .iter()
        .map(|fd| fd.as_raw_fd().to_string())
        .collect();
    let out = std::process::Command::new("/usr/sbin/lsof")
        .args(["-w", "-nP", "-Fpfdn", "-d"])
        .arg(format!("1,2,{}", ours.join(",")))
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    parse_holders(
        &String::from_utf8_lossy(&out.stdout),
        std::process::id() as i32,
        &ours,
    )
}

/// `lsof`'s fields `p`, `f`, `d` (a pipe end's address) and `n` (`->` its other end). The holders
/// have at 1 or 2 the other end of what `me` has at `ours`.
#[cfg(any(test, not(target_os = "linux")))]
fn parse_holders(out: &str, me: i32, ours: &[String]) -> Vec<i32> {
    let (mut pid, mut fd) = (0, "");
    let mut ends = BTreeSet::new();
    let mut others = Vec::new();
    for line in out.lines() {
        let (field, value) = line.split_at(line.len().min(1));
        match field {
            "p" => pid = value.parse().unwrap_or(0),
            "f" => fd = value,
            "d" if pid != me && matches!(fd, "1" | "2") => others.push((pid, value)),
            "n" if pid == me && ours.iter().any(|o| o == fd) => {
                ends.extend(value.strip_prefix("->"));
            }
            _ => {}
        }
    }
    let found: BTreeSet<i32> = (others.into_iter())
        .filter(|(_, end)| ends.contains(end))
        .map(|(pid, _)| pid)
        .collect();
    found.into_iter().collect()
}

/// What one started command still runs.
#[derive(Debug)]
pub struct Tree {
    group: i32,
    /// Every member ever seen, with its start time.
    seen: BTreeMap<i32, String>,
    /// No look yet: the caller has just held or reaped the leader, so the group is its.
    fresh: bool,
    outputs: Outputs,
}

impl Tree {
    fn new(group: i32) -> Self {
        Self {
            group,
            seen: BTreeMap::new(),
            fresh: true,
            outputs: Vec::new(),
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
    fn stop(self) -> Vec<i32> {
        self.stop_with(table)
    }

    /// No list of processes. A fresh tree's group is its own (the leader is not reaped, or just
    /// was); a remembered number may be another program's by now, so it is left and named
    /// (T117-007).
    fn unlisted(&self) -> Vec<i32> {
        if !self.fresh {
            return self.seen.keys().copied().collect();
        }
        let _ = killpg(Pid::from_raw(self.group), Signal::SIGKILL);
        Vec::new()
    }

    fn stop_with(mut self, list: impl Fn() -> Vec<Proc>) -> Vec<i32> {
        let start = Instant::now();
        let mut told = BTreeSet::new();
        loop {
            let table = list();
            if table.is_empty() {
                return self.unlisted();
            }
            let mut alive = self.members(&table);
            let past = start.elapsed();
            if past > GRACE + KILL_WAIT {
                return alive;
            }
            if alive.is_empty() {
                // What left the session and lost its parent still writes where the command did.
                if self.adopt_holders(&table) {
                    continue;
                }
                return alive;
            }
            let kill_now = past >= GRACE;
            if kill_now || alive.iter().any(|p| !told.contains(p)) {
                alive = self.freeze(alive, &list);
                // Children first: a parent that goes on first may leave their group orphaned.
                alive.sort_unstable_by(|a, b| b.cmp(a));
                for &pid in &alive {
                    if kill_now {
                        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
                    } else if told.insert(pid) {
                        let _ = kill(Pid::from_raw(pid), Signal::SIGTERM);
                    }
                }
                // A stopped process takes its SIGTERM only when it goes on.
                for &pid in &alive {
                    let _ = kill(Pid::from_raw(pid), Signal::SIGCONT);
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// SIGSTOP to every member, looking again until a look finds nobody new: a stopped process
    /// starts nothing, so the signals that follow leave no child behind. Returns them all.
    fn freeze(&mut self, mut alive: Vec<i32>, list: &impl Fn() -> Vec<Proc>) -> Vec<i32> {
        let start = Instant::now();
        let mut frozen = BTreeSet::new();
        loop {
            let mut more = false;
            for &pid in &alive {
                if frozen.insert(pid) {
                    let _ = kill(Pid::from_raw(pid), Signal::SIGSTOP);
                    more = true;
                }
            }
            if !more || start.elapsed() > KILL_WAIT {
                break;
            }
            let table = list();
            if table.is_empty() {
                break;
            }
            alive = self.members(&table);
        }
        frozen.into_iter().collect()
    }

    /// Remembers the holders of the output pipes not yet seen; `true` when one of them runs.
    fn adopt_holders(&mut self, table: &[Proc]) -> bool {
        if self.outputs.is_empty() {
            return false;
        }
        let me = std::process::id() as i32;
        let holders = holders(&self.outputs);
        if holders.iter().any(|h| !table.iter().any(|p| p.pid == *h)) {
            // Started since the look: look again.
            return true;
        }
        let mut new = false;
        for p in table {
            if p.pid > 1
                && p.pid != me
                && !p.zombie
                && holders.contains(&p.pid)
                && self.seen.get(&p.pid) != Some(&p.start)
            {
                self.seen.insert(p.pid, p.start.clone());
                new = true;
            }
        }
        new
    }
}

/// A command that `bash` left running, as `/tasks` names it (V0.3.2-PART-B.md §3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The session whose call started it: a chat's, or a subagent's until [`adopt`].
    pub session: String,
    /// Given when it is first listed, from 1 in each chat, and never given again: 0 until then.
    pub number: u32,
    pub command: String,
    pub started: Instant,
}

struct Background {
    tree: Tree,
    /// `None`: not `bash`'s, so it is stopped at the end and listed nowhere.
    job: Option<Job>,
}

impl Background {
    /// Its job, when it is one of `chat` or of its subagents' sessions.
    fn job_of(&self, chat: &str, children: &[String]) -> Option<&Job> {
        (self.job.as_ref()).filter(|j| j.session == chat || children.contains(&j.session))
    }
}

/// The commands that run now, by their leader, and those left behind by a shell that ended.
static LIVE: Mutex<Vec<(i32, Outputs)>> = Mutex::new(Vec::new());
static BACKGROUND: Mutex<Vec<Background>> = Mutex::new(Vec::new());
/// The last number given to a job of each chat ([`jobs`]).
static NUMBERS: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());
/// Stops under way, so `hae` does not end before them.
static STOPPING: AtomicUsize = AtomicUsize::new(0);
/// [`stop_all`] ran: a command started after it is stopped at once.
static ENDING: AtomicBool = AtomicBool::new(false);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a process of this number runs (one of another account too).
pub fn alive(pid: u32) -> bool {
    i32::try_from(pid)
        .is_ok_and(|pid| pid > 0 && kill(Pid::from_raw(pid), None) != Err(nix::errno::Errno::ESRCH))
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
        lock(&LIVE).extend(pid.map(|p| (p, Outputs::new())));
        let mut running = Self(pid);
        if ENDING.load(Ordering::SeqCst) {
            let _ = running.stop();
        }
        running
    }

    /// Our end of one of the command's output pipes, by which the stop knows who still writes
    /// there.
    pub fn output(&mut self, end: Option<BorrowedFd<'_>>) {
        let Some(Ok(end)) = end.map(|fd| fd.try_clone_to_owned()) else {
            return;
        };
        if let Some(live) = lock(&LIVE).iter_mut().find(|(p, _)| Some(*p) == self.0) {
            live.1.push(end);
        }
    }

    /// The leader's tree, once: `None` when the stop at `hae`'s exit already has it.
    fn take(&mut self) -> Option<Tree> {
        let pid = self.0.take()?;
        let mut live = lock(&LIVE);
        let at = live.iter().position(|(p, _)| *p == pid)?;
        let (pid, outputs) = live.swap_remove(at);
        Some(Tree {
            outputs,
            ..Tree::new(pid)
        })
    }

    /// Stops the tree on a thread; the handle gives the pids that could not be stopped.
    pub fn stop(&mut self) -> Option<JoinHandle<Vec<i32>>> {
        stop_detached(self.take()?)
    }

    /// The call ended by itself and the leader is reaped: what it left behind, if anything.
    pub fn ended(&mut self) -> Option<Tree> {
        let mut tree = self.take()?;
        // ESRCH alone says the group is empty (a sandbox may refuse even signal 0).
        if killpg(Pid::from_raw(tree.group), None) == Err(nix::errno::Errno::ESRCH) {
            return None;
        }
        (!tree.members(&table()).is_empty()).then_some(tree)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Remembers what a command left running, to stop it when `hae` ends; `job` when `/tasks` names it.
pub fn keep(tree: Tree, job: Option<Job>) {
    let mut all = lock(&BACKGROUND);
    drop_ended(&mut all);
    all.push(Background { tree, job });
}

/// Forgets what has no process left, so its numbers are never signalled again.
fn drop_ended(all: &mut Vec<Background>) {
    let now = table();
    if !now.is_empty() {
        all.retain_mut(|b| !b.tree.members(&now).is_empty());
    }
}

/// The jobs of `chat`, and of the subagents `children` that work for it now, that still run.
pub fn jobs(chat: &str, children: &[String]) -> Vec<Job> {
    let mut all = lock(&BACKGROUND);
    if !all.iter().any(|b| b.job_of(chat, children).is_some()) {
        return Vec::new();
    }
    drop_ended(&mut all);
    let mut listed = Vec::new();
    for background in all.iter_mut() {
        if background.job_of(chat, children).is_none() {
            continue;
        }
        let Some(job) = background.job.as_mut() else {
            continue;
        };
        if job.number == 0 {
            let mut numbers = lock(&NUMBERS);
            let last = numbers.entry(chat.to_owned()).or_default();
            *last += 1;
            job.number = *last;
        }
        listed.push(job.clone());
    }
    listed
}

/// Stops job `number` of `chat`, listed before, when it still runs; with it, the pids that could
/// not be stopped (it stays listed then). Blocks as [`Tree::stop`] does.
pub fn stop_job(chat: &str, children: &[String], number: u32) -> Option<(Job, Vec<i32>)> {
    let Background { tree, job } = {
        let mut all = lock(&BACKGROUND);
        drop_ended(&mut all);
        let at = all.iter().position(|b| {
            b.job_of(chat, children)
                .is_some_and(|j| j.number == number && number > 0)
        })?;
        // Counted under the lock: `hae`'s exit finds the tree in the list or waits for this stop.
        STOPPING.fetch_add(1, Ordering::SeqCst);
        all.remove(at)
    };
    let again = Tree {
        seen: tree.seen.clone(),
        fresh: false,
        ..Tree::new(tree.group)
    };
    let left = tree.stop();
    if !left.is_empty() {
        let job = job.clone();
        lock(&BACKGROUND).push(Background { tree: again, job });
    }
    STOPPING.fetch_sub(1, Ordering::SeqCst);
    Some((job?, left))
}

/// A subagent ended: what it left running is `chat`'s from now on.
pub fn adopt(child: &str, chat: &str) {
    for job in (lock(&BACKGROUND).iter_mut()).filter_map(|b| b.job.as_mut()) {
        if job.session == child {
            job.session = chat.to_owned();
        }
    }
}

fn take_background() -> Vec<Tree> {
    let all = std::mem::take(&mut *lock(&BACKGROUND));
    all.into_iter().map(|b| b.tree).collect()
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
    stop_every(take_background());
}

/// At `hae`'s end: the commands that still run as well.
pub fn stop_all() {
    ENDING.store(true, Ordering::SeqCst);
    let mut trees = take_background();
    trees.extend((lock(&LIVE).drain(..)).map(|(pid, outputs)| Tree {
        outputs,
        ..Tree::new(pid)
    }));
    stop_every(trees);
}

/// How long the end of a terminal takes at most.
pub const TERMINAL_WITHIN: Duration = Duration::from_millis(1800);

/// Ends a terminal of the page as a closed terminal window does, then by force (TERMINAL-PANE.md
/// §11.4): SIGHUP, SIGTERM after [`GRACE`], SIGKILL after twice that. `shell` leads the terminal's
/// session and nobody has reaped it; `foreground` is the terminal's foreground group. Each process
/// is signalled by its pid: the two groups, and what the foreground program started that is still
/// in the session. A background job is the shell's to hang up, as in any terminal, so
/// `nohup job &` lives on, and so does what left the session. Returns the pids still there after
/// [`TERMINAL_WITHIN`]; blocks for at most that.
pub fn end_terminal(shell: i32, foreground: Option<i32>) -> Vec<i32> {
    STOPPING.fetch_add(1, Ordering::SeqCst);
    let start = Instant::now();
    let mut seen = BTreeMap::new();
    let mut told = BTreeMap::new();
    let left = loop {
        let past = start.elapsed();
        let signal = match past {
            p if p < GRACE => Signal::SIGHUP,
            p if p < GRACE * 2 => Signal::SIGTERM,
            _ => Signal::SIGKILL,
        };
        let table = table();
        if table.is_empty() {
            // No list of processes: the two groups are all there is to name.
            for group in [Some(shell), foreground].into_iter().flatten() {
                let _ = killpg(Pid::from_raw(group), Signal::SIGKILL);
            }
            break Vec::new();
        }
        let alive = in_terminal(&table, shell, foreground, &mut seen);
        if alive.is_empty() || past > TERMINAL_WITHIN {
            break alive;
        }
        for pid in alive {
            if signal == Signal::SIGKILL || told.insert(pid, signal) != Some(signal) {
                let _ = kill(Pid::from_raw(pid), signal);
                // A stopped process takes its signal only when it goes on.
                let _ = kill(Pid::from_raw(pid), Signal::SIGCONT);
            }
        }
        thread::sleep(Duration::from_millis(20));
    };
    STOPPING.fetch_sub(1, Ordering::SeqCst);
    left
}

/// The live processes [`end_terminal`] signals, remembered in `seen` with their start times.
fn in_terminal(
    table: &[Proc],
    shell: i32,
    foreground: Option<i32>,
    seen: &mut BTreeMap<i32, String>,
) -> Vec<i32> {
    let known = |p: &Proc| seen.get(&p.pid) == Some(&p.start);
    // macOS lists no session: the kernel is asked for the one process.
    let sid = |p: &Proc| match p.sid {
        0 => nix::unistd::getsid(Some(Pid::from_raw(p.pid))).map_or(0, Pid::as_raw),
        sid => sid,
    };
    let in_group = |p: &Proc| p.pgid == shell || Some(p.pgid) == foreground;
    // The first look needs the shell itself, our own child; later ones a process already seen.
    let me = std::process::id() as i32;
    let ours = if seen.is_empty() {
        table.iter().any(|p| p.pid == shell && p.ppid == me)
    } else {
        table.iter().any(known)
    };
    let mut found: BTreeMap<i32, &Proc> = (table.iter())
        .filter(|p| known(p) || (ours && (p.pid == shell || (in_group(p) && sid(p) == shell))))
        .map(|p| (p.pid, p))
        .collect();
    loop {
        let more: Vec<&Proc> = (table.iter())
            .filter(|p| !found.contains_key(&p.pid) && p.ppid != shell)
            .filter(|p| found.contains_key(&p.ppid) && sid(p) == shell)
            .collect();
        if more.is_empty() {
            break;
        }
        found.extend(more.into_iter().map(|p| (p.pid, p)));
    }
    found.retain(|pid, _| *pid > 1 && *pid != me);
    seen.extend(found.iter().map(|(pid, p)| (*pid, p.start.clone())));
    (found.values().filter(|p| !p.zombie))
        .map(|p| p.pid)
        .collect()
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
    fn a_terminals_end_leaves_background_jobs_and_strangers() {
        let me = std::process::id() as i32;
        let q = |pid, ppid, pgid, sid, start| Proc {
            sid,
            ..p(pid, ppid, pgid, start)
        };
        let table = [
            q(100, me, 100, 100, "a"),  // the shell
            q(101, 100, 100, 100, "b"), // its helper
            q(110, 100, 110, 100, "c"), // the foreground program
            q(111, 110, 111, 100, "d"), // its child, in a group of its own
            q(112, 110, 112, 112, "e"), // its child, in a session of its own
            q(120, 100, 120, 100, "f"), // a background job
            q(121, 120, 120, 100, "g"),
            q(130, 1, 110, 130, "h"), // a stranger
        ];
        let mut seen = BTreeMap::new();
        assert_eq!(
            in_terminal(&table, 100, Some(110), &mut seen),
            [100, 101, 110, 111]
        );
        // The shell went first; what was seen is still ours, a reused number is not.
        let later = [
            q(110, 1, 110, 100, "c"),
            q(111, 110, 111, 100, "z"),
            q(100, 1, 100, 100, "z"),
        ];
        assert_eq!(
            in_terminal(&later[..1], 100, Some(110), &mut seen.clone()),
            [110]
        );
        assert!(in_terminal(&later[2..], 100, Some(110), &mut seen).is_empty());
        // A shell that is not this process's child is never touched.
        let foreign = [q(100, 1, 100, 100, "a")];
        assert!(in_terminal(&foreign, 100, None, &mut BTreeMap::new()).is_empty());
    }

    #[test]
    fn with_no_list_only_a_fresh_trees_group_is_signalled() {
        use std::os::unix::process::CommandExt;
        let sleep = || {
            let mut c = std::process::Command::new("/bin/sleep");
            c.arg("60").process_group(0).spawn().unwrap()
        };
        let mut child = sleep();
        let pid = child.id() as i32;
        let mut remembered = Tree::new(pid);
        remembered.members(&[p(pid, 1, pid, "a")]);
        assert_eq!(remembered.stop_with(Vec::new), [pid]);
        thread::sleep(Duration::from_millis(100));
        assert_eq!(child.try_wait().unwrap(), None);
        assert!(Tree::new(pid).stop_with(Vec::new).is_empty());
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn only_the_other_end_of_our_pipe_at_1_or_2_holds_the_output() {
        let out = "p7\nf9\nd0xa\nn->0xb\np8\nf1\nd0xb\nn->0xa\np9\nf2\nd0xc\nn->0xd\n\
                   p10\nf3\nd0xb\n";
        assert_eq!(parse_holders(out, 7, &["9".to_owned()]), [8]);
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
