// A tiny external store (UI.md §6.5): getState / setState / subscribe, listeners notified at most once per
// animation frame, read by React through useSyncExternalStore. No state library.
import { useSyncExternalStore } from "react";
import { emptySlot, type SlotState } from "./slot";

export type Schedule = (run: () => void) => void;

export interface Store<T> {
  getState(): T;
  setState(update: Partial<T> | ((state: T) => T)): void;
  subscribe(listener: () => void): () => void;
}

const frame: Schedule = (run) => {
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(run);
  else setTimeout(run, 0);
};

export function createStore<T extends object>(initial: T, schedule: Schedule = frame): Store<T> {
  let state = initial;
  let queued = false;
  const listeners = new Set<() => void>();
  return {
    getState: () => state,
    setState(update) {
      const next = typeof update === "function" ? update(state) : { ...state, ...update };
      if (next === state) return;
      state = next;
      if (queued) return;
      queued = true;
      schedule(() => {
        queued = false;
        for (const listener of [...listeners]) listener();
      });
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

export function useStore<T, S>(store: Store<T & object>, select: (state: T) => S): S {
  return useSyncExternalStore(store.subscribe, () => select(store.getState()));
}

/** The connection, as the shell shows it. Sessions, catalogs and the client queue arrive with UI7c (`app.ts`). */
export type ConnectionStatus = "unpaired" | "pairing" | "connecting" | "ready" | "reconnecting" | "closed";

export interface ConnectionState {
  status: ConnectionStatus;
  /** One plain sentence for the person: what happened and what to do. */
  message?: string;
  project?: { root: string; name: string };
  server?: { name: string; version: string };
  /** While reconnecting: the attempt and when it is made (ms since the epoch). */
  retry?: { attempt: number; at: number };
}

export const connection = createStore<ConnectionState>({ status: "connecting" });

/** The slot this tab shows (one for now; the session list and switching arrive with UI7c). */
export const slot = createStore<SlotState>(emptySlot);
