import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { controller, start } from "../src/start";
import { connection, slot } from "../src/state/store";
import type { PermissionRequest } from "../src/gen";
import { emptySlot } from "../src/state/slot";
import { App } from "../src/views/App";
import { CHAT_STATE_WORDS, chatState } from "../src/views/Sidebar";
import { mockFactory } from "./fake-socket";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let container: HTMLDivElement;
const frame = () => new Promise((r) => setTimeout(r, 20));

async function render() {
  await act(async () => {
    createRoot(container).render(<App />);
  });
}

function deps(hash: string, mock = createMockWire()) {
  return {
    location: { hash, pathname: "/", search: "", host: "127.0.0.1:53817" },
    history: { replaceState: () => {} },
    fetch: (async (_url: string, init: RequestInit) => {
      const { status, body } = mock.pair(String(init.body));
      return new Response(body, { status });
    }) as unknown as typeof fetch,
    socket: mockFactory(mock),
  };
}

beforeEach(() => {
  localStorage.clear();
  container = document.createElement("div");
  document.body.append(container);
});

afterEach(() => container.remove());

describe("shell", () => {
  it("has the landmarks, no rail, no status bar, and a log that does not speak while it streams", async () => {
    await render();
    const q = (s: string) => container.querySelectorAll(s).length;
    expect(q("nav")).toBe(1);
    expect(q('nav[aria-label="Chats and places"]')).toBe(1);
    expect(q('main[aria-label="Transcript"]')).toBe(1);
    expect(q('form[aria-label="Composer"]')).toBe(1);
    expect(q("footer")).toBe(0);
    expect(q('[aria-live="polite"]')).toBe(1);
    expect(q('main[aria-label="Transcript"] [role="log"][aria-live="off"]')).toBe(1);
    expect(q('[role="log"]')).toBe(1);
  });

  it("pairs from the link, connects and shows the project", async () => {
    await render();
    await act(async () => {
      await start(deps(`#pair=${MOCK_DEFAULTS.secret}`));
      await frame();
    });
    expect(localStorage.getItem("hae.token")).toBe(MOCK_DEFAULTS.token);
    expect(container.querySelector("h2.hero")?.textContent).toBe("my-project");
    expect(container.querySelector(".shell")?.getAttribute("data-connection")).toBe("ready");
    expect(container.querySelector(".sidebar-head")?.textContent).toContain("my-project");
  });

  it("what is typed while New chat opens stays in the editor of the new chat (T86-002)", async () => {
    slot.setState(emptySlot);
    await render();
    await act(async () => {
      await start(deps(`#pair=${MOCK_DEFAULTS.secret}`));
      await frame();
    });
    const before = slot.getState().sessionId;
    const editor = () => container.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message"]')!;
    await act(async () => {
      const opened = controller!.newChat();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(editor(), "half a thought");
      editor().dispatchEvent(new Event("input", { bubbles: true }));
      await opened;
      await frame();
    });
    expect(slot.getState().sessionId).not.toBe(before);
    expect(editor().value).toBe("half a thought");
  });

  it("an Esc right after a picker's click closes it, also before it has drawn (UID-W7)", async () => {
    slot.setState(emptySlot); // the last test's slot belongs to its own mock wire
    await render();
    await act(async () => {
      await start(deps(`#pair=${MOCK_DEFAULTS.secret}`));
      await frame();
    });
    const model = () => container.querySelector<HTMLButtonElement>('button[aria-label^="Model and thinking"]')!;
    for (let i = 0; i < 50 && model().disabled; i++) await act(frame);
    expect([model().disabled, container.querySelector(".shell")?.getAttribute("data-connection")]).toEqual([false, "ready"]);
    const button = model();
    await act(async () => {
      button.focus();
      button.click();
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await frame();
      await frame();
    });
    expect(container.querySelector('[role="dialog"][aria-label="Model and thinking"]')).toBeNull();
    expect(document.activeElement).toBe(button);
  });

  it("without a token it says how to pair; a voided token is cleared", async () => {
    await render();
    await act(async () => {
      await start(deps(""));
      await frame();
    });
    expect(container.textContent).toContain("Open the link from your terminal");
    localStorage.setItem("hae.token", "stale-token-0123456789abc");
    await act(async () => {
      await start(deps(""));
      await frame();
    });
    expect(localStorage.getItem("hae.token")).toBeNull();
    expect(connection.getState().message).toContain("pairing ended");
  });
});

describe("a chat's state in the sidebar", () => {
  it("is derived from the slot: an ask waits, a turn runs, a turn ended in an error", () => {
    const base = { ...emptySlot, sessionId: "s1" };
    const ask = { id: "p1", permission: "bash", patterns: [], metadata: {}, always: [], tool: null } as unknown as PermissionRequest;
    expect(chatState(base)).toBeNull();
    expect(chatState({ ...base, busy: true })).toBe("running");
    expect(chatState({ ...base, busy: true, pending: [ask] })).toBe("waiting");
    expect(chatState({ ...base, blocks: [{ kind: "notice", id: "b0", tone: "error", text: "the provider failed" }] })).toBe("failed");
    expect(chatState({ ...base, blocks: [{ kind: "notice", id: "b0", tone: "quiet", text: "compacted" }] })).toBeNull();
    expect(CHAT_STATE_WORDS.waiting).toBe("waits for you");
  });
});
