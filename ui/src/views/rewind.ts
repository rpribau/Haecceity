// Going back in a chat, what the page asks of the engine (docs/design/REWIND.md §7, [R2], [R20]): `/rewind`, `/undo`,
// `/redo`, `/retry` and `/branch --at`, sent as commands. The page never chooses a turn by its own count: it takes the
// row of the engine's list that is its own message, and sends that row's check. It waits for the reply to its own
// command, not for a chat that got shorter: another tab may have done that. The words are state/rewind.ts.
import type { Draft, RewindList, RewindPlan, RewindTurn, RewindWhat, WentBack } from "../gen";
import { openSheet } from "../dialogs/ChatSheets";
import { turnNumbers } from "../pages/knowledge/chats";
import { controller } from "../start";
import { commandInTurn, errorText, toast, type CommandReplyEvent, type Mine } from "../state/app";
import { attach, chipsOf, fillEditor, note, setChips, type Chip } from "../state/attach";
import { clean, OLD_LIST, OLD_PLAN, refusalWords, SAY } from "../state/rewind";
import { pageLine, type Block, type SlotState } from "../state/slot";
import { createStore, slot } from "../state/store";
import { bringBack, removeChip } from "./attach";

type Row = Extract<Block, { kind: "user" }>;

/** A message being changed: nothing has happened yet. */
export interface Edit {
  session: string;
  /** Its row, until the chat is drawn again; then its place in the chat finds it. */
  row: string;
  plan: RewindPlan;
  first: boolean;
  /** What the editor held, given back on Cancel. */
  was: { text: string; chips: Chip[] };
  sending?: boolean;
}

interface Rewinding {
  edit: Edit | null;
  /** The rows that step back while the pointer or the focus is on a word: from `row` on, or its answer `only`. */
  leaving: { row: string; only: boolean } | null;
  /** The message this window put in the editor; Redo takes it out if nobody changed it. */
  put: { session: string; text: string } | null;
  /** The message it did not put there: something else was begun. */
  extra: { session: string; draft: Draft } | null;
}
export const rewinding = createStore<Rewinding>({ edit: null, leaving: null, put: null, extra: null });

/** Why nothing can go back now (§4); null when it can. The engine refuses the same. */
export function refusal(s: SlotState): string | null {
  if (s.busy) return SAY.runs;
  if (s.starting || s.waiting.length || s.steering.length) return SAY.waits;
  return s.hold ? (s.hold.kind === "half" ? SAY.halfHold : SAY.otherHold) : null;
}

/** The engine said no. `old`: what was shown is not what is there now. */
export class Refused extends Error {
  constructor(
    message: string,
    readonly old?: "list" | "plan",
  ) {
    super(message);
  }
}

type Data = Partial<RewindPlan> & { turns?: unknown; went_back?: WentBack; ask?: unknown; at?: unknown };
const dataOf = (e: CommandReplyEvent): Data => (e.data && typeof e.data === "object" ? (e.data as unknown as Data) : {});

/** One command, and the reply that can be its own: another tab of the chat hears and is heard too. */
async function ask(name: string, args: string, fits: (d: Data) => unknown): Promise<CommandReplyEvent> {
  if (!controller) throw new Error("Not connected.");
  const mine: Mine = (e) => e.is_error || !!fits(dataOf(e));
  const reply = await commandInTurn(controller, name, args, mine);
  if (!reply.is_error) return reply;
  const said = (reply.data as { refused?: unknown } | null | undefined)?.refused;
  const refused = typeof said === "string" ? said : reply.text;
  throw new Refused(refusalWords(refused), refused === OLD_LIST ? "list" : refused === OLD_PLAN ? "plan" : undefined);
}

const readList = async () => dataOf(await ask("rewind", "", (d) => Array.isArray(d.turns))) as unknown as RewindList;

/** What going back to before `turn` would do now. */
async function readPlan(turn: RewindTurn): Promise<RewindPlan> {
  const plan = dataOf(await ask("rewind", `${turn.n}`, (d) => d.turn?.n === turn.n)) as RewindPlan;
  if (plan.turn.is !== turn.is) throw new Refused(SAY.oldList, "list");
  return plan;
}

const PROMPT_CHARS = 120;
/** The first line of a row as the list cuts it. */
function firstLine(text: string): string {
  const chars = [...(text.trimStart().split(/\r?\n/)[0] ?? "")];
  return chars.length > PROMPT_CHARS ? `${chars.slice(0, PROMPT_CHARS).join("")}…` : chars.join("");
}
const spaces = (s: string) => s.replace(/\s+/g, " ").trim();
const says = (t: RewindTurn, r: Row) => !!t.hidden || spaces(t.prompt) === spaces(firstLine(r.text));

/** The engine's row for the page's `id`: by its place in the chat, else aligned from the newest backwards, where every
 * row down to it must say what the list says. Null when they do not agree: then nothing is sent. */
export function turnOf(list: RewindTurn[], blocks: Block[], id: string): RewindTurn | null {
  const numbers = turnNumbers(blocks);
  const rows = blocks.filter((b): b is Row => b.kind === "user" && numbers.has(b.id)).reverse();
  const at = rows.findIndex((r) => r.id === id);
  const mine = rows[at];
  if (!mine) return null;
  if (mine.message !== undefined) return list.find((t) => t.message === mine.message && says(t, mine)) ?? null;
  return (list.length > at && list.slice(0, at + 1).every((t, i) => says(t, rows[i]!)) && list[at]) || null;
}

/** The engine's turn of a row; when the two do not agree the chat is read again and the person looks again. */
async function find(id: string): Promise<{ turn: RewindTurn; first: boolean }> {
  const list = await readList();
  const turn = turnOf(list.turns, slot.getState().blocks, id);
  if (turn) return { turn, first: !!list.first };
  await controller?.reread();
  throw new Refused(SAY.oldList, "list");
}

/** The same message in the chat as it is now, and what going back to before it would do. */
export async function lookAgain(was: RewindTurn): Promise<{ plan: RewindPlan; first: boolean }> {
  const list = await readList();
  const turn = list.turns.find((t) => t.message === was.message && t.prompt === was.prompt);
  if (!turn) throw new Refused(SAY.noSuch);
  return { plan: await readPlan(turn), first: !!list.first };
}

const sayError = (e: unknown) => toast(e instanceof Refused ? e.message : errorText(e), e instanceof Refused ? "info" : "error");

let asking = false;
/** One act at a time: a second press while the engine answers does nothing. */
async function act(run: () => Promise<void>, said: (e: unknown) => void = sayError): Promise<void> {
  if (asking) return;
  const no = refusal(slot.getState());
  if (no) return toast(no);
  asking = true;
  try {
    await run();
  } catch (e) {
    said(e);
  } finally {
    asking = false;
  }
}

/** A typed command says its refusal in the chat, where it was typed. */
const sayLine = (command: string) => (e: unknown) => slot.setState((s) => pageLine(s, { command, text: e instanceof Refused ? e.message : errorText(e) }));

// ── Going back ──
/** `/rewind <n> --is <id>`: resolves when the engine did it. */
export async function goBack(plan: RewindPlan, what: RewindWhat, force: boolean): Promise<WentBack> {
  const { n, is } = plan.turn;
  const args = `${n} --is ${is}${what === "all" ? "" : ` --${what}`}${force && plan.force && what !== "chat" ? ` --force ${plan.force}` : ""}`;
  return dataOf(await ask("rewind", args, ({ went_back: w }) => w && !w.redone && w.turn === n && w.what === what)).went_back!;
}

/** Its message in the editor of the window that went back; what was begun there stays, and the line offers it. */
export function afterGoing(went: WentBack): void {
  const session = slot.getState().sessionId;
  rewinding.setState({ leaving: null, extra: null });
  if (!went.editor) return;
  if (attach.getState().typed) rewinding.setState({ extra: { session, draft: went.editor } });
  else useDraft(session, went.editor);
}

function useDraft(session: string, draft: Draft): void {
  rewinding.setState({ extra: null, put: { session, text: draft.text } });
  setChips(session, () => []);
  fillEditor({ text: draft.text, caret: draft.text.length });
  bringBack(session, draft.attachments);
}
export function useExtra(): void {
  const { extra } = rewinding.getState();
  if (extra) useDraft(extra.session, extra.draft);
}

/** **Go back**: the sheet with what will change. */
export const openBack = (id: string) =>
  act(async () => {
    const { turn, first } = await find(id);
    openSheet({ kind: "rewind", plan: await readPlan(turn), first });
  });
/** A row of the list of messages. */
export const openTurn = (turn: RewindTurn, first: boolean) =>
  act(async () => openSheet({ kind: "rewind", plan: await readPlan(turn), first, list: true }));
export const openList = () =>
  act(async () => {
    const { turns, first } = await readList();
    openSheet({ kind: "rewind-list", turns, first: !!first });
  });

export const redo = (command?: string) =>
  act(async () => {
    await ask("redo", "", (d) => d.went_back?.redone);
    const { put } = rewinding.getState();
    if (put && put.session === slot.getState().sessionId) fillEditor({ text: "", instead: put.text });
    rewinding.setState({ put: null, extra: null });
  }, command ? sayLine(command) : sayError);

const undo = (command: string) =>
  act(async () => afterGoing(dataOf(await ask("undo", "", ({ went_back: w }) => w && !w.redone)).went_back!), sayLine(command));

/** The card of a going-back that stopped: `/rewind <n>` finishes it in the form it had, `/redo` takes it back. */
export async function choose(name: "rewind" | "redo", turn = 0): Promise<void> {
  try {
    const { went_back } = dataOf(await ask(name, name === "rewind" ? `${turn}` : "", (d) => d.went_back || d.turn));
    if (went_back) return afterGoing(went_back);
    // A plan: another window has chosen by now.
    slot.setState((s) => ({ ...s, hold: null }));
    await controller?.reread();
  } catch (e) {
    sayError(e);
  }
}

/** **Try again**; `yes`: the person saw what the answer ran. */
export const again = (yes = false, command?: string) =>
  act(async () => {
    const reply = await ask("retry", yes ? "--yes" : "", (d) => d.ask || d.went_back?.again);
    rewinding.setState({ leaving: null, extra: null, put: null });
    if (!dataOf(reply).ask) return;
    // What it ran is in the plan of the last message.
    const { turns, first } = await readList();
    openSheet({ kind: "again", plan: await readPlan(turns[0]!), first: !!first });
  }, command ? sayLine(command) : sayError);

/** **Branch from here**: the engine loads the copy next, whose first line says where it came from. */
export const branch = (id: string) =>
  act(async () => {
    const { turn } = await find(id);
    await ask("branch", `--at ${turn.n}`, (d) => d.at === turn.n);
  });

/** `/rewind`, `/undo`, `/redo` or `/retry` as typed; false keeps it in the editor. */
export function typed(name: string, args: string): boolean {
  const s = slot.getState();
  const line = `/${name}${args ? ` ${args}` : ""}`;
  // Of a going-back that stopped, the engine takes these two.
  if (s.hold?.kind === "half" && !s.busy && (name === "redo" || (name === "rewind" && args === `${s.hold.turn}`))) {
    void choose(name, s.hold.turn);
    return true;
  }
  const no = refusal(s);
  if (no) {
    toast(no);
    return false;
  }
  // The words leave the editor first: what goes back may be put there.
  const later = (run: () => void) => void setTimeout(run);
  const n = /^\d+$/.test(args) ? Number(args) : null;
  if (name === "rewind" && !args) later(openList);
  else if (name === "rewind" && n !== null)
    later(() =>
      act(async () => {
        const list = await readList();
        const turn = list.turns.find((t) => t.n === n);
        if (!turn) throw new Refused(SAY.noSuch);
        openSheet({ kind: "rewind", plan: await readPlan(turn), first: !!list.first });
      }, sayLine(line)),
    );
  else if (name === "rewind")
    later(() =>
      act(async () => {
        const { went_back } = dataOf(await ask("rewind", args, () => true));
        if (went_back) afterGoing(went_back);
      }, sayLine(line)),
    );
  else if (name === "retry") later(() => again(args === "--yes", line));
  else if (name === "undo") later(() => undo(line));
  else later(() => redo(line));
  return true;
}

// ── Edit, then Send ──
/** The message being changed in this chat. */
export const editOf = (edit: Edit | null, session: string): Edit | null => (edit?.session === session ? edit : null);

/** **Edit**: the message in the editor, and what sending it will change. Nothing is sent. */
export const startEdit = (block: Row) =>
  act(async () => {
    const { sessionId: session } = slot.getState();
    const { turn, first } = await find(block.id);
    const plan = await readPlan(turn);
    if (slot.getState().sessionId !== session) return;
    const before = editOf(rewinding.getState().edit, session)?.was;
    const chips = chipsOf(session);
    // Another message was being changed: Cancel still gives back what was there before the first.
    fillEditor({ text: block.text, caret: block.text.length, was: (text) => rewinding.setState({ leaving: null, extra: null, put: null, edit: { session, row: block.id, plan, first, was: before ?? { text, chips } } }) });
    if (before) for (const c of chips) removeChip(session, c);
    setChips(session, () => []);
    bringBack(session, block.attachments ?? []);
  });

export function cancelEdit(): void {
  const { edit } = rewinding.getState();
  if (!edit || edit.sending) return;
  rewinding.setState({ edit: null });
  attach.setState({ notes: [] });
  for (const c of chipsOf(edit.session)) removeChip(edit.session, c);
  setChips(edit.session, () => edit.was.chips);
  fillEditor({ text: edit.was.text });
}

/** Send while a message is being changed: goes back to before it, and only when the engine did, `deliver` sends the
 * words as any message. When something could not be put back the sheet comes first; from there it is called with what
 * the person saw (`seen`). A refusal throws and nothing was sent. */
export async function sendEdit(deliver: () => void, seen?: { plan: RewindPlan; force: boolean }): Promise<void> {
  const { edit } = rewinding.getState();
  if (!edit || edit.sending) return;
  const no = refusal(slot.getState());
  if (no) throw new Refused(no);
  const change = (to: Partial<Edit>) => rewinding.setState((s) => (s.edit ? { ...s, edit: { ...s.edit, ...to } } : s));
  change({ sending: true });
  try {
    let plan = seen?.plan;
    if (!plan) {
      const now = await lookAgain(edit.plan.turn).catch((e: unknown) => {
        if (e instanceof Refused && e.message === SAY.noSuch) {
          rewinding.setState({ edit: null });
          throw new Refused(SAY.editGone);
        }
        throw e;
      });
      change(now);
      if (now.plan.turn.is !== edit.plan.turn.is) throw new Refused(SAY.notSent, "list");
      plan = now.plan;
      if (!clean(plan)) return openEditSheet({ ...edit, ...now }, deliver);
    }
    await goBack(plan, "all", !!seen?.force);
    rewinding.setState({ edit: null, leaving: null });
    // The chat on screen is still the one it was written for.
    if (slot.getState().sessionId === edit.session && !controller?.switching) deliver();
  } finally {
    change({ sending: false });
  }
}

/** The sheet of an edit; without `deliver` there is nothing to send yet. */
export const openEditSheet = (edit: Edit, deliver?: () => void) =>
  openSheet({ kind: "rewind", plan: edit.plan, first: edit.first, edit: { send: deliver && ((seen) => sendEdit(deliver, seen)) } });

/** The composer's Send while editing: a refusal stands under the words, which stay. */
export const sendEdited = (deliver: () => void) =>
  sendEdit(deliver).catch((e: unknown) => note({ text: e instanceof Refused ? e.message : errorText(e) }));
