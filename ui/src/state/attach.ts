// What waits to go with the next message (ATTACH-STEER-IMAGES.md §5, §9.4; the approved mock ui-mock-3/attach.html):
// the chips of each chat, the lines about what was not attached, and which popover of the + stands open. The words and
// the uploading are in views/attach.ts. A name here is as the computer, the project or the host gave it: hostile text,
// drawn through `visible`. No path of the person's computer is ever read or kept (R15).
import type { AttachRef, Picture } from "../gen";
import { createStore } from "./store";

/** What a folder starts the agent with (`/attach folder`, §12.4). */
export interface FolderCard {
  files: number;
  total?: number;
  entries: string[];
  packages: { name: string; ecosystem?: string; files: number }[];
  connected: { path: string; links: number }[];
  documents: { path: string; heading?: string | null }[];
  changed: { day: string; subject?: string | null }[];
}
export interface Folder {
  state: "known" | "reading" | "listed";
  files?: number | null;
  card?: Partial<FolderCard> | null;
}

/** `up`: on its way to the host; `failed`: it did not arrive; `gone`: the host no longer has it. */
export type ChipState = "up" | "ready" | "failed" | "gone";

export interface Chip {
  key: string;
  kind: "file" | "image" | "folder" | "url";
  name: string;
  from: AttachRef["from"];
  /** The path or the address; an upload's id (empty until the host gave it). */
  ref: string;
  state: ChipState;
  /** An upload: the slot whose host holds it. */
  slot?: string;
  bytes?: number;
  /** Back from an earlier message: nothing here ever held it, so it only asks to be attached again. */
  old?: boolean;
  /** Made smaller to send. */
  scaled?: boolean;
  picture?: Picture;
  /** An upload's bytes (base64), in this tab's memory only: its thumbnail, and what "attach it again" sends. */
  data?: string;
  folder?: Folder;
}

export interface Note {
  text: string;
  act?: { word: string; run: () => void };
}

export type Pop = { kind: "menu" } | { kind: "find"; only: "all" | "folder"; q: string } | { kind: "url" } | { kind: "card"; chip: string } | null;

export interface AttachState {
  /** By session id: a chat keeps its chips while another is on screen. */
  chips: Record<string, Chip[]>;
  notes: Note[];
  pop: Pop;
  /** Counts the openings: one closed and opened again within a frame is a new one, and takes the focus. */
  opened: number;
  /** The editor holds text (the key hints under the composer say what Enter does with it). */
  typed: boolean;
}

export const attach = createStore<AttachState>({ chips: {}, notes: [], pop: null, opened: 0, typed: false });

const chipsKey = (session: string) => `hae.chips.${session}`;

/** The chips of a chat: this tab's, else what the last page load kept (without their bytes). */
export function chipsOf(session: string): Chip[] {
  const held = attach.getState().chips[session];
  if (held) return held;
  let kept: Chip[] = [];
  try {
    kept = JSON.parse(sessionStorage.getItem(chipsKey(session)) ?? "[]") as Chip[];
  } catch {
    // not kept
  }
  // One that was on its way when the page went away never got an id.
  return kept.map((c) => (c.state === "up" ? { ...c, state: "gone" } : c));
}

export function setChips(session: string, change: (chips: Chip[]) => Chip[]): void {
  if (!session) return;
  const chips = change(chipsOf(session));
  attach.setState((s) => ({ ...s, chips: { ...s.chips, [session]: chips } }));
  try {
    if (chips.length) sessionStorage.setItem(chipsKey(session), JSON.stringify(chips.map((c) => ({ ...c, data: undefined }))));
    else sessionStorage.removeItem(chipsKey(session));
  } catch {
    // not kept
  }
}

export const patchChip = (session: string, key: string, change: Partial<Chip>) =>
  setChips(session, (chips) => chips.map((c) => (c.key === key ? { ...c, ...change } : c)));

/** A chat was opened: an upload waits in the memory of the host's slot, so one of another slot is gone with it. */
export function slotOpened(session: string, slot: string, joined: boolean): void {
  if (chipsOf(session).some((c) => c.from === "upload"))
    setChips(session, (chips) => chips.map((c) => (c.from === "upload" && c.ref && (!joined || c.slot !== slot) ? { ...c, ref: "", state: "gone" } : c)));
}

export const draftKey = (session: string) => `hae.draft.${session}`;
/** A chat that was never saved comes back as another one: what waits in the editor goes along. `text`: when nothing does. */
export function carryDraft(from: string, to: string, text = ""): void {
  setChips(to, () => chipsOf(from));
  slotOpened(to, "", false);
  try {
    const draft = sessionStorage.getItem(draftKey(from)) || text;
    if (draft) sessionStorage.setItem(draftKey(to), draft);
  } catch {
    // not kept
  }
}

/** What the message carries: a chip that is not ready holds the message back, so it is never here. */
export const refsOf = (chips: Chip[]): AttachRef[] =>
  chips.filter((c) => c.state === "ready").map((c) => (c.from === "path" ? { from: "path", path: c.ref } : c.from === "url" ? { from: "url", url: c.ref } : { from: "upload", id: c.ref }));

export const note = (n: Note) => attach.setState((s) => (s.notes.some((x) => x.text === n.text) ? s : { ...s, notes: s.notes.concat(n) }));
export const dropNote = (n: Note) => attach.setState((s) => ({ ...s, notes: s.notes.filter((x) => x !== n) }));
export const openPop = (pop: Pop) => attach.setState((s) => ({ ...s, pop, opened: s.opened + 1 }));

/** What the composer hears on `hae:compose`: text for the editor, where its caret goes, and a line about it. */
export interface Compose {
  text: string;
  caret?: number;
  note?: string;
  /** What is in the editor by now stays. */
  ifEmpty?: boolean;
  /** Only in the place of exactly this text, whose chips go with it. */
  instead?: string;
  /** Hears what the editor held. */
  was?: (text: string) => void;
}
/** Put `text` in the editor and the focus with it (a chosen prompt snippet, AT7w). */
export const fillEditor = (detail: Compose) => window.dispatchEvent(new CustomEvent("hae:compose", { detail }));
