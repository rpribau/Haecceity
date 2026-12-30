// The real-binary e2e harness (UI11): starts the `hae` binary built from this repository as `hae serve` on a
// free port, in a fresh project (a git folder) with its own HOME, config, data and state directories, against the
// scripted mock provider (mock-provider.ts) and the stdio MCP fixture (mcp-fixture.ts). Reads the banner from stderr
// (the port and the pairing link); waits on output, never on time. The binary: HAE_BIN, else
// ../target/debug/hae (ui/tools/e2e.sh real builds it first).
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test as base, expect, type Page } from "@playwright/test";
import { MockProvider } from "./mock-provider";

const here = dirname(fileURLToPath(import.meta.url));
export const BIN = process.env.HAE_BIN ?? resolve(here, "../../target/debug/hae");
export const MCP_FIXTURE = join(here, "mcp-fixture.ts");

export interface ServeOptions {
  /** Extra inline (non-project) config, merged over the provider and the MCP fixture. */
  config?: Record<string, unknown>;
  /** The project's `hae.jsonc` (project layer: its MCP servers and hooks wait for trust). */
  project?: Record<string, unknown>;
  args?: string[];
  env?: Record<string, string>;
  /** No `.git` folder in the project. */
  noGit?: boolean;
  /** Share another server's HOME (config, data and state) with a project of this name. */
  home?: string;
  projectName?: string;
  /** Serve this existing folder as the project instead of a fresh one (the full-scale knowledge check serves the
   * repository itself); nothing is created or removed in it. */
  cwd?: string;
  /** A fresh home where the web engine's first-use notice was never shown (it is marked shown otherwise). */
  webNotice?: boolean;
  /** One of `hae serve`'s own sixteen ports, the only ones where terminals open with the isolation on. A whole suite
   * would run out of them, so only the tests of terminals ask. */
  ownPort?: boolean;
}

/** One `hae serve` process; `restart()` keeps its folders and port. */
export class Serve {
  url = "";
  port = 0;
  link = "";
  /** Everything it wrote to stderr. */
  stderr = "";
  private proc: ChildProcess | null = null;
  private exited: Promise<number | null> = Promise.resolve(null);
  readonly home: string;
  readonly project: string;

  constructor(
    readonly provider: MockProvider,
    readonly options: ServeOptions = {},
  ) {
    this.home = options.home ?? mkdtempSync(join(tmpdir(), "hae-e2e-"));
    this.project = options.cwd ?? join(this.home, options.projectName ?? "project");
    // This person has seen the web engine's first-use notice (WE9 §1.5; it is a startup warning, shown once per data
    // directory); real-web.spec.ts shows the notice itself on a fresh home.
    if (!options.home && !options.webNotice) {
      mkdirSync(join(this.home, "data/hae/web"), { recursive: true });
      writeFileSync(join(this.home, "data/hae/web/notice-shown"), "");
    }
    // T56-001: a stored key goes only to an address the person's own config file gave, never to one that
    // HAE_CONFIG_CONTENT carries: the fixture's address is written there (a fresh home only: a shared home
    // keeps the file it has, and its servers get the address from the environment as before).
    if (!options.home) {
      mkdirSync(join(this.home, "config/hae"), { recursive: true });
      writeFileSync(join(this.home, "config/hae/hae.jsonc"), JSON.stringify({ provider: { base_url: provider.url } }));
    }
    if (!options.cwd) {
      mkdirSync(this.project);
      if (!options.noGit) mkdirSync(join(this.project, ".git"));
      if (options.project) writeFileSync(join(this.project, "hae.jsonc"), JSON.stringify(options.project));
    }
  }

  config(): Record<string, unknown> {
    const { provider, ...rest } = this.options.config ?? {};
    return {
      learn: { ledger: false },
      // The knowledge model tier would send one extra request after a turn with a tool call and take a scripted
      // reply; real-knowledge.spec.ts turns it on and pins it (KC6).
      knowledge: { model: { mode: "off" } },
      mcp: { fixture: { type: "local", command: [process.execPath, MCP_FIXTURE] } },
      ...rest,
      provider: {
        ...(this.options.home ? { base_url: this.provider.url } : {}),
        api_key: "test-key",
        requests_per_minute: 0,
        max_retries: 0,
        stream_idle_timeout_ms: 600_000,
        ...(provider as Record<string, unknown> | undefined),
      },
    };
  }

  env(): Record<string, string> {
    return {
      PATH: process.env.PATH ?? "/usr/bin:/bin",
      HOME: this.home,
      SHELL: "/bin/sh",
      XDG_CONFIG_HOME: join(this.home, "config"),
      XDG_DATA_HOME: join(this.home, "data"),
      XDG_STATE_HOME: join(this.home, "state"),
      HAE_CONFIG_CONTENT: JSON.stringify(this.config()),
      // CS2: the host's real Claude Code (on PATH, or in /opt/homebrew/bin) can never start from a test: with this
      // set, `claude-subscription` runs only an absolute CLAUDE_SUBSCRIPTION_DIRECTSDK_COMMAND (none here), so its
      // picker rows are absent and a turn on it fails before any spawn.
      HAE_NO_REAL_CLAUDE: "1",
      ...this.options.env,
    };
  }

  /** Starts it and resolves once the pairing link is printed. */
  async start(): Promise<this> {
    const args = ["serve", ...(this.options.ownPort && !this.port ? [] : ["--port", String(this.port)]), ...(this.options.args ?? [])];
    const proc = spawn(BIN, args, { cwd: this.project, env: this.env(), stdio: ["pipe", "ignore", "pipe"] });
    this.proc = proc;
    this.exited = new Promise((resolve) => proc.on("exit", (code) => resolve(code)));
    this.stderr = "";
    await new Promise<void>((resolve, reject) => {
      proc.stderr!.setEncoding("utf8");
      proc.stderr!.on("data", (text: string) => {
        this.stderr += text;
        const served = /Serving on (http:\/\/127\.0\.0\.1:(\d+))/.exec(this.stderr);
        const link = /\n {2}(http:\/\/127\.0\.0\.1:\d+\/#pair=\S+)/.exec(this.stderr);
        if (served && link) {
          this.url = served[1]!;
          this.port = Number(served[2]);
          this.link = link[1]!;
          resolve();
        }
      });
      void this.exited.then((code) => reject(new Error(`hae serve exited ${code}:\n${this.stderr}`)));
    });
    return this;
  }

  /** Waits until stderr contains `text` (no fixed delay). */
  async printed(text: string | RegExp): Promise<void> {
    const has = () => (typeof text === "string" ? this.stderr.includes(text) : text.test(this.stderr));
    if (has()) return;
    await new Promise<void>((resolve) => {
      const check = () => {
        if (has()) {
          this.proc?.stderr?.off("data", check);
          resolve();
        }
      };
      this.proc?.stderr?.on("data", check);
    });
  }

  /** Ctrl+C: every session saved; resolves with the exit code. */
  async stop(): Promise<number | null> {
    if (!this.proc || this.proc.exitCode !== null) return this.proc?.exitCode ?? null;
    this.proc.kill("SIGINT");
    return this.exited;
  }

  async restart(): Promise<this> {
    await this.stop();
    return this.start();
  }

  remove(): void {
    if (this.options.home) return; // the owner of HOME removes it
    rmSync(this.home, { recursive: true, force: true });
  }
}

/** `hae <args>` to its end: its exit code and output. */
export async function runBinary(args: string[], options: { cwd: string; env: Record<string, string> }) {
  const proc = spawn(BIN, args, { cwd: options.cwd, env: options.env, stdio: ["ignore", "pipe", "pipe"] });
  let stdout = "";
  let stderr = "";
  proc.stdout.setEncoding("utf8").on("data", (t: string) => (stdout += t));
  proc.stderr.setEncoding("utf8").on("data", (t: string) => (stderr += t));
  const code = await new Promise<number | null>((resolve) => proc.on("exit", (c) => resolve(c)));
  return { code, stdout, stderr };
}

/** Every request a page makes that leaves `origin`, and every CSP violation it reports. */
export async function watch(page: Page, origin: string) {
  const remote: string[] = [];
  page.on("request", (r) => {
    const url = r.url();
    if (!url.startsWith(origin) && !url.startsWith(origin.replace("http:", "ws:")) && !url.startsWith("data:")) {
      remote.push(url);
    }
  });
  await page.addInitScript(() => {
    const w = window as unknown as { violations: string[] };
    w.violations = [];
    document.addEventListener("securitypolicyviolation", (e) => w.violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  return {
    remote,
    violations: () => page.evaluate(() => (window as unknown as { violations: string[] }).violations),
  };
}

export const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
export const transcript = (page: Page) => page.getByRole("main", { name: "Transcript" });
/** Waits until the page is connected (there is no status bar: the shell carries the connection state). */
export const connected = (page: Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");

/** Pairs `page` with the printed link and waits until it is connected. */
export async function pair(page: Page, serve: Serve): Promise<void> {
  await page.goto(serve.link);
  await connected(page);
}

/** Back to the chat from a place (Review, Settings, Knowledge: a bare `/trust`, `/mcp` … opens one); Esc may first
 * close something inside the place. */
export async function backToChat(page: Page): Promise<void> {
  // The store renders once per frame: a place a bare command just opened is on screen after the next one.
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const place = page.locator(".place");
  for (let i = 0; i < 3 && (await place.count()); i++) {
    await page.evaluate(() => {
      const p = document.querySelector<HTMLElement>(".place");
      if (p && !p.contains(document.activeElement)) p.focus();
    });
    await page.keyboard.press("Escape");
  }
  await expect(place).toHaveCount(0);
}

/** Types `text` into the composer and sends it (from the chat: a place open is left first). */
export async function send(page: Page, text: string): Promise<void> {
  await backToChat(page);
  await editor(page).fill(text);
  await editor(page).press("Enter");
}

const MODE_WORDS = ["manual", "accept edits", "auto", "plan mode"];

/** Shift+Tab in the empty composer until the mode button says `word` (the TUI's cycle: manual, accept edits, auto,
 * plan), waiting for the host's answer after each press. */
export async function setMode(page: Page, word: string): Promise<void> {
  const button = page.getByRole("button", { name: /^Mode: / });
  for (let i = 0; i < MODE_WORDS.length; i++) {
    const now = ((await button.getAttribute("aria-label")) ?? "").replace("Mode: ", "");
    if (now === word) return;
    await editor(page).focus();
    await editor(page).press("Shift+Tab");
    const next = MODE_WORDS[(MODE_WORDS.indexOf(now) + 1) % MODE_WORDS.length]!;
    await expect(page.getByRole("button", { name: `Mode: ${next}` })).toBeVisible();
  }
  await expect(page.getByRole("button", { name: `Mode: ${word}` })).toBeVisible();
}

/** Per test: a mock provider and a started server (stopped and removed after). */
export const test = base.extend<{ provider: MockProvider; serve: Serve; serveOptions: ServeOptions }>({
  serveOptions: [{}, { option: true }],
  provider: async ({}, use) => {
    const provider = await MockProvider.start();
    await use(provider);
    await provider.stop();
  },
  serve: async ({ provider, serveOptions }, use) => {
    const serve = await new Serve(provider, serveOptions).start();
    await use(serve);
    provider.release();
    await serve.stop();
    serve.remove();
  },
});

export { expect };
