import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach } from "vitest";
import type { AgentEvent } from "../src/gen";
import { emptySlot, reduce, type SlotState } from "../src/state/slot";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

export function fold(events: AgentEvent[], from: SlotState = emptySlot): SlotState {
  return events.reduce((s, e, i) => reduce(s, { seq: from.seq + i + 1, event: e }), from);
}

// Unmounted after each test: a ticker or a store update left running lands after the window is gone.
const roots: Root[] = [];
afterEach(() => act(async () => roots.splice(0).forEach((root) => root.unmount())));

/** Render `node` into a fresh container in the document. */
export async function mount(node: ReactNode): Promise<HTMLDivElement> {
  const container = document.createElement("div");
  document.body.append(container);
  const root = createRoot(container);
  roots.push(root);
  await act(async () => {
    root.render(node);
  });
  return container;
}
