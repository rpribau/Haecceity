// A turn as Request → Work → Outcome (UI-DESIGN-2 §6.2), from the slot's flat blocks. Pure, so the rules that matter
// are unit-tested: consecutive read-only calls fold into one line, and a call that failed, was refused, asked, or is
// still running never folds (a group must never hide a failure).
import type { Todo } from "../gen";
import { CUT, NOT_RUN, UNANSWERED, type Block, type ToolBlock } from "../state/slot";
import { batchItems, isTask } from "./batch";
import { pictureOf } from "./Picture";

export { isTask };

type Assistant = Extract<Block, { kind: "assistant" }>;
type User = Extract<Block, { kind: "user" }>;

export type Item =
  | { kind: "tool"; key: string; tool: ToolBlock }
  | { kind: "group"; key: string; tools: ToolBlock[] }
  | { kind: "thinking"; key: string; block: Assistant }
  | { kind: "prose"; key: string; block: Assistant }
  | { kind: "block"; key: string; block: Block };

export interface Turn {
  key: string;
  /** The person's message; absent for what came before the first one (or before the shown window). */
  request?: User;
  items: Item[];
  /** The id of the last call in the turn with a diff: it opens. */
  lastEdit?: string;
}

/** Calls that only look: they fold into one line ("Read 2 files, searched once"). */
const LOOKS: Record<string, [one: string, many: (n: number) => string]> = {
  read: ["read 1 file", (n) => `read ${n} files`],
  grep: ["searched once", (n) => `searched ${times(n)}`],
  glob: ["searched once", (n) => `searched ${times(n)}`],
  list: ["listed 1 folder", (n) => `listed ${n} folders`],
  knowledge: ["looked at the map once", (n) => `looked at the map ${times(n)}`],
  session_search: ["searched past chats once", (n) => `searched past chats ${times(n)}`],
};

const PICTURES: (typeof LOOKS)[string] = ["read 1 picture", (n) => `read ${n} pictures`];

const times = (n: number) => (n === 1 ? "once" : n === 2 ? "twice" : `${n} times`);

/** A call folds only when it looked, finished well, and nobody was asked about it. */
export function foldable(t: ToolBlock): boolean {
  return t.name in LOOKS && t.status === "done" && !t.isError && !t.waiting && t.decision === undefined && !t.subagents;
}

/** "Read 2 files, searched once": the group line's words, in the order the kinds first appear. */
export function groupWords(tools: ToolBlock[]): string {
  const counts = new Map<string, number>();
  for (const t of tools) {
    // grep and glob are both "searched"; a read of a picture says so, for the pictures stay in view
    const kind = t.name === "glob" ? "grep" : t.name === "read" && pictureOf(t) ? "picture" : t.name;
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  // "read 2 files, 2 pictures"
  const words = [...counts].map(([name, n]) => {
    const [one, many] = name === "picture" ? PICTURES : LOOKS[name]!;
    return n === 1 ? one : many(n);
  }).join(", ").replace(/(read \d+ \w+, )read /, "$1");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** [done, running, refused] verbs per tool; anything else "Used <name>". */
const VERBS: Record<string, [string, string, string]> = {
  read: ["Read", "Reading", "Did not read"],
  grep: ["Searched", "Searching", "Did not search"],
  glob: ["Searched", "Searching", "Did not search"],
  list: ["Listed", "Listing", "Did not list"],
  knowledge: ["Looked at the map", "Looking at the map", "Did not look at the map"],
  session_search: ["Searched past chats", "Searching past chats", "Did not search past chats"],
  webfetch: ["Fetched", "Fetching", "Did not fetch"],
  bash: ["Ran", "Running", "Did not run"],
  edit: ["Edited", "Editing", "Did not edit"],
  write: ["Wrote", "Writing", "Did not write"],
  todowrite: ["Updated the steps", "Updating the steps", "Did not update the steps"],
  task: ["Handed off", "Handing off", "Did not hand off"],
  skill: ["Loaded the skill", "Loading the skill", "Did not load the skill"],
  memory: ["Asked to remember", "Asking to remember", "Did not remember"],
  ask_user: ["Asked you", "Asking you", "Asked you"],
  snippet: ["Saved a snippet", "Proposing a snippet", "Did not save"],
  exit_plan: ["Proposed a plan", "Proposing a plan", "Proposed a plan"],
};

/** The verb of a work line, and whether the tool's own name must follow it (a tool the table does not know). */
export function verb(t: ToolBlock): { word: string; named: boolean } {
  const known = VERBS[isTask(t.name) ? "task" : t.name];
  const i = refused(t) || notRun(t) || blindRead(t) || unsaved(t) ? 2 : t.status === "running" ? 1 : 0;
  if (known) return { word: known[i]!, named: false };
  return { word: ["Used", "Using", "Did not use"][i]!, named: true };
}

/** The person (or another window) said no to this call. */
export function refused(t: ToolBlock): boolean {
  return t.decision?.startsWith("rejected") ?? false;
}

/** The call never ran: the person steered before it started, or its ask closed with no answer. */
const notRun = (t: ToolBlock): boolean => t.status === "error" && (t.output === NOT_RUN || (t.decision?.startsWith(UNANSWERED) ?? false));

/** A `read` of a picture by a model that takes none (`hae-tools/src/builtin/read.rs`, `NotRead::NoImages`). */
const blindRead = (t: ToolBlock): boolean => t.name === "read" && t.status === "error" && (t.output?.includes("(an image, and this session's model cannot read images)") ?? false);

/** A `snippet` call's result (hae-core/src/snippets.rs): the snippet it saved, and whether one was replaced. */
export function savedSnippet(t: ToolBlock): { name: string; replaced: boolean } | null {
  const m = t.metadata as { snippet?: unknown; saved?: unknown; replaced?: unknown } | null | undefined;
  return t.name === "snippet" && t.status === "done" && m?.saved === true && typeof m.snippet === "string" ? { name: m.snippet, replaced: m.replaced === true } : null;
}
const unsaved = (t: ToolBlock): boolean => t.name === "snippet" && t.status !== "running" && !savedSnippet(t);

/** How a call the person's Steer or Stop ended says so (none of these failed): its word, and what its row opens to. In
 * a subagent the cut may be the subagent's own limit, so the row does not say who. */
export function cutWords(t: ToolBlock, child = false): { word: string; ran: boolean } | null {
  if (notRun(t)) return { word: t.output === NOT_RUN ? "not run: you steered" : t.decision!, ran: false };
  if (t.status !== "error" || t.output !== CUT) return null;
  return { word: child || t.cut ? "stopped" : "stopped by you", ran: true };
}

/** What a failed row says instead of "failed". */
export const failedWord = (t: ToolBlock): string => (blindRead(t) ? "this model cannot see pictures" : "failed");

/** "Who decided", from the reply the slot recorded (`replyWords`). `byYou`: this window sent the reply; otherwise the
 * line says what was decided without claiming who (another window, or a reply not in this tab's memory). */
export function whoDecided(t: ToolBlock, byYou: boolean): string | null {
  const d = t.decision;
  if (!d) return null;
  const kept = d === "allowed once" ? savedSnippet(t) : null;
  if (kept) return `${kept.replaced ? "replaced" : "saved"}${byYou ? " by you" : ""}`;
  if (d === "allowed once") return byYou ? "allowed once by you" : "allowed once";
  if (d === "allowed for this session") return byYou ? "allowed for this chat by you" : "allowed for this chat";
  if (d.startsWith("rejected")) {
    const feedback = d.slice("rejected".length).replace(/^: /, "");
    const said = byYou ? (t.name === "bash" ? "you said don't run it" : "you said no") : "refused";
    return feedback ? `${said}: ${feedback}` : said;
  }
  return d;
}

function hasDiff(t: ToolBlock): boolean {
  const meta = t.metadata as { diff?: unknown } | null | undefined;
  return typeof meta?.diff === "string" && meta.diff !== "";
}

/** Split blocks into turns at each user message, folding read-only runs and marking each turn's last edit. */
export function turns(blocks: Block[]): Turn[] {
  const out: Turn[] = [];
  let turn: Turn | null = null;
  let run: ToolBlock[] = [];
  const flush = () => {
    if (!turn || !run.length) return;
    const first = run[0]!;
    turn.items.push(run.length === 1 ? { kind: "tool", key: first.id, tool: first } : { kind: "group", key: `g-${first.id}`, tools: run });
    run = [];
  };
  for (const b of blocks) {
    if (b.kind === "user") {
      flush();
      turn = { key: b.id, request: b, items: [] };
      out.push(turn);
      continue;
    }
    // A line of the page stands outside the turn before it.
    if (!turn || (b.kind === "line" && turn.request)) {
      flush();
      turn = { key: `t-${b.id}`, items: [] };
      out.push(turn);
    }
    if (b.kind === "tool" && foldable(b)) {
      run.push(b);
      continue;
    }
    flush();
    if (b.kind === "tool") {
      for (const tool of batchItems(b) ?? [b]) turn.items.push({ kind: "tool", key: tool.id, tool });
      if (hasDiff(b)) turn.lastEdit = b.id;
    } else if (b.kind === "assistant") {
      if (b.reasoning) turn.items.push({ kind: "thinking", key: `${b.id}-r`, block: b });
      if (b.text || !b.reasoning) turn.items.push({ kind: "prose", key: b.id, block: b });
    } else {
      turn.items.push({ kind: "block", key: b.id, block: b });
    }
  }
  flush();
  return out;
}

/** Work items sit behind the hairline; prose, replies, errors, startup lines and the outcome do not. */
export function isWork(item: Item): boolean {
  if (item.kind === "tool" || item.kind === "group" || item.kind === "thinking") return true;
  return item.kind === "block" && item.block.kind === "notice" && item.block.tone !== "error" && !item.block.startup;
}

/** The Steps line: "2 of 4 · Run clippy with warnings denied" (the step in progress, else the next to do). */
export function stepsWords(todos: Todo[]): string {
  const done = todos.filter((t) => t.status === "completed").length;
  const now = todos.find((t) => t.status === "in_progress") ?? todos.find((t) => t.status === "pending");
  return `${done} of ${todos.length}${now ? ` · ${now.content}` : ""}`;
}

/** Every tool call id in the blocks, a subagent's included (an ask whose call is not among them goes at the end). */
export function toolIds(blocks: Block[], into = new Set<string>()): Set<string> {
  for (const b of blocks) {
    if (b.kind !== "tool") continue;
    into.add(b.id);
    for (const c of b.subagents ?? []) toolIds(c.blocks, into);
  }
  return into;
}

/** A `task` call that waits in the gate (SA7a Q-A): it runs, has no child yet, and another call's child runs. The
 * value says whether it is the first one waiting (that row says why). */
export function queuedTasks(tools: ToolBlock[]): Map<string, boolean> {
  const out = new Map<string, boolean>();
  if (!tools.some((t) => t.subagents?.some((c) => c.running))) return out;
  for (const t of tools) if (isTask(t.name) && t.status === "running" && !t.subagents?.length) out.set(t.id, out.size === 0);
  return out;
}

/** Whether `t` is the call the engine made for the person's own `/task` or `@agent` (SA6): the first call of a turn they
 * typed so, with the engine's id. Drawing only, while it runs; a finished call's record says who (`by`). */
export function byPerson(turn: Turn, t: ToolBlock): boolean {
  const first = turn.items.find((i) => i.kind === "tool" || i.kind === "group");
  return isTask(t.name) && t.id.startsWith("call_person_") && first?.key === t.id && /^(\/task\s+\S|@\S)/.test(turn.request?.text.trim() ?? "");
}

/** The calls of the last turn (after the last user block), a batch as its items, for the status line. */
export function lastTurnTools(blocks: Block[]): ToolBlock[] {
  const from = blocks.findLastIndex((b) => b.kind === "user");
  return blocks.slice(from + 1).filter((b): b is ToolBlock => b.kind === "tool").flatMap((t) => batchItems(t) ?? [t]);
}

/** Children running now, and calls waiting for a place (the status line's numbers). */
export function childCounts(blocks: Block[]): { running: number; waiting: number } {
  const tools = lastTurnTools(blocks);
  const running = tools.reduce((n, t) => n + (t.status === "running" ? (t.subagents ?? []).filter((c) => c.running).length : 0), 0);
  return { running, waiting: queuedTasks(tools).size };
}
