// The whole page on the mock wire, for the composer's tests (AT5b).
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import type { Op } from "../src/gen";
import { attach } from "../src/state/attach";
import { app } from "../src/state/app";
import { emptySlot } from "../src/state/slot";
import { slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { App } from "../src/views/App";
import { FakeSocket, mockFactory } from "./fake-socket";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

export const png = (width: number, height: number) => {
  const b = new Uint8Array(64);
  b.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  new DataView(b.buffer).setUint32(16, width);
  new DataView(b.buffer).setUint32(20, height);
  return b;
};

export async function openPage(options: MockWireOptions = {}) {
  localStorage.clear();
  sessionStorage.clear();
  slot.setState(emptySlot);
  attach.setState({ chips: {}, notes: [], pop: null, opened: 0, typed: false });
  app.setState({ toasts: [], panel: null });
  const mock = createMockWire({ attach: {}, ...options });
  const sockets: FakeSocket[] = [];
  const box = document.createElement("div");
  document.body.append(box);
  let root: Root;
  const wait = (ms = 30) => act(async () => void (await new Promise((r) => setTimeout(r, ms))));
  await act(async () => {
    root = createRoot(box);
    root.render(<App />);
  });
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock, sockets),
    });
  });
  await wait();
  // Every upload answered: under load one takes longer than any fixed wait.
  const settled = async () => {
    await wait(60);
    for (let i = 0; i < 100 && Object.values(attach.getState().chips).flat().some((c) => c.state === "up"); i++) await wait();
    await wait();
  };
  const editor = () => box.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message"]')!;
  return {
    box,
    mock,
    wait,
    editor,
    text: () => box.querySelector(".composer")!.textContent!,
    chips: () => [...box.querySelectorAll(".att-chip")].map((c) => c.querySelector(".att-open")!.textContent),
    notes: () => [...box.querySelectorAll(".att-note")].map((n) => n.textContent!.trim()),
    acts: () => [...box.querySelectorAll(".composer-row > .send, .composer-row > .att-do")].map((b) => b.getAttribute("aria-label") ?? b.textContent!.split(" ")[0]),
    /** Everything the page asked the host, in order. */
    asked: () => sockets.flatMap((s) => s.sent).map((t) => JSON.parse(t) as { method: string; params: Record<string, unknown> }),
    ops: () =>
      sockets
        .flatMap((s) => s.sent)
        .map((t) => JSON.parse(t) as { method: string; params: { op: Op } })
        .filter((m) => m.method === "session/op")
        .map((m) => m.params.op),
    async type(text: string) {
      await act(async () => {
        const el = editor();
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(el, text);
        el.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await wait();
    },
    async key(init: KeyboardEventInit, on: Element = editor()) {
      await act(async () => void on.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init })));
      await wait();
    },
    async click(selector: string) {
      await act(async () => box.querySelector<HTMLElement>(selector)!.click());
      await wait();
    },
    async paste(files: File[], text = "") {
      await act(async () => {
        const e = new Event("paste", { bubbles: true, cancelable: true });
        Object.assign(e, { clipboardData: { files, getData: () => text } });
        editor().dispatchEvent(e);
      });
      await settled();
    },
    async drop(items: { file: File; folder?: boolean }[]) {
      await act(async () => {
        const e = new Event("drop", { bubbles: true, cancelable: true });
        Object.assign(e, {
          dataTransfer: { types: ["Files"], files: items.map((i) => i.file), items: items.map((i) => ({ kind: "file", webkitGetAsEntry: () => ({ isDirectory: !!i.folder }) })) },
        });
        editor().dispatchEvent(e);
      });
      await settled();
    },
    async close() {
      await act(async () => root.unmount());
      controller?.stop();
      box.remove();
    },
  };
}
export type Opened = Awaited<ReturnType<typeof openPage>>;
