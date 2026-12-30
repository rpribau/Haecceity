// A pretend engine for going back in a chat (REWIND.md §7, §9): `/rewind`, `/undo`, `/redo`, `/retry` and `/branch` over
// the mock wire's own history, in the engine's reply shapes and fixed sentences (hae-core/src/commands/rewind.rs). What
// the files are is the test's to say (`plan`). Invented data only.
import type { Attached, CommandInfo, FileLeft, LeftWhy, Message, RewindList, RewindPlan, RewindTurn, RewindWhat, WentBack } from "../src/gen";

export interface RewindFixture {
  /** What going back to before turn `n` finds, over a plan with nothing in it. */
  plan?: (n: number) => Partial<RewindPlan>;
  /** What a row of the list says, over `edits: 0` and the rest. */
  turn?: (n: number) => Partial<RewindTurn>;
  first?: boolean;
  /** The engine refuses this line (`rewind 2 --is …`) with these words. */
  refuse?: (line: string) => string | null | undefined;
  /** A going-back to before this turn stopped half-way: `/rewind <n>` finishes it. */
  half?: number;
  /** `/retry` asks first. */
  asks?: boolean;
}

export const REFUSED = {
  runs: "A turn is running. Stop it first (Esc), then go back.",
  list: "The chat changed since this list was made. Look again.",
  plan: "The files changed since they were shown. Look again.",
  twenty: "You went back 20 times without sending a message. Send one, or /redo.",
  over: "Nothing to bring back: you sent a message after going back.",
  none: "Nothing to bring back.",
  half: "Going back stopped half-way last time. Choose /redo or /rewind 2 before you send a message.\n3 of 5 files were put back.",
  elsewhere: "This chat was taken back in another window. What this window did since then is not saved. /resume opens the chat as it is now.",
};

type Slot = { sessionId: string; title: string | null; history: Message[]; busy: boolean };
export interface Answer {
  data?: unknown;
  refused?: string;
  text?: string;
  /** The chat the slot shows before the reply. */
  load?: { messages: Message[]; went_back: WentBack };
  /** `/retry`: this message runs after the reply. */
  start?: string;
  /** `/branch`: this chat loads after the reply. */
  open?: { id: string; title: string; history: Message[] };
}

const typedOf = (m: Extract<Message, { role: "user" }>) => m.typed ?? m.content;
const isTurn = (m: Message): m is Extract<Message, { role: "user" }> => m.role === "user" && !m.steer && !m.content.startsWith("<system-reminder>");
/** Eight hex of the turn and of everything after it: a new message makes every row old. */
const checkOf = (n: number, history: Message[]) => {
  let h = 2166136261;
  for (const c of `${n}/${history.length}/${JSON.stringify(history.at(-1))}`) h = Math.imul(h ^ c.codePointAt(0)!, 16777619) >>> 0;
  return h.toString(16).padStart(8, "0");
};
export const FORCE = "f".repeat(64);

export function rewindHost(f: RewindFixture) {
  let kept: { cut: Message[]; whole: Message[]; went: WentBack } | null = null;
  let copies = 0;

  const turnsOf = (history: Message[]): RewindTurn[] =>
    history
      .flatMap((m, message) => (isTurn(m) ? [{ m, message }] : []))
      .map(({ m, message }, i) => {
        const line = [...(typedOf(m).split("\n")[0] ?? "")];
        const prompt = line.length > 120 ? `${line.slice(0, 120).join("")}…` : line.join("");
        return { n: i + 1, message, is: checkOf(i + 1, history), prompt, at: 1_798_500_000 + i * 600, edits: 0, commands: 0, outside: 0, kept: true, ...f.turn?.(i + 1) };
      })
      .reverse();
  const planOf = (history: Message[], n: number): RewindPlan => {
    const turns = turnsOf(history);
    return {
      turn: turns.find((t) => t.n === n)!, turns: turns.length - n + 1, back: [], changed: [], left: [], more: [0, 0, 0],
      by_commands: { paths: [], count: 0, cut: false, watched: true }, commands: [], commands_count: 0, commits: [], outside: [], children: 0, running: false, lost_attachments: 0,
      force: "", ...f.plan?.(n),
    };
  };
  const went = (history: Message[], n: number, what: RewindWhat, force: boolean): Answer => {
    const plan = planOf(history, n);
    const at = plan.turn.message;
    const m = history[at] as Extract<Message, { role: "user" }>;
    const files = what !== "chat";
    const left: FileLeft[] = files ? [...(force ? [] : plan.changed.map(({ path }) => ({ path, why: "changed" as LeftWhy }))), ...plan.left] : [];
    const messages = what === "files" ? history : history.slice(0, at);
    const back = files ? plan.back.length + plan.more[0] + (force ? plan.changed.length : 0) : 0;
    const w: WentBack = { turn: n, what, turns: plan.turns, back, ...(left.length && { left }), redo: true, ...(what === "files" ? {} : { editor: { text: typedOf(m), attachments: (m.attachments ?? []) as Attached[] } }) };
    kept = { cut: messages, whole: history, went: w };
    return { data: { went_back: w }, load: { messages, went_back: w }, text: f.first ? "Gone back.\nAfter this, Haecceity 0.3.1 and older cannot open this chat." : "Gone back." };
  };

  /** Null: not one of its commands. */
  return function answer(slot: Slot, name: string, args: string): Answer | null {
    if (!["rewind", "undo", "redo", "retry", "branch"].includes(name)) return null;
    const refused = (slot.busy ? REFUSED.runs : null) ?? f.refuse?.(`${name}${args ? ` ${args}` : ""}`);
    if (refused) return { refused };
    const { history } = slot;
    const turns = turnsOf(history);
    if (name === "branch") {
      const n = Number(/^--at (\d+)$/.exec(args)?.[1]);
      const end = turns.find((t) => t.n === n + 1)?.message ?? history.length;
      const open = { id: `ses_copy${++copies}`, title: `${slot.title ?? "Chat"} (copy)`, history: history.slice(0, end) };
      return { data: { from: slot.sessionId, id: open.id, title: open.title, at: n }, open };
    }
    if (name === "redo") {
      if (!kept || kept.cut !== history) return { refused: kept ? REFUSED.over : REFUSED.none };
      const { whole, went: w } = kept;
      kept = null;
      const { editor: _, left: __, ...rest } = w;
      const back: WentBack = { ...rest, redone: true, redo: false, turns: w.what === "files" ? 0 : w.turns };
      return { data: { went_back: back }, load: { messages: whole, went_back: back } };
    }
    if (name === "undo") return turns.length ? went(history, turns[0]!.n, "all", false) : { refused: REFUSED.none };
    if (name === "retry") {
      const { n, message } = turns[0]!;
      const plan = planOf(history, n);
      if (f.asks && args !== "--yes") return { data: { ask: { commands: plan.commands, outside: plan.outside } } };
      const w: WentBack = { turn: n, what: "all", turns: 1, back: plan.back.length, redo: false, again: true };
      return { data: { went_back: w }, load: { messages: history.slice(0, message + 1), went_back: w }, start: typedOf(history[message] as Extract<Message, { role: "user" }>) };
    }
    if (!args) return { data: { turns, redo: null, interrupted: null, ...(f.first && { first: true }), store_bytes: 0 } satisfies RewindList };
    const [, n, is, what, force] = /^(\d+)(?: --is (\S+))?(?: --(chat|files))?(?: --force (\S+))?$/.exec(args) ?? [];
    const turn = turns.find((t) => t.n === Number(n));
    if (!turn) return { refused: "This chat has no such turn." };
    if (!is && f.half === turn.n) {
      f.half = undefined;
      return went(history, turn.n, "all", false);
    }
    if (!is) return { data: planOf(history, turn.n) };
    if (is !== turn.is) return { refused: REFUSED.list };
    if (force && force !== planOf(history, turn.n).force) return { refused: REFUSED.plan };
    return went(history, turn.n, (what as RewindWhat | undefined) ?? "all", !!force);
  };
}

const builtin = (name: string, summary: string, args = ""): CommandInfo => ({
  name, aliases: [], summary, args, takes_args: !!args, group: "session", run: "engine", source: "builtin", project: false, busy: "wait", hidden: false,
});
export const REWIND_COMMANDS: CommandInfo[] = [
  builtin("rewind", "go back to before one of your messages", "[n]"),
  builtin("undo", "go back to before your last message"),
  builtin("redo", "bring back what going back took"),
  builtin("retry", "ask your last message again", "[--yes]"),
  builtin("branch", "a copy of this chat", "[--at n]"),
  // Every host with `/rewind` has `/note` (0.3.1), and the page numbers a chat's turns only with it.
  { ...builtin("note", "keep an idea or decision of this chat as a note", "[<text>]"), busy: "now" },
];

/** Three messages with their answers, as the mock draws them. */
export const CHAT: Message[] = [
  { role: "user", content: "The history panel on the phone is cut off at the right. Find out why." },
  { role: "assistant", content: "`HistoryPanel` has a fixed width of 420 px, so on a narrow screen its right side leaves the window." },
  { role: "user", content: "Move the width into its own file, history.css, and make it follow the screen" },
  { role: "assistant", content: "The width is now in `history.css` and follows the screen, up to 420 px. I also removed the old rule from `panel.css`." },
  { role: "user", content: "Add a test at 390 px" },
  { role: "assistant", content: "I added `history.spec.ts`. It opens the panel at 390 px and checks that nothing is cut off." },
];

const edited = ["ui/src/panels/HistoryPanel.tsx", "ui/src/panels/panel.css"].map((path) => ({ path, how: "restore" as const, bytes: 2100 }));
/** The simple case: what the messages changed goes back, and nothing else happened. */
export const SIMPLE: Partial<RewindPlan> = {
  back: [...edited, { path: "ui/src/panels/history.css", how: "remove", bytes: 300 }, { path: "ui/tests/history.spec.ts", how: "remove", bytes: 800 }],
};
/** Everything a plan can say at once. */
export const FULL: Partial<RewindPlan> = {
  ...SIMPLE,
  changed: [{ path: "ui/src/strings.ts", how: "restore", bytes: 4000 }, { path: "docs/PANELS.md", how: "restore", bytes: 900 }],
  left: (["env", "protected", "runs_later", "bound", "outside", "rule", "git", "linked", "large", "full", "error", "aged", "gone", "before"] as LeftWhy[]).map((why, i) => ({ path: `ui/kept/file-${i + 1}.txt`, why })),
  by_commands: { paths: ["package-lock.json", "ui/dist/index.html"], count: 2, cut: false, watched: true },
  commands: ["npm test", "npm run build", "git commit -m 'The panel follows the screen'"], commands_count: 3,
  commits: ["4f1c2a9"], outside: [{ server: "tracker", tool: "create_issue", calls: 1 }], children: 1, running: true, record: "published", force: FORCE,
};
