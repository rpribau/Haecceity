// A pretend terminal host for the mock wire (TM4, TERMINAL-PANE.md §10): it answers `terminal/*` as
// crates/hae-serve/src/term does (one page shows a terminal at a time, a replay, the refusals with their reason) and
// echoes what is typed. Nothing is run. Pure: vitest drives it too.
import type { TerminalExit, TerminalInfo, TerminalRow } from "../src/gen";

export const PROMPT = "~/work/tamarind $ ";

export interface TerminalFixture {
  /** Open before the page came: what each one printed. */
  open?: (Partial<TerminalRow> & { text?: string; cut?: boolean })[];
  /** The project's git settings that start a program: `terminal/open` asks for the folder first. */
  gitNames?: string[];
  /** The shell does not start, and why. */
  failed?: string;
}

export const INFO: TerminalInfo = { scope: "host", max: 8, max_write_bytes: 65_536, window_bytes: 1_048_576, keep_secs: 900, folder: "~/work/tamarind" };

interface Term {
  row: TerminalRow;
  text: string;
  cut: boolean;
  line: string;
  shown: { conn: string; notify: Notify } | null;
}
type Notify = (method: string, params: unknown) => void;
type Answer = { result: unknown } | { error: [number, string, unknown] };

const encode = (text: string) => Buffer.from(text, "utf8").toString("base64");

export function createTerminalHost(o: TerminalFixture) {
  const all = new Map<string, Term>();
  /** Every call, in order; `written` is what was typed. */
  const calls: { method: string; params: Record<string, unknown> }[] = [];
  let made = 0;
  let written = "";
  const make = (over: Partial<TerminalRow> = {}, text = PROMPT, cut = false): Term => {
    const names = [...all.values()].map((t) => t.row.name);
    let n = 1;
    while (names.includes(`Terminal ${n}`)) n++;
    const row: TerminalRow = { id: `t${++made}`, name: `Terminal ${n}`, shell: "zsh", cols: 80, rows: 24, created_ms: made, ...over };
    const t: Term = { row, text, cut, line: "", shown: null };
    all.set(row.id, t);
    return t;
  };
  for (const { text, cut, ...row } of o.open ?? []) make(row, text, cut);

  const output = (id: string, text: string) => {
    const t = all.get(id)!;
    t.text += text;
    t.shown?.notify("terminal/output", { id, data: encode(text) });
  };
  const exit = (id: string, how: TerminalExit) => {
    const t = all.get(id)!;
    t.row.exit = how;
    t.shown?.notify("terminal/exit", { id, exit: how });
  };
  /** One key after another, as a line editor would. */
  const type = (t: Term, data: string) => {
    written += data;
    for (const c of data) {
      if (c === "\r") {
        const line = t.line.trim();
        t.line = "";
        if (line.startsWith("exit")) return exit(t.row.id, { reason: "exited", code: Number(line.slice(5)) || 0 });
        output(t.row.id, `\r\n${line.startsWith("echo ") ? `${line.slice(5)}\r\n` : ""}${PROMPT}`);
      } else if (c >= " ") {
        t.line += c;
        output(t.row.id, c);
      }
    }
  };
  const refuse = (reason: string, message = reason, more = {}): Answer => ({ error: [-32009, message, { reason, ...more }] });

  function call(method: string, p: Record<string, unknown>, conn: string, notify: Notify): Answer {
    calls.push({ method, params: p });
    const show = (t: Term) => {
      if (t.shown && t.shown.conn !== conn) t.shown.notify("terminal/detached", { id: t.row.id });
      t.shown = { conn, notify };
    };
    const rowFor = (t: Term): TerminalRow => ({ ...t.row, elsewhere: !!t.shown && t.shown.conn !== conn });
    if (method === "terminal/list") return { result: { terminals: [...all.values()].map(rowFor) } };
    if (method === "terminal/open") {
      if (o.gitNames && !p.folder) return refuse("ask_folder", "the project's git settings start a program", { names: o.gitNames });
      if (all.size >= INFO.max) return refuse("limit", "8 terminals are open");
      if (o.failed) return refuse("not_started", o.failed);
      const t = make({ cols: p.cols as number, rows: p.rows as number }, "");
      show(t);
      // After the answer, as the host does.
      setTimeout(() => output(t.row.id, p.folder === "home" ? "~ $ " : PROMPT));
      return { result: { terminal: rowFor(t) } };
    }
    const t = all.get(String(p.id));
    if (method === "terminal/close") {
      if (t) {
        all.delete(t.row.id);
        setTimeout(() => t.shown?.notify("terminal/exit", { id: t.row.id, exit: { reason: "closed" } }));
      }
      return { result: {} };
    }
    if (!t) return refuse("gone", "no such terminal");
    switch (method) {
      case "terminal/attach":
        show(t);
        return { result: { terminal: rowFor(t), replay: encode(t.text), cut: t.cut } };
      case "terminal/write":
        if (t.shown?.conn !== conn || t.row.exit) return refuse("gone");
        setTimeout(() => type(t, String(p.data)));
        return { result: {} };
      case "terminal/resize":
        Object.assign(t.row, { cols: p.cols, rows: p.rows });
        return { result: {} };
      case "terminal/ack":
        return { result: {} };
      case "terminal/rename":
        t.row.name = String(p.name).slice(0, 40);
        return { result: { terminal: rowFor(t) } };
      default:
        return { error: [-32601, "unknown method", null] };
    }
  }

  return {
    all,
    calls,
    written: () => written,
    output,
    exit,
    call,
    /** The connection ended: no page shows its terminals. */
    left(conn: string) {
      for (const t of all.values()) if (t.shown?.conn === conn) t.shown = null;
    },
    /** Another page of this browser takes it. */
    take(id: string) {
      const t = all.get(id)!;
      t.shown?.notify("terminal/detached", { id });
      t.shown = { conn: "another", notify: () => {} };
    },
  };
}
