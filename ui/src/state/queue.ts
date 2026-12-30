// The changes of waiting messages this tab has open or has asked for (V0.3.2-PART-B.md §4.1). A row changes only on the
// host's `session/queue_changed` (`slot.ts` `queueChanged`); what is here is the person's side of it: the text being
// typed, and what became of it, until the composer has dealt with it (`views/Queue.tsx`).
import type { SessionQueueChangedParams } from "../gen";
import { createStore } from "./store";

export interface Change {
  slot: string;
  /** The prompt's own `seq`. */
  seq: number;
  /** The new text; null: remove it. */
  text: string | null;
  /** The row's text when its field opened. */
  was: string;
  /** It was asked of the host, and the answer has not come. */
  sent?: boolean;
  /** An empty text was refused. */
  empty?: boolean;
  /** It cannot happen any more: the prompt started, another window removed it, or its engine is gone. */
  late?: "started" | "withdrawn" | "lost";
}

export const changing = createStore<{ list: Change[] }>({ list: [] });

const of = (slot: string, seq: number) => (c: Change) => c.slot === slot && c.seq === seq;

export const changeOf = (slot: string, seq: number): Change | undefined => changing.getState().list.find(of(slot, seq));

export const openChange = (c: Change) => changing.setState((s) => ({ list: s.list.filter((x) => !of(c.slot, c.seq)(x)).concat(c) }));

export const patchChange = (slot: string, seq: number, patch: Partial<Change>) =>
  changing.setState((s) => ({ list: s.list.map((c) => (of(slot, seq)(c) ? { ...c, ...patch } : c)) }));

export const dropChange = (slot: string, seq: number) => changing.setState((s) => ({ list: s.list.filter((c) => !of(slot, seq)(c)) }));

/** What the engine said of a waiting prompt, whoever asked. */
export function queueTold(p: SessionQueueChangedParams): void {
  const c = changeOf(p.slot, p.prompt);
  if (!c) return;
  if (p.change === "started") patchChange(p.slot, p.prompt, { late: "started" });
  else if (p.change === "withdrawn") c.text === null ? dropChange(p.slot, p.prompt) : patchChange(p.slot, p.prompt, { late: "withdrawn" });
  // Another window's edit is not the answer to this one: the last edit stands.
  else if (c.sent && c.text === p.text) dropChange(p.slot, p.prompt);
}

/** The slot has a new engine: what waited in the old one is gone. */
export const queueLost = (slot: string) => changing.setState((s) => ({ list: s.list.map((c) => (c.slot === slot ? { ...c, late: "lost" } : c)) }));
