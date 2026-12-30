// Settings on the real binary (SETTINGS-UI.md §9, §6, §7.3, §7.4, §10.5; ST5's flow, then ST9a's end of step 1): a
// person changes the person's own settings with no file, no JSON and no terminal, and the file on disk is read back
// after each change. Every home is a temporary folder; the provider, the servers and the forge are the scripted fakes on
// loopback; no real provider, forge, registry or host. What needs step 1b (a server's secret or sign-in, a hook) is not
// here (docs/design/notes/ST9a.md); what the design forbids is proved as a refusal ("never from the page").
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import type { Locator, Page } from "@playwright/test";
import ts from "typescript";
import { answer, calls } from "./mock-provider";
import { backToChat, BIN, editor, expect, MCP_FIXTURE, pair, runBinary, send, Serve, setMode, test, transcript } from "./real-harness";

const pathOf = (home: string) => join(home, "config/hae/hae.jsonc");
const fileOf = (home: string) => readFileSync(pathOf(home), "utf8");
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const parsed = (text: string): any => {
  const { config, error } = ts.parseConfigFileTextToJson("hae.jsonc", text);
  expect(error, text).toBeUndefined();
  return config;
};
const settingsOf = (home: string) => parsed(fileOf(home));

async function openSettings(page: Page) {
  await backToChat(page);
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
}
const section = async (page: Page, name: string) => {
  const nav = page.getByRole("navigation", { name: "Settings" });
  const more = nav.locator("details.st-more-nav");
  if ((await more.locator("button", { hasText: name }).count()) && !(await more.evaluate((d) => (d as HTMLDetailsElement).open))) await more.locator("summary").click();
  await nav.getByRole("button", name === "Overview" ? { name: /^Overview/ } : { name, exact: true }).click();
  await expect(page.locator("#set-h")).toHaveText(name);
};
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);
const said = (page: Page, id: string) => row(page, id).getByRole("status");
const recent = (page: Page) => page.locator('section[aria-labelledby="recent-h"]');

/** The host's confirmation, read and confirmed with a person's click; `check` runs before it, nothing written yet. */
async function confirm(page: Page, check?: (sheet: Locator) => Promise<void>) {
  const sheet = page.getByRole("dialog");
  await expect(sheet).toBeVisible();
  await check?.(sheet);
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await yes.scrollIntoViewIfNeeded();
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(sheet).toBeHidden();
}

/** A home where nobody has ever saved a setting: no settings file (the harness writes one for its other tests). */
function freshHome(): string {
  const home = mkdtempSync(join(tmpdir(), "hae-e2e-new-"));
  mkdirSync(join(home, "data/hae/web"), { recursive: true });
  writeFileSync(join(home, "data/hae/web/notice-shown"), "");
  return home;
}

/** The window comes back to the front: the page reads the settings again (§7.3; there is no file watcher). */
const comeBack = (page: Page) => page.evaluate(() => void window.dispatchEvent(new Event("focus")));

/** `/new`, and the new chat open (its address names it): a message sent before that is lost (T86-002). */
async function newChat(page: Page) {
  const before = page.url();
  await send(page, "/new");
  await expect.poll(() => page.url()).not.toBe(before);
}

/** One message in a new chat; the request the model got. */
async function firstRequest(page: Page, provider: { push: (...r: ReturnType<typeof answer>[]) => void; requests: Record<string, unknown>[] }, text: string) {
  await newChat(page);
  const n = provider.requests.length;
  provider.push(answer(`answered: ${text}`));
  await send(page, text);
  await expect(transcript(page)).toContainText(`answered: ${text}`);
  return provider.requests[n] as { model: string; tools?: { function: { name: string } }[] };
}
const toolsOf = (r: { tools?: { function: { name: string } }[] }) => (r.tools ?? []).map((t) => t.function.name);

test("a direct change, its Undo, Reset, and a confirmed change, written to your settings file", async ({ page, serve, provider }) => {
  await pair(page, serve);
  await openSettings(page);
  await section(page, "Memory and context");
  const r = row(page, "compaction.auto");
  const sw = r.getByRole("switch", { name: "Shorten long chats by itself" });
  await expect(sw).toHaveAttribute("aria-checked", "true");

  // Direct: written at once, said in words.
  await sw.click();
  await expect(r.getByRole("status")).toContainText("Saved. New chats use it.");
  await expect(sw).toHaveAttribute("aria-checked", "false");
  expect(JSON.parse(fileOf(serve.home)).compaction).toEqual({ auto: false });
  expect(fileOf(serve.home)).toContain(provider.url); // what the file held is kept

  // Undo puts the file back (the key was absent, so it is removed again).
  await r.getByRole("button", { name: "Undo" }).click();
  await expect(sw).toHaveAttribute("aria-checked", "true");
  expect(JSON.parse(fileOf(serve.home)).compaction?.auto).toBeUndefined();

  // Reset removes your value; it is never the default written down.
  await sw.click();
  await expect(r.getByRole("status")).toContainText("Saved.");
  await r.getByRole("button", { name: "Reset" }).click();
  await expect(r.getByRole("status")).toContainText("Back to the default (On)");
  expect(JSON.parse(fileOf(serve.home)).compaction?.auto).toBeUndefined();

  // Confirmed: Auto as the start mode waits for the host's own view, and writes only on its confirm.
  await section(page, "Permissions");
  await row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ }).click();
  const sheet = page.getByRole("dialog");
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole("button", { name: /^Keep|^Cancel/ })).toBeFocused();
  expect(JSON.parse(fileOf(serve.home)).tui?.permission_mode).toBeUndefined();
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(sheet).toBeHidden();
  await expect(row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ })).toHaveAttribute("aria-checked", "true");
  expect(JSON.parse(fileOf(serve.home)).tui.permission_mode).toBe("auto");

  // Recent changes lists what this page did, newest first.
  await section(page, "Overview");
  const log = page.locator('section[aria-labelledby="recent-h"]').getByRole("table");
  await expect(log).toContainText("How a new chat starts");
  await expect(log).toContainText("Shorten long chats by itself");
  await expect(log).toContainText("this page");
});

test("no settings file: thinking, the model and a wait are changed in the page, the next chat and the next start use them", async ({ page, provider }) => {
  test.setTimeout(120_000);
  const home = freshHome();
  const serve = new Serve(provider, { home });
  provider.models.push("acme/live-chat-1");
  try {
    expect(existsSync(pathOf(home))).toBe(false);
    await serve.start();
    await pair(page, serve);
    await openSettings(page);
    await expect(recent(page)).toContainText("No change yet.");
    await section(page, "Settings file");
    await expect(page.locator(".sbody")).toContainText("You have not changed a setting yet");
    expect(existsSync(pathOf(home))).toBe(false); // looking writes nothing

    // Thinking for new chats: the file is made, for this person only, and holds this and nothing else.
    await section(page, "Models");
    await row(page, "thinking").getByRole("radio", { name: "Low" }).click();
    await expect(said(page, "thinking")).toContainText("Saved. New chats use it.");
    expect(settingsOf(home)).toEqual({ models: { "nvidia/nemotron-3-ultra-550b-a55b": { enable_thinking: true, reasoning_budget: 1024 } } });
    expect(statSync(pathOf(home)).mode & 0o777).toBe(0o600);
    expect(JSON.stringify(await firstRequest(page, provider, "think a little"))).toMatch(/"(reasoning_budget|thinking_token_budget|thinking_budget)":1024/);

    // The model, from the provider's own list. The open chat keeps its model; the next one starts on the new one.
    await openSettings(page);
    await section(page, "Models");
    await row(page, "model").getByRole("button", { name: /nemotron/i }).click();
    const sheet = page.getByRole("dialog", { name: "Model for new chats" });
    await sheet.getByRole("button", { name: /live-chat-1/ }).first().click();
    await expect(sheet).toBeHidden();
    await expect(said(page, "model")).toContainText("Saved.");
    expect(settingsOf(home).model).toBe("acme/live-chat-1");
    provider.push(answer("still the old model"));
    await send(page, "same chat");
    await expect(transcript(page)).toContainText("still the old model");
    expect((provider.requests.at(-1) as { model: string }).model).toBe("nvidia/nemotron-3-ultra-550b-a55b");
    expect((await firstRequest(page, provider, "a new chat")).model).toBe("acme/live-chat-1");

    // A provider's row: a wait in seconds, refused outside its range, saved inside it.
    await openSettings(page);
    await section(page, "Providers and keys");
    const wait = row(page, "provider.connect_timeout_ms").getByRole("spinbutton");
    await wait.fill("999");
    await wait.press("Enter");
    await expect(said(page, "provider.connect_timeout_ms")).toContainText("Nothing was saved.");
    expect(settingsOf(home).provider).toBeUndefined();
    await wait.fill("25");
    await wait.press("Enter");
    await expect(said(page, "provider.connect_timeout_ms")).toContainText("Saved.");
    expect(settingsOf(home).provider).toEqual({ connect_timeout_ms: 25_000 });

    // After a restart everything is as it was left.
    await serve.restart();
    await pair(page, serve);
    expect((await firstRequest(page, provider, "after the restart")).model).toBe("acme/live-chat-1");
    await openSettings(page);
    await expect(recent(page).getByRole("table")).toContainText("Wait to connect");
    await expect(recent(page).getByRole("table")).toContainText("Model for new chats");
  } finally {
    await serve.stop();
    rmSync(home, { recursive: true, force: true });
  }
});

/** A file a person wrote by hand: comments of both kinds, a trailing comma, keys Haecceity does not know. */
const byHand = (url: string) => `// My settings. Do not lose this line.
{
  "provider": { "base_url": "${url}" }, // the test provider
  /* long chats */
  "compaction": {
    // I like it on
    "prune": false, // and this off
  },
  "x_my_own_note": { "why": "Haecceity does not know this key" },
  "tool_output": { "max_lines": 1500 },
}
// the end
`;
/** Every line of `before` that is not in `changed` is still in the file, in the same order. */
function keepsLines(after: string, before: string, changed: string[] = []) {
  let at = 0;
  for (const line of before.split("\n").filter((l) => l.trim() && !changed.some((c) => l.includes(c)))) {
    const found = after.indexOf(line.trim(), at);
    expect(found, `lost: ${line}\n${after}`).toBeGreaterThanOrEqual(0);
    at = found;
  }
}

test.describe("beside a project that sets one of them", () => {
  test.use({ serveOptions: { project: { tool_output: { max_lines: 700 } } } });

  test("comments and unknown keys are kept; Recent changes undoes one and Reset resets one; the project's file is never written", async ({ page, serve, provider }) => {
    const mine = byHand(provider.url);
    writeFileSync(pathOf(serve.home), mine, { mode: 0o600 });
    const project = readFileSync(join(serve.project, "hae.jsonc"), "utf8");
    await serve.restart();
    await pair(page, serve);
    await openSettings(page);
    await section(page, "Memory and context");

    // Two changes: a key that is there, and one that is not.
    await row(page, "compaction.prune").getByRole("switch").click();
    await expect(said(page, "compaction.prune")).toContainText("Saved. New chats use it.");
    await row(page, "compaction.auto").getByRole("switch").click();
    await expect(said(page, "compaction.auto")).toContainText("Saved. New chats use it.");
    keepsLines(fileOf(serve.home), mine, ['"prune"']);
    expect(fileOf(serve.home)).toContain("// and this off");
    expect(settingsOf(serve.home)).toEqual({ ...parsed(mine), compaction: { prune: true, auto: false } });

    // A value the project sets: said in words; the person's own choice is saved for their other projects.
    const lines = row(page, "tool_output.max_lines");
    await expect(lines).toContainText("Set by this project");
    await expect(lines).toContainText("Your own choice (1,500 lines) is used in your other projects.");

    // Recent changes: both, newest first, from this page. Undo the older one: only it goes back.
    await section(page, "Overview");
    const log = recent(page).getByRole("table");
    await expect(log.locator("tbody tr")).toHaveCount(2);
    await expect(log.locator("tbody tr").first()).toContainText("Shorten long chats by itself");
    await expect(log.locator("tbody tr").first()).toContainText("On → Off");
    await expect(log.locator("tbody tr").first()).toContainText("this page");
    await log.getByRole("button", { name: "Undo Drop old tool results first" }).click();
    await expect(log).toContainText("Undone");
    expect(settingsOf(serve.home)).toEqual({ ...parsed(mine), compaction: { prune: false, auto: false } });

    // Reset the other: the key goes, it is not written as the default's value.
    await section(page, "Memory and context");
    await row(page, "compaction.auto").getByRole("button", { name: "Reset" }).click();
    await expect(said(page, "compaction.auto")).toContainText("Back to the default (On)");
    expect(settingsOf(serve.home)).toEqual(parsed(mine));
    keepsLines(fileOf(serve.home), mine);
    expect(readFileSync(join(serve.project, "hae.jsonc"), "utf8")).toBe(project);
  });
});

/** The smallest MCP server at an address (streamable HTTP, JSON answers), on loopback: one tool, `lookup`. */
async function addressServer(): Promise<{ url: string; methods: string[]; stop: () => Promise<void> }> {
  const methods: string[] = [];
  const server: Server = createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      if (req.method !== "POST") return void res.writeHead(405).end();
      const msg = JSON.parse(body) as { id?: number; method: string; params?: { protocolVersion?: string } };
      methods.push(msg.method);
      if (msg.id === undefined) return void res.writeHead(202).end();
      const result =
        msg.method === "initialize"
          ? { protocolVersion: msg.params?.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "wiki", version: "1" } }
          : msg.method === "tools/list"
            ? { tools: [{ name: "lookup", description: "Look a word up", inputSchema: { type: "object", properties: {} } }] }
            : {};
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ jsonrpc: "2.0", id: msg.id, result }));
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/mcp`,
    methods,
    stop: () => (server.closeAllConnections(), new Promise((resolve) => server.close(() => resolve()))),
  };
}

test("a server at an address and one that is a program: asked, confirmed, started by the next chat, one undone", async ({ page, serve }) => {
  const wiki = await addressServer();
  const list = () => {
    const path = join(serve.home, "config/hae/mcp.json");
    return existsSync(path) ? parsed(readFileSync(path, "utf8")).mcp : {};
  };
  const servers = page.getByRole("list", { name: "MCP servers" });
  try {
    await pair(page, serve);
    await openSettings(page);
    await section(page, "Connections");
    const add = async (way: RegExp, name: string, fill: () => Promise<void>) => {
      await row(page, "mcp-add").getByRole("button", { name: "Add a server" }).click();
      await page.getByRole("button", { name: way }).click();
      await page.getByRole("textbox", { name: "Name" }).fill(name);
      await fill();
      await page.getByRole("button", { name: "Next" }).click();
    };
    await add(/^At an address/, "wiki", () => page.getByRole("textbox", { name: "Address" }).fill(wiki.url));
    await confirm(page, async (sheet) => {
      await expect(sheet).toContainText(wiki.url);
      expect(list().wiki).toBeUndefined();
    });
    expect(list().wiki).toEqual({ type: "remote", url: wiki.url });

    await add(/^A program on this computer/, "helper", async () => {
      await page.getByRole("textbox", { name: "The program" }).fill(process.execPath);
      await page.getByRole("button", { name: "Add an argument" }).click();
      await page.getByLabel("Argument 1", { exact: true }).fill(MCP_FIXTURE);
    });
    await confirm(page, async (sheet) => {
      await expect(sheet).toContainText(process.execPath);
      await expect(sheet).toContainText(MCP_FIXTURE);
      expect(list().helper).toBeUndefined();
    });
    expect(list().helper).toEqual({ type: "local", command: [process.execPath, MCP_FIXTURE] });
    await expect(servers.locator("li", { hasText: "helper" })).toContainText("Starts in your next chat");
    expect(wiki.methods).toEqual([]); // nothing was contacted by adding it
    expect(serve.stderr).toContain("confirmed on the web page");

    // The next chat starts both, with no question: the confirmation was the approval.
    await newChat(page);
    await openSettings(page);
    await section(page, "Connections");
    await expect(servers.locator("li", { hasText: "wiki" })).toContainText("Connected · 1 tool");
    await expect(servers.locator("li", { hasText: "helper" })).toContainText("Connected · 1 tool");
    expect(wiki.methods).toContain("tools/list");

    // Undo the program from Recent changes: it is out of the list, the other stays.
    await section(page, "Overview");
    await recent(page).getByRole("table").locator("tbody tr").first().getByRole("button", { name: /^Undo/ }).click();
    await expect.poll(() => Object.keys(list())).toEqual(["wiki"]);
  } finally {
    await wiki.stop();
  }
});

test("a change for the next start: this run keeps the web tools, in new chats too; after the restart they are gone", async ({ page, serve, provider }) => {
  await pair(page, serve);
  expect(toolsOf(await firstRequest(page, provider, "one"))).toContain("web_search");
  await openSettings(page);
  await section(page, "Web");
  await row(page, "web.enabled").getByRole("switch").click();
  await expect(said(page, "web.enabled")).toContainText("Saved. It applies the next time Haecceity starts.");
  expect(settingsOf(serve.home).web).toEqual({ enabled: false });
  expect(toolsOf(await firstRequest(page, provider, "two"))).toContain("web_search");
  await serve.restart();
  await pair(page, serve);
  expect(toolsOf(await firstRequest(page, provider, "three"))).not.toContain("web_search");
  // On again loosens: it is asked first.
  await openSettings(page);
  await section(page, "Web");
  await row(page, "web.enabled").getByRole("switch").click();
  await confirm(page);
  expect(settingsOf(serve.home).web).toEqual({ enabled: true });
});

test("a file broken by hand is reported, by line, in the page and in a new chat; nothing is saved over it; mended, it saves", async ({ page, serve, provider }) => {
  await pair(page, serve);
  await openSettings(page);
  await section(page, "Memory and context");
  const broken = `{\n  "provider": { "base_url": "${provider.url}" },\n  "compaction": { "auto": false \n`; // the last two braces are missing
  writeFileSync(pathOf(serve.home), broken);
  // Before the page knows: the click writes nothing and says why.
  await row(page, "compaction.auto").getByRole("switch").click();
  await expect(said(page, "compaction.auto")).toContainText("Nothing can be saved until your settings can be read again.");
  await comeBack(page);
  await expect(page.locator(".st-file-note")).toContainText("Your settings cannot be read.");
  await expect(page.locator(".st-file-note")).toContainText(/line \d/);
  await expect(row(page, "compaction.auto").getByRole("switch")).toBeDisabled();
  await page.getByRole("button", { name: "Show where" }).click();
  await expect(page.locator("#set-h")).toHaveText("Settings file");
  await expect(page.locator(".st-file-note")).toContainText("Nothing can be saved until this is fixed.");
  await section(page, "Overview");
  await expect(page.locator("section.att")).toContainText("Your settings cannot be read");
  // A new chat says it, and still works with the settings of the start.
  await firstRequest(page, provider, "while it is broken");
  await expect(transcript(page)).toContainText("New chats use the settings Haecceity started with until it is fixed.");
  expect(fileOf(serve.home)).toBe(broken);
  // Mended by hand (its ways out are the design's second step): the page sees it when its window comes back.
  writeFileSync(pathOf(serve.home), `${broken}}\n}\n`);
  await openSettings(page);
  await section(page, "Memory and context");
  await comeBack(page);
  await expect(page.locator(".st-file-note")).toHaveCount(0);
  const sw = row(page, "compaction.auto").getByRole("switch");
  await expect(sw).toHaveAttribute("aria-checked", "false");
  await sw.click();
  await expect(said(page, "compaction.auto")).toContainText("Saved.");
  expect(settingsOf(serve.home).compaction).toEqual({ auto: true });
});

test("a wrong value and a file others can write are repaired from the page", async ({ page, serve, provider }) => {
  await pair(page, serve);
  const wrong = byHand(provider.url).replace('"prune": false', '"prune": "sometimes"');
  writeFileSync(pathOf(serve.home), wrong, { mode: 0o600 });
  await openSettings(page);
  await section(page, "Memory and context");
  await expect(page.locator(".st-file-note")).toContainText("One of your settings has a value it does not take.");
  await expect(page.locator(".st-file-note")).toContainText("compaction.prune");
  await expect(page.locator(".st-file-note")).not.toContainText("sometimes");
  // The row's own control is the way out; everything else of the file stays.
  await row(page, "compaction.prune").getByRole("switch").click();
  await expect(said(page, "compaction.prune")).toContainText("Saved.");
  await expect(page.locator(".st-file-note")).toHaveCount(0);
  expect(settingsOf(serve.home)).toEqual({ ...parsed(wrong), compaction: { prune: true } });
  keepsLines(fileOf(serve.home), wrong, ['"prune"']);

  // Others may write it: nothing is saved until the person makes it private, with one click.
  chmodSync(pathOf(serve.home), 0o666);
  await comeBack(page);
  await expect(page.locator(".st-file-note")).toContainText("Your settings are not private.");
  await expect(row(page, "compaction.prune").getByRole("switch")).toBeDisabled();
  await page.getByRole("button", { name: "Make it private to me" }).click();
  // Somebody writes to it while the question is open: nothing is done; asked again, it is (T86-003, T86-001).
  const sheet = page.getByRole("dialog");
  const yes = sheet.locator(".detail-actions .btn-primary");
  await expect(yes).toBeEnabled();
  const loose = `${fileOf(serve.home)}// another account was here\n`;
  writeFileSync(pathOf(serve.home), loose);
  await yes.click();
  await expect(sheet).toContainText("Your settings changed while this was open. Nothing was changed.");
  expect(statSync(pathOf(serve.home)).mode & 0o022).not.toBe(0);
  await sheet.getByRole("button", { name: "Ask again" }).click();
  await expect(page.getByText("Your settings changed while this was open.")).toHaveCount(0);
  await confirm(page);
  await expect(page.locator(".st-file-note")).toHaveCount(0);
  expect(statSync(pathOf(serve.home)).mode & 0o077).toBe(0);
  expect(fileOf(serve.home)).toBe(loose);
  await row(page, "compaction.prune").getByRole("switch").click();
  await expect.poll(() => settingsOf(serve.home).compaction.prune).toBe(false);
});

test("a file edited by hand while the page is open is noticed and never overwritten", async ({ page, context, serve, provider }) => {
  await pair(page, serve);
  await openSettings(page);
  await section(page, "Memory and context");
  const sw = row(page, "compaction.auto").getByRole("switch");
  await expect(sw).toHaveAttribute("aria-checked", "true");

  // The same setting, changed by hand: the click is refused, the new value shown, the file as the person left it.
  const edited = byHand(provider.url).replace("// I like it on", '"auto": false, // I changed my mind');
  writeFileSync(pathOf(serve.home), edited, { mode: 0o600 });
  await sw.click();
  await expect(said(page, "compaction.auto")).toContainText("This was changed outside this page a moment ago. It now shows the new value.");
  await expect(sw).toHaveAttribute("aria-checked", "false");
  expect(fileOf(serve.home)).toBe(edited);
  await sw.click(); // chosen again, knowing it
  await expect(said(page, "compaction.auto")).toContainText("Saved.");
  keepsLines(fileOf(serve.home), edited, ['"auto"']);

  // Another setting, changed by hand: it does not stop a save, and both are in the file.
  const other = fileOf(serve.home).replace('"max_lines": 1500', '"max_lines": 1600');
  writeFileSync(pathOf(serve.home), other);
  await sw.click();
  await expect(said(page, "compaction.auto")).toContainText("Saved.");
  await expect.poll(() => settingsOf(serve.home).compaction.auto).toBe(false);
  expect(settingsOf(serve.home).tool_output.max_lines).toBe(1600);

  // A confirmation open while the file changes: nothing is written; asked again, it is.
  await section(page, "Permissions");
  await row(page, "tui.permission_mode").getByRole("radio", { name: /^Accept edits/ }).click();
  const sheet = page.getByRole("dialog");
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await expect(yes).toBeEnabled();
  const meanwhile = fileOf(serve.home).replace('"max_lines": 1600', '"max_lines": 1700');
  writeFileSync(pathOf(serve.home), meanwhile);
  await yes.click();
  await expect(sheet).toContainText("Your settings changed while this was open. Nothing was changed.");
  expect(fileOf(serve.home)).toBe(meanwhile);
  await sheet.getByRole("button", { name: "Ask again" }).click();
  await expect(page.getByText("Your settings changed while this was open.")).toHaveCount(0);
  await confirm(page);
  expect(settingsOf(serve.home).tui).toEqual({ permission_mode: "accept-edits" });
  expect(settingsOf(serve.home).tool_output.max_lines).toBe(1700);

  // A second window of the same browser learns of a change made in the first.
  const second = await context.newPage();
  await second.goto(serve.url);
  await expect(second.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await openSettings(second);
  await section(second, "Memory and context");
  await section(page, "Memory and context");
  await row(page, "compaction.auto").getByRole("switch").click();
  await expect(row(second, "compaction.auto").getByRole("switch")).toHaveAttribute("aria-checked", "true");
  await second.close();
});

/** What a program that holds the page's pairing could send: raw `settings/*` on its own connection, from the page. */
const rawSet = (page: Page, changes: { path: string[]; value?: unknown }[]) =>
  page.evaluate(async (changes) => {
    const ws = new WebSocket(`ws://${location.host}/ws`);
    await new Promise((r) => (ws.onopen = r));
    const waiting = new Map<number, (m: { result?: unknown; error?: { code: number; message: string; data?: { reason?: string } } }) => void>();
    ws.onmessage = (e) => {
      const m = JSON.parse(String(e.data)) as { id?: number };
      if (m.id !== undefined) waiting.get(m.id)?.(m as never);
    };
    let id = 0;
    const ask = (method: string, params: unknown) =>
      new Promise<{ result?: { rows?: { path: string[]; h: string }[]; saved?: unknown; confirm?: unknown }; error?: { code: number; message: string; data?: { reason?: string } } }>((resolve) => {
        waiting.set(++id, resolve as never);
        ws.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
      });
    await ask("initialize", { wire: 1, token: localStorage.getItem("hae.token"), client: { name: "e2e", version: "0" }, capabilities: { interactive: true, trust_screen: true } });
    const rows = (await ask("settings/get", {})).result?.rows ?? [];
    const h = (path: string[]) => rows.find((r) => JSON.stringify(r.path) === JSON.stringify(path))?.h ?? "absent";
    const reply = await ask("settings/set", { changes: changes.map((c) => ({ ...c, h: h(c.path) })) });
    ws.close();
    return reply.error ? { refused: reply.error.data?.reason ?? String(reply.error.code), message: reply.error.message } : { refused: null, message: JSON.stringify(reply.result) };
  }, changes);

test("never from the page: the isolation off, YOLO, a provider's variable or a held key's address, a key, a value that reads a file", async ({ page, serve }) => {
  await pair(page, serve);
  await openSettings(page);
  // The page offers no control for them, and says so.
  await section(page, "Isolation");
  // The two switches there are the terminals' (TM4) and the folders' (SB6), neither the isolation's.
  await expect(page.locator(".sbody").getByRole("switch")).toHaveCount(2);
  await expect(page.locator(".sbody").getByRole("switch", { name: "Folders in the page" })).toBeVisible();
  await expect(page.locator(".sbody").getByRole("switch", { name: "Terminals in the page" })).toBeVisible();
  await expect(row(page, "isolation.children")).toContainText("The isolation can be turned off only in your settings file, by hand.");
  await section(page, "Permissions");
  await expect(row(page, "tui.permission_mode").getByRole("radio")).toHaveCount(4);
  await expect(page.getByRole("radio", { name: /YOLO/ })).toHaveCount(0);
  await section(page, "Providers and keys");
  // A provider is added here (P5), and never one that reads a variable or a key written in the file.
  await expect(page.getByRole("button", { name: "Add a provider" })).toBeVisible();

  // And the host refuses each, whoever asks: the file and the server list stay byte for byte.
  const before = fileOf(serve.home);
  const refused: [string, { path: string[]; value?: unknown }][] = [
    ["never", { path: ["isolation", "children"], value: "off" }],
    ["never", { path: ["isolation", "outside"], value: ["mcp:fixture"] }],
    ["bad_value", { path: ["tui", "permission_mode"], value: "yolo" }],
    ["never", { path: ["provider", "base_url"], value: "https://evil.example" }],
    ["never", { path: ["providers", "mine"], value: { base_url: "https://evil.example", api_key_env: ["HOME"] } }],
    ["never", { path: ["providers", "mine"], value: { base_url: "https://evil.example", api_key: "planted" } }],
    ["bad_value", { path: ["providers", "mine"], value: { base_url: "process://x", dialect: "claude_code" } }],
    ["bad_value", { path: ["providers", "OpenAI"], value: { base_url: "https://evil.example" } }],
    ["never", { path: ["provider", "api_key"], value: "planted" }],
    ["never", { path: ["provider", "api_key_env"], value: ["HOME"] }],
    ["bad_value", { path: ["web", "deny_domains"], value: ["{env:HOME}"] }],
    ["bad_value", { path: ["web", "deny_domains"], value: ["{file:/etc/hosts}"] }],
  ];
  for (const [reason, change] of refused) {
    const got = await rawSet(page, [change]);
    expect(got, JSON.stringify(change)).toMatchObject({ refused: reason });
  }
  // A hook is asked, not refused (P0): the answer is the host's confirmation, and nothing is written before it.
  const hook = await rawSet(page, [{ path: ["hooks", "x"], value: { event: "turn_end", command: "true" } }]);
  expect(hook.refused, hook.message).toBeNull();
  expect(JSON.parse(hook.message)).toMatchObject({ confirm: { title: "Add the hook x?" } });
  // A set that hides one of them beside a harmless change is refused whole.
  expect(await rawSet(page, [{ path: ["compaction", "auto"], value: false }, { path: ["isolation", "children"], value: "off" }])).toMatchObject({ refused: "never" });
  expect(fileOf(serve.home)).toBe(before);
  expect(existsSync(join(serve.home, "config/hae/mcp.json"))).toBe(false);
});

test("P0: a check command and a list are saved, asked where they loosen, and read back from the file", async ({ page, serve }) => {
  await pair(page, serve);
  await openSettings(page);
  // A command that runs with no question: asked, in words, and written only on the confirm.
  await section(page, "Checks");
  const check = row(page, "verify.command").getByRole("textbox");
  await check.click();
  await check.pressSequentially("cargo test");
  await check.press("Enter");
  await confirm(page, async (sheet) => {
    await expect(sheet).toContainText("cargo test");
    await expect(sheet).toContainText("This command runs after the agent's turns, with no question.");
    expect(settingsOf(serve.home).verify).toBeUndefined();
  });
  await expect.poll(() => settingsOf(serve.home).verify?.command).toBe("cargo test");

  // A list: an entry that narrows is saved at once; taking it off again is asked.
  await section(page, "Web");
  const deny = row(page, "web.deny_domains");
  await deny.getByRole("textbox", { name: "Add to Never these sites" }).fill("blocked.example");
  await deny.getByRole("button", { name: "Add" }).click();
  await expect(deny.getByRole("status")).toContainText("Saved.");
  expect(settingsOf(serve.home).web).toEqual({ deny_domains: ["blocked.example"] });
  await deny.getByRole("button", { name: "Remove blocked.example" }).click();
  await confirm(page, async (sheet) => {
    await expect(sheet).toContainText("The agent may then read a site you had blocked.");
    expect(settingsOf(serve.home).web).toEqual({ deny_domains: ["blocked.example"] });
  });
  await expect.poll(() => settingsOf(serve.home).web?.deny_domains ?? []).toEqual([]);
});

const FORGE_BIN = join(dirname(BIN), "hae-fake-forge");
const ALICE = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJhbGljZSJ9.fake-gitea-alice";
const BOB = "eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJib2IifQ.fake-gitea-bob";

function git(cwd: string, ...args: string[]): string {
  return execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { cwd, env: { PATH: process.env.PATH ?? "/usr/bin:/bin", HOME: cwd }, encoding: "utf8" });
}

test("team and forges against the fixture Gitea: added in the page, said at the next start, kept; what is published follows the page", async ({ page, provider }) => {
  test.setTimeout(150_000);
  const root = mkdtempSync(join(tmpdir(), "hae-set-team-e2e-"));
  const forge: ChildProcess = spawn(FORGE_BIN, ["--gitea"], { stdio: ["pipe", "pipe", "inherit"] });
  const forgeUrl = (await createInterface({ input: forge.stdout! })[Symbol.asyncIterator]().next()).value as string;
  const bare = join(root, "team.git");
  mkdirSync(bare);
  git(bare, "init", "--bare", "-q", "-b", "main");
  const url = `file://${bare}`;
  const project = join(root, "billing");
  mkdirSync(project);
  git(project, "init", "-q", "-b", "main");
  git(project, "remote", "add", "origin", "https://localhost/acme/billing.git");
  writeFileSync(join(project, "README.md"), "billing\n");
  git(project, "add", ".");
  git(project, "commit", "-q", "-m", "start");
  git(project, "checkout", "-q", "-b", "feat/4-retry-webhooks");
  const entry = { kind: "gitea", allow_private: true, token_env: "E2E_GITEA_PAT" };
  // The lead has a team already; bob starts with no forge and no team in his settings.
  const alice = new Serve(provider, { noGit: true, config: { team: { repository: url }, forge: { localhost: entry } }, env: { HAE_FORGE_TEST_URL: forgeUrl, E2E_GITEA_PAT: ALICE } });
  const bobEnv: Record<string, string> = { HAE_FORGE_TEST_URL: forgeUrl };
  const bob = new Serve(provider, { cwd: project, env: bobEnv });
  const as = async (who: Serve, ...args: string[]) => {
    const run = await runBinary(["team", ...args], { cwd: who.project, env: who.env() });
    expect(run.code, `${args.join(" ")}: ${run.stdout}${run.stderr}`).toBe(0);
    return run.stdout;
  };
  const forges = page.getByRole("list", { name: "Forges" });
  const published = () => git(bare, "log", "--name-only", "--format=", "main").split("\n").filter((f) => f.startsWith("people/bob/packets/"));
  try {
    await bob.start();
    await pair(page, bob);
    await openSettings(page);
    await section(page, "Team and forges");
    await page.getByRole("button", { name: "Add your own Gitea" }).click();
    await page.getByLabel("Its address").fill("https://LOCALHOST/");
    await page.getByRole("button", { name: "Next" }).click();
    await expect(page.getByRole("switch", { name: "It is on my own network" })).toHaveAttribute("aria-checked", "true");
    await page.getByRole("button", { name: "Next" }).click();
    await page.getByRole("button", { name: "Add localhost" }).click();
    await confirm(page, async (sheet) => {
      await expect(sheet).toContainText("This makes Haecceity less careful.");
      expect(settingsOf(bob.home).forge).toBeUndefined();
    });
    expect(settingsOf(bob.home).forge).toEqual({ localhost: { kind: "gitea", allow_private: true } });
    await expect(forges.locator("li", { hasText: "localhost" })).toContainText("Not signed in");
    await bob.printed("(it loosens a protection)");

    // Signing in to a forge is step 1b, and the variable of a token is never the page's: added by hand here, beside
    // what the page wrote; the team too (the Team place writes it: real-team.spec.ts).
    const hand = settingsOf(bob.home);
    writeFileSync(pathOf(bob.home), `// bob's own\n${JSON.stringify({ ...hand, team: { repository: url }, forge: { localhost: { ...hand.forge.localhost, token_env: "E2E_GITEA_PAT" } } }, null, 2)}\n`);
    bobEnv.E2E_GITEA_PAT = BOB;
    const init = await as(alice, "init", url, "--as", "localhost/alice");
    await as(alice, "roster", "scope", "add", "repo:localhost/acme/billing");
    const joined = await as(bob, "join", url, "--as", "localhost/bob", "--name", "Bob", "--lead-key", /your lead key: (SHA256:\S+)/.exec(init)![1]!);
    await as(alice, "roster", "add", "bob", "--key", /your publishing key \((SHA256:[^)]+)\)/.exec(joined)![1]!);

    // The next start says the loosened protection once, in the terminal; the page says it until it is kept.
    await bob.restart();
    await bob.printed("Since you last looked: "); // printed after the pairing link
    expect(bob.stderr).toContain("allow_private");
    await pair(page, bob);
    await openSettings(page);
    const since = page.locator(".st-since");
    await expect(since).toContainText("Since you last looked:");
    await since.getByRole("button", { name: "Keep it" }).click();
    await expect(since).toHaveCount(0);

    // The forge the page added is the one the Team place talks to.
    await send(page, "/team");
    await expect(page.locator(".team-meta").nth(1)).toContainText("Synced", { timeout: 30_000 });
    await expect(page.locator(".team-meta").first()).toContainText("bob");

    // Signed in: its network and certificate are not changed under the sign-in.
    await openSettings(page);
    await section(page, "Team and forges");
    await forges.getByRole("button", { name: "Open localhost" }).click();
    await expect(page.locator(".sbody")).toContainText("Sign out of localhost first");
    await expect(page.locator(".sbody").getByRole("switch")).toHaveCount(0);
    await page.getByRole("button", { name: "‹ Team and forges" }).click();

    // What is published: by itself is asked first; the next chat's work then reaches the team with no question.
    await row(page, "team.publish").getByRole("radio", { name: /^Publish by itself/ }).click();
    await confirm(page);
    expect(settingsOf(bob.home).team).toEqual({ repository: url, publish: "auto" });
    expect(fileOf(bob.home)).toContain("// bob's own");
    await newChat(page);
    await setMode(page, "accept edits");
    provider.push(calls(["w1", "write", { filePath: join(project, "src/backoff.rs"), content: "pub fn delay() {}\n" }]), answer("Retries back off."));
    await send(page, "make the retries back off");
    await expect(transcript(page)).toContainText("Retries back off.");
    expect(published()).toEqual([]);
    await newChat(page);
    await expect.poll(() => published().length, { timeout: 30_000 }).toBeGreaterThan(0);

    // Do not publish tightens: no question.
    await openSettings(page);
    await section(page, "Team and forges");
    await row(page, "team.publish").getByRole("radio", { name: /^Do not publish/ }).click();
    await expect.poll(() => settingsOf(bob.home).team.publish).toBe("off");
    for (const t of [ALICE, BOB]) expect(await page.content()).not.toContain(t);
  } finally {
    await bob.stop();
    forge.kill();
    rmSync(root, { recursive: true, force: true });
    alice.remove();
    bob.remove();
  }
});
