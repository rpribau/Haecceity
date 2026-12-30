// The desktop app's window as the page sees it (crates/hae-app, DA2a's contract): `window.ipc`, `/rx`, `/start`, with
// the mock host as the engine. An engine takes one page once; each start is a new one.
import type { Page } from "@playwright/test";
import { createMockWire, MOCK_DEFAULTS, type MockWire, type MockWireOptions } from "./mock-wire";

export class AppWindow {
  mock!: MockWire;
  /** What runs, as the page said it. */
  runs: { turns: number; terminals: number; waiting: boolean }[] = [];
  themes: string[] = [];
  /** "The new version is installed", as the page said it. */
  opens: string[] = [];
  /** Every wire line of the page. */
  lines: string[] = [];
  asks = 0;
  shellUnread = false;
  private feed!: (text: string) => void;
  private waiting: string[] = [];
  private over: object | null = null;
  private wake: (() => void) | null = null;

  constructor(private readonly options: () => MockWireOptions = () => ({})) {
    this.engine();
  }

  private engine(): void {
    this.over = null;
    this.waiting = [];
    this.mock = createMockWire({ pace: 5, ...this.options() });
    const mine = this.mock;
    this.feed = mine.connection((text) => mine === this.mock && !this.over && this.deliver(text), () => {});
  }

  deliver(...lines: string[]): void {
    this.waiting.push(...lines);
    this.wake?.();
  }

  /** The engine is gone. */
  end(how: object = { end: "stopped", detail: "" }): void {
    this.over = how;
    this.wake?.();
  }

  ipc(message: string): void {
    const rest = message.slice(1);
    if (message[0] === "s") this.runs.push(JSON.parse(rest));
    else if (message[0] === "t") this.themes.push(rest);
    else if (message[0] === "u") this.opens.push(message);
    else if (message[0] === "w" && !this.over) {
      this.lines.push(rest);
      const m = JSON.parse(rest);
      // The real engine asks the app for no token; the mock host knows browsers only.
      if (m.method === "initialize") m.params.token = MOCK_DEFAULTS.token;
      this.feed(JSON.stringify(m));
    }
  }

  async rx(): Promise<{ status: number; headers: Record<string, string>; body: string }> {
    this.asks += 1;
    if (this.asks > 1) throw new Error("two /rx at once");
    while (!this.waiting.length && !this.over) await new Promise<void>((r) => (this.wake = r));
    this.asks -= 1;
    const headers: Record<string, string> = this.shellUnread ? { "x-hae-shell": "unread" } : {};
    if (!this.waiting.length) return { status: 410, headers, body: JSON.stringify(this.over) };
    return { status: 200, headers, body: this.waiting.splice(0).map((l) => `${l}\n`).join("") };
  }

  start(): number {
    if (!this.over) return 409;
    this.engine();
    return 204;
  }
}

/** Opens the page in a pretend window. */
export async function openInApp(page: Page, window: AppWindow): Promise<void> {
  await page.exposeFunction("haeSays", (m: string) => window.ipc(m));
  await page.addInitScript(() => {
    const w = globalThis as unknown as { ipc: unknown; haeSays(m: string): void };
    w.ipc = { postMessage: (m: string) => w.haeSays(m) };
  });
  await page.route("**/rx", async (route) => {
    const { status, headers, body } = await window.rx();
    await route.fulfill({ status, headers, body }).catch(() => {});
  });
  await page.route("**/start", (route) => route.fulfill({ status: window.start() }));
  await page.goto("/");
}
