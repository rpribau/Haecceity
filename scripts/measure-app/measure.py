#!/usr/bin/env python3
"""What the desktop app costs: its start, memory, CPU and frames, against its budgets.

    cargo build --release -p hae -p hae-app --config 'profile.release.package.hae-app.debug-assertions=true'
    python3 -I scripts/measure-app/measure.py [folder of the two programs, target/release] [--runs 8] [--projects [N]]

The option gives `hae-app`, and nothing else, its test hooks: page.js drives the page with them. A window opens and
closes several times, without the focus. With --projects only the rows of several projects at once are measured, in one
window that is killed after 60 seconds whatever happens. `hae` runs in a HOME of its own and its model is a script here: no key, no
network. Leave the screen unlocked.

It judges only on a quiet machine: with a load average above 4, or a window nobody could see, it prints the numbers and
says NOT JUDGED. Exit code: 0 every budget is met, 1 one is not, 3 something was not judged. The budgets are for an
Apple-silicon Mac; on Linux there are none yet, so it only prints.
"""
import argparse, ctypes, gzip, json, os, platform, queue, re, shutil, signal, socket, statistics, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
MAC = sys.platform == "darwin"
MAX_LOAD = 4
STREAM = 30_000  # characters of the streamed answer
WINDOW = 4  # seconds of each sample while it streams
# What has a budget: its limit and unit.
BUDGETS = {
    "start to first paint": (350, "ms"),
    "start to a usable editor": (600, "ms"),
    "start, and a chat of 1,800 messages opened": (900, "ms"),
    "memory at rest, one window": (130, "MB"),
    "memory with that long chat": (400, "MB"),
    "CPU at rest": (0.2, "% of a core"),
    "streaming: CPU of the page's process, worst 4 s": (25, "% of a core"),
    "streaming: CPU of all processes, worst 4 s": (40, "% of a core"),
    "streaming: longest frame": (50, "ms"),
    "streaming: memory, highest": (500, "MB"),
    "added to the download": (2, "MB"),
}
# How many projects are awake at once.
PROJECTS = int(re.search(r"PROJECTS_AT_ONCE: usize = (\d+)", (HERE.parent.parent / "crates/hae-config/src/places.rs").read_text())[1])
# SIDEBAR.md §2.5: the window and its engine, which stands for the home's, and an engine a project beside them.
PROJECT_BUDGETS = {
    "memory at rest, every project awake": (200, "MB"),
    "CPU at rest, every project awake": (0.2, "% of a core"),
    "the first list of 500 chats": (300, "ms"),
    "a list after it": (20, "ms"),
}
UNIT = (
    "The **parser** reads `src/lib.rs` and returns a value.\n\n- first point with some words\n- second point\n\n"
    '```rust\nfn main() {\n    let x = parse("a", 1);\n    println!("{x:?}");\n}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n'
)


def judge(value, limit, load, seen=True):
    """The verdict on one number. A loaded machine, or a window that was not shown, says nothing about the app."""
    if load > MAX_LOAD:
        return f"NOT JUDGED: load {load:.0f}"
    if not seen:
        return "NOT JUDGED: the window was not visible"
    return "met" if value <= limit else "OVER"


class Model(BaseHTTPRequestHandler):
    """The same long answer to every prompt, 16 characters every 10 ms."""

    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_error(404)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length", 0)))
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        text = (UNIT * (STREAM // len(UNIT) + 1))[:STREAM]
        try:
            for at in range(0, len(text), 16):
                self.piece({"content": text[at : at + 16]})
                time.sleep(0.01)
            self.piece({}, "stop")
            self.wfile.write(b"data: [DONE]\n\n")
        except OSError:
            pass  # the window was closed first

    def piece(self, delta, finish=None):
        data = {"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
        self.wfile.write(f"data: {json.dumps(data)}\n\n".encode())
        self.wfile.flush()


def long_chat(sessions, project, turns=300, name="long"):
    """A made-up chat as `hae` stores it: six messages a turn."""
    messages = []
    for t in range(turns):
        calls = [{"id": f"c{t}_{i}", "name": "read", "arguments": json.dumps({"path": f"src/file{i}.rs"})} for i in range(3)]
        messages.append({"role": "user", "content": f"Turn {t}: what does `parse` return for an empty string?"})
        messages.append({"role": "assistant", "content": "I will read the files first.", "reasoning": "The person asks about the parser. " * 20, "tool_calls": calls})
        body = "\n".join(f'{n}: let value_{n} = parse("input {n}", {n}); // a line of code' for n in range(1, 61))
        for call in calls:
            messages.append({"role": "tool", "tool_call_id": call["id"], "content": f"<path>{project}/src/x.rs</path>\n<content>\n{body}\n</content>", "metadata": {"title": "src/x.rs"}})
        messages.append({"role": "assistant", "content": UNIT * 4})
    now, usage = int(time.time()), {"prompt_tokens": 1, "completion_tokens": 1, "reasoning_tokens": 0, "total_tokens": 2}
    chat = {"format_version": 2, "id": name, "title": "A long chat", "agent": "build", "provider": "nvidia", "model": "nvidia/nemotron-3-ultra-550b-a55b",
            "thinking": False, "project": str(project), "messages": messages, "summary_index": None, "todos": [],
            "last_usage": usage, "total_usage": usage, "created_at": now, "updated_at": now}
    sessions.mkdir(parents=True, exist_ok=True)
    (sessions / f"{name}.json").write_text(json.dumps(chat))


# ---- what processes cost: (memory in bytes, CPU seconds, wake-ups, start) of a pid, or None ----


class Usage(ctypes.Structure):
    """macOS `rusage_info_v4`: proc_pid_rusage answers for one's own processes without sudo."""

    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [(name, ctypes.c_uint64) for name in (
        "user system pkg_idle interrupt pageins wired resident footprint start exit cuser csystem cpkg cintr cpageins celapsed "
        "diskr diskw q0 q1 q2 q3 q4 q5 q6 billed serviced lwrites peak instr cycles benergy senergy ipeak runnable").split()]


class Timebase(ctypes.Structure):
    _fields_ = [("n", ctypes.c_uint32), ("d", ctypes.c_uint32)]


if MAC:
    LIB = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
    TICK = Timebase()
    LIB.mach_timebase_info(ctypes.byref(TICK))

    def usage(pid):
        u = Usage()
        if LIB.proc_pid_rusage(pid, 4, ctypes.byref(u)):
            return None
        # What Activity Monitor calls memory.
        return u.footprint, (u.user + u.system) * TICK.n / TICK.d / 1e9, u.pkg_idle + u.interrupt, u.start

else:

    def usage(pid):
        try:
            at = Path(f"/proc/{pid}")
            fields = (at / "stat").read_text().rsplit(")", 1)[1].split()
            words = dict(line.split(":", 1) for line in (at / "status").read_text().splitlines())
            # A page shared by three processes counts a third in each.
            pss = next(l for l in (at / "smaps_rollup").read_text().splitlines() if l.startswith("Pss:"))
        except (OSError, StopIteration):
            return None
        cpu = (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
        return int(pss.split()[1]) * 1024, cpu, int(words["voluntary_ctxt_switches"]), int(fields[19])


def processes(window):
    """The window, all it started, and on macOS WebKit's helpers, which launchd starts for it: {pid: name}."""
    out = subprocess.run(["ps", "-axo", "pid=,ppid=,comm="], capture_output=True, text=True, check=True).stdout
    rows = [(int(pid), int(parent), name) for pid, parent, name in (line.split(None, 2) for line in out.splitlines())]
    found = {window}
    while more := {pid for pid, parent, _ in rows if parent in found and pid not in found}:
        found |= more
    if MAC:
        owner, first = LIB.responsibility_get_pid_responsible_for_pid, usage(window)[3]
        for pid, _, name in rows:
            if "com.apple.WebKit" in name and owner(pid) in (window, owner(window)):
                cost = usage(pid)
                if cost and cost[3] >= first:
                    found.add(pid)
    names = {pid: name.rsplit("/", 1)[-1] for pid, _, name in rows if pid in found}
    helpers = [name for name in names.values() if "WebKit" in name]
    if len(helpers) > 3:
        sys.exit(f"measure-app: {len(helpers)} WebKit processes, 3 expected: another program opened a page. Run it again alone.")
    return names


def sample(names, seconds):
    """Memory now (MB), CPU (% of one core) and wake-ups a second: {name: (MB, %, wake-ups)}; "all" is the sum."""
    before, start = {pid: usage(pid) for pid in names}, time.monotonic()
    time.sleep(seconds)
    after, took = {pid: usage(pid) for pid in names}, time.monotonic() - start
    out = {}
    for pid, name in names.items():
        a, b = before[pid], after[pid]
        if a and b:
            out[f"{name} {pid}"] = (b[0] / 1e6, (b[1] - a[1]) / took * 100, (b[2] - a[2]) / took)
        else:
            print(f"  not counted: {name} {pid} ended or cannot be read")
    out["all"] = tuple(map(sum, zip(*out.values())))
    return out


def show(title, costs):
    print(f"  {title}")
    for name, (memory, cpu, wakes) in costs.items():
        print(f"    {memory:7.1f} MB  {cpu:6.2f} %  {wakes:7.1f} wake-ups/s  {name}")


class App:
    """One start of the app as from its icon, on a chat with no folder, with `steps` run in its page."""

    def __init__(self, bin_dir, url, steps, chat=False):
        self.folder = tempfile.TemporaryDirectory(prefix="hae-measure-", ignore_cleanup_errors=True)
        root = Path(self.folder.name).resolve()
        data = root / "data/hae"
        (data / "web").mkdir(parents=True)
        (data / "web/notice-shown").touch()
        if chat:
            long_chat(data / "sessions", data / "no-project")
        config = {"learn": {"ledger": False}, "knowledge": {"model": {"mode": "off"}},
                  "provider": {"base_url": url, "api_key": "test-key", "requests_per_minute": 0, "max_retries": 0}}
        # The screen's own variables, and nothing else of the person's.
        kept = ("TMPDIR", "DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "NO_AT_BRIDGE", "LIBGL_ALWAYS_SOFTWARE")
        env = {name: os.environ[name] for name in kept if name in os.environ} | {
            "PATH": "/usr/bin:/bin", "HOME": str(root), "SHELL": "/bin/sh", "HAE_NO_REAL_CLAUDE": "1",
            **{f"XDG_{kind.upper()}_HOME": str(root / kind) for kind in ("config", "data", "state", "cache")},
            "HAE_CONFIG_CONTENT": json.dumps(config), "HAE_APP_MEASURE": "1",
            "HAE_TEST_PAGE_SCRIPT": f"{(HERE / 'page.js').read_text()}\ndrive.run(async () => {{ {steps} }});",
        }
        self.root, self.env = root, env
        self.load, self.said = os.getloadavg()[0], queue.Queue()
        self.at = time.time() * 1000
        self.process = subprocess.Popen([bin_dir / "hae-app"], cwd=root, env=env, stdin=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
        # The window leaves the person's screen whatever happens to this program.
        kill = "import os, sys, time; time.sleep(90); os.kill(int(sys.argv[1]), 9)"
        self.watchdog = subprocess.Popen([sys.executable, "-I", "-c", kill, str(self.process.pid)])
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.process.stderr:
            if line.startswith("hae-app: painted "):
                said = json.loads(line.split(" ", 2)[2])
                self.said.put(said if isinstance(said, dict) else {"k": "paint", "at": said})
            elif not line.startswith("hae-app: window "):
                print("   ", line.rstrip())

    def until(self, *kinds):
        """The reports of these kinds, in any order."""
        got = {}
        while len(got) < len(kinds):
            try:
                said = self.said.get(timeout=90)
            except queue.Empty:
                sys.exit(f"measure-app: no {set(kinds) - set(got)} in 90 s. Was hae-app built with its test hooks (see the top of this file)?")
            if said["k"] == "failed":
                sys.exit(f"measure-app: the page stopped at: {said}")
            if said["k"] in kinds:
                got[said["k"]] = said
        return got

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.load = max(self.load, os.getloadavg()[0])
        self.process.kill()  # the engine sees its channel close, saves and ends
        self.process.wait()
        self.watchdog.kill()
        self.watchdog.wait()
        time.sleep(0.5)
        self.folder.cleanup()


START = "await drive.start();"
OPEN = START + """
  const from = drive.now();
  await drive.open('A long chat');
  await drive.until('the long chat', () => drive.one('article.turn') && drive.transcript().includes('Turn 299'));
  requestAnimationFrame(() => drive.say({ k: 'opened', ms: drive.now() - from }));
"""
STREAMS = START + """
  await drive.send('go');
  await drive.until('the first words', () => drive.transcript().includes('parser'));
  drive.say({ k: 'streaming' });
  const gaps = [];
  let last = 0, on = true;
  const tick = (t) => { if (last) gaps.push(t - last); last = t; if (on) requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  await drive.until('the end of the answer', () => !drive.working(), 250);  // seldom: looking costs too
  on = false;
  gaps.sort((a, b) => a - b);
  drive.say({ k: 'streamed', frames: gaps.length, median: gaps[gaps.length >> 1], longest: gaps.at(-1) ?? 1e9,
    over50: gaps.filter((g) => g > 50).length, chars: drive.transcript().length });
"""


def stream(bin_dir, url, keep):
    with App(bin_dir, url, STREAMS) as app:
        got = app.until("ready", "streaming")
        seen = got["ready"]["seen"].startswith("visible")
        names, samples = processes(app.process.pid), []
        while True:
            costs = sample(names, WINDOW)
            if not app.said.empty():  # it ended during this one
                break
            samples.append(costs)
            if len(samples) * WINDOW > 120:
                sys.exit("measure-app: the answer does not end")
        end = app.until("streamed")["streamed"]
    if not samples:
        sys.exit("measure-app: the answer ended before one sample")
    show(f"the last whole {WINDOW} s of a streamed answer", samples[-1])
    print(f"  streamed: {end}, load {app.load:.1f}")
    page = lambda costs: max((cost[1] for name, cost in costs.items() if "WebContent" in name or "WebKitWebPro" in name), default=0)
    keep("streaming: CPU of the page's process, worst 4 s", max(map(page, samples)), app, seen)
    keep("streaming: CPU of all processes, worst 4 s", max(costs["all"][1] for costs in samples), app, seen)
    keep("streaming: longest frame", end["longest"], app, seen)
    keep("streaming: memory, highest", max(costs["all"][0] for costs in samples), app, seen)


class Engine:
    """One engine as a parent has it (SIDEBAR.md §2.3): numbered lines on a socket pair, one page, number 1."""

    def __init__(self, bin_dir, version, folder, env, kind="--sleeps"):
        (folder / ".git").mkdir(parents=True, exist_ok=True)
        ours, theirs = socket.socketpair()
        ours.settimeout(30)
        env = {name: value for name, value in env.items() if not name.startswith(("HAE_APP_", "HAE_TEST_"))}
        self.process = subprocess.Popen([bin_dir / "hae", "serve", "--app", "--parent", version, kind], cwd=folder, env=env, stdin=theirs, stdout=theirs)
        theirs.close()
        self.socket, self.lines, self.asked = ours, ours.makefile("r", encoding="utf-8"), 0
        self.call("initialize", {"wire": 1, "client": {"name": "measure", "version": "0"}, "capabilities": {"interactive": True, "trust_screen": True}})

    def call(self, method, params):
        self.asked += 1
        self.socket.sendall(f"1\t{json.dumps({'jsonrpc': '2.0', 'id': self.asked, 'method': method, 'params': params})}\n".encode())
        for line in self.lines:
            who, said = line.split("\t", 1)
            said = json.loads(said) if who == "1" else {}
            if said.get("id") == self.asked:
                if "error" in said:
                    sys.exit(f"measure-app: {method}: {said['error']}")
                return said["result"]
        sys.exit(f"measure-app: the engine ended at {method}")

    def close(self):
        self.lines.close()
        self.socket.close()  # it saves and ends
        try:
            self.process.wait(10)
        except subprocess.TimeoutExpired:
            self.process.kill()


def lists(bin_dir, version, root, env):
    """Milliseconds of the first `places/list` over 500 chats of six messages, and of the one after it."""
    for n in range(500):
        long_chat(root / "data/hae/sessions", root / f"project{n % 12}", turns=1, name=f"chat{n}")
    home = Engine(bin_dir, version, root / "project0", env, kind="--no-project")
    times = []
    try:
        for _ in range(2):
            start = time.monotonic()
            home.call("places/list", {})
            times.append((time.monotonic() - start) * 1000)
    finally:
        home.close()
    return times


def projects(bin_dir, url, count, keep):
    """So many projects awake, each with an empty chat, and then a long chat in two of them."""
    engines = []
    with App(bin_dir, url, START) as app:
        kill = "import os, sys, time; time.sleep(60); os.kill(int(sys.argv[1]), 9)"
        watchdog = subprocess.Popen([sys.executable, "-I", "-c", kill, str(app.process.pid)])
        try:
            seen = app.until("ready")["ready"]["seen"]
            version = subprocess.run([bin_dir / "hae", "--version"], capture_output=True, text=True, check=True, env=app.env).stdout.split()[1]
            for n in range(count):
                folder = app.root / f"project{n}"
                engines.append(Engine(bin_dir, version, folder, app.env))
                engines[-1].call("session/open", {})
            names = lambda: processes(app.process.pid) | {e.process.pid: f"hae of project {n}" for n, e in enumerate(engines)}
            time.sleep(5)
            rest = sample(names(), 10)
            for n, engine in enumerate(engines[:2]):
                long_chat(app.root / "data/hae/sessions", app.root / f"project{n}", name=f"long{n}")
                engine.call("session/open", {"resume": f"long{n}"})
            time.sleep(3)
            long = sample(names(), 1)
            first, again = lists(bin_dir, version, app.root, app.env)
        finally:
            for engine in engines:
                engine.close()
            watchdog.kill()
            watchdog.wait()
    print(f"  the window: {seen}, load {app.load:.1f}")
    show(f"{count} projects at rest", rest)
    show("and a long chat in two of them", long)
    keep("memory at rest, every project awake", rest["all"][0], app, seen.startswith("visible"))
    keep("CPU at rest, every project awake", rest["all"][1], app, seen.startswith("visible"))
    # Between two programs: no window is drawn for it.
    keep("the first list of 500 chats", first, app, True)
    keep("a list after it", again, app, True)


def measure(bin_dir, runs, only_projects=None):
    server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}"
    results = {}

    def keep(name, value, app, seen):
        results[name] = (value, app.load, seen)

    with tempfile.TemporaryDirectory(prefix="hae-measure-") as home:  # a HOME of its own, never the person's
        for program in ("hae", "hae-app"):  # the system looks at a new program at its first start, for seconds
            subprocess.run([bin_dir / program, "--version"], stdout=subprocess.DEVNULL, check=True,
                           env={"HOME": home, "HAE_NO_REAL_CLAUDE": "1"})
    projects(bin_dir, url, only_projects or PROJECTS, keep)
    if only_projects:
        return results

    paints, readies, load, visible = [], [], 0, True
    for run in range(runs):
        with App(bin_dir, url, START) as app:
            got = app.until("paint", "ready")
            paints.append(got["paint"]["at"] - app.at)
            readies.append(got["ready"]["at"] - app.at)
            seen = got["ready"]["seen"]
            visible &= seen.startswith("visible")
            if run == runs - 1:
                time.sleep(5)
                rest = sample(processes(app.process.pid), 10)
        load = max(load, app.load)
        print(f"  start {run + 1}: painted {paints[-1]:.0f} ms, usable {readies[-1]:.0f} ms, load {app.load:.1f}, {seen}")
    app.load = load
    keep("start to first paint", statistics.median(paints), app, visible)
    keep("start to a usable editor", statistics.median(readies), app, visible)
    show("at rest", rest)
    keep("memory at rest, one window", rest["all"][0], app, visible)
    keep("CPU at rest", rest["all"][1], app, visible)

    opened, load = [], 0
    for _ in range(max(1, runs // 2)):
        with App(bin_dir, url, OPEN, chat=True) as app:
            got = app.until("ready", "opened")
            seen = got["ready"]["seen"].startswith("visible")
            opened.append(got["ready"]["at"] - app.at + got["opened"]["ms"])
            print(f"  long chat: {opened[-1]:.0f} ms, of them {got['opened']['ms']:.0f} from the click, load {app.load:.1f}")
            time.sleep(4)
            long = sample(processes(app.process.pid), 1)
        load = max(load, app.load)
    app.load = load
    show("with the long chat", long)
    keep("start, and a chat of 1,800 messages opened", statistics.median(opened), app, seen)
    keep("memory with that long chat", long["all"][0], app, seen)

    if seen:
        stream(bin_dir, url, keep)
    else:
        # WebKit draws no frame there and gives the page's process the lowest priority: the answer may take minutes.
        print("  streaming: not measured, the window was not visible (is the screen locked?)")
        for name in BUDGETS:
            if name.startswith("streaming"):
                keep(name, None, app, False)

    with tempfile.TemporaryDirectory() as folder:
        shipped = shutil.copy(bin_dir / "hae-app", folder)
        subprocess.run(["strip", shipped], check=True, stderr=subprocess.DEVNULL)
        added = [shipped] + [HERE.parent.parent / "packaging" / name for name in
                             (("macos/Haecceity.icns", "macos/Info.plist") if MAC else ("linux/haecceity.png", "linux/haecceity.desktop"))]
        sizes = {Path(path).name: len(gzip.compress(Path(path).read_bytes(), 9)) / 1e6 for path in added}
    print("  compressed:", ", ".join(f"{name} {size:.2f} MB" for name, size in sizes.items()))
    results["added to the download"] = (sum(sizes.values()), 0, True)  # a size does not depend on the load
    return results


def self_test():
    assert judge(349, 350, 4) == "met" and judge(351, 350, 4) == "OVER"
    assert judge(1, 350, 4.1).startswith("NOT JUDGED") and judge(1, 350, 1, seen=False).startswith("NOT JUDGED")
    names = processes(os.getpid())
    assert os.getpid() in names, names
    stop = time.monotonic() + 0.4
    threading.Thread(target=lambda: [None for _ in iter(lambda: time.monotonic() < stop, False)]).start()
    memory, cpu, _ = sample({os.getpid(): "me"}, 0.3)["all"]
    assert memory > 1 and cpu > 5, (memory, cpu)
    print("measure-app: self-test ok")


def main():
    parser = argparse.ArgumentParser(description="What the desktop app costs, against its budgets.")
    parser.add_argument("programs", nargs="?", type=Path, default=HERE.parent.parent / "target/release")
    parser.add_argument("--runs", type=int, default=8)
    parser.add_argument("--projects", type=int, nargs="?", const=PROJECTS, metavar="N", help="only the rows of several projects at once")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    sys.stdout.reconfigure(line_buffering=True)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))  # stopped, it still closes its window
    print(f"{platform.platform()}, {os.cpu_count()} cores, load {os.getloadavg()[0]:.1f}")
    results = measure(args.programs.resolve(), max(1, args.runs), args.projects)
    print(f"\n{'':50} {'measured':>10} {'budget':>8}")
    verdicts = []
    for name, (limit, unit) in (PROJECT_BUDGETS if args.projects else BUDGETS | PROJECT_BUDGETS).items():
        value, load, seen = results[name]
        verdicts.append(judge(value, limit, load, seen) if MAC else "no budget on Linux yet")
        shown = "-" if value is None else f"{value:.2f}"
        print(f"{name:50} {shown:>10} {limit if MAC else '-':>8} {unit:12} {verdicts[-1]}")
    if "OVER" in verdicts:
        sys.exit(1)
    if any(verdict.startswith("NOT") for verdict in verdicts):
        sys.exit(3)


if __name__ == "__main__":
    main()
