import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import type { AgentEvent } from "../src/gen";
import { emptySlot, reduce, type SlotState } from "../src/state/slot";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

export function fold(events: AgentEvent[], from: SlotState = emptySlot): SlotState {
  return events.reduce((s, e, i) => reduce(s, { seq: from.seq + i + 1, event: e }), from);
}

/** Render `node` into a fresh container in the document. */
export async function mount(node: ReactNode): Promise<HTMLDivElement> {
  const container = document.createElement("div");
  document.body.append(container);
  await act(async () => {
    createRoot(container).render(node);
  });
  return container;
}
