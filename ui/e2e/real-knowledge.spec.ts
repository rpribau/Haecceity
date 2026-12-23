// UID-W6: the knowledge explorer against the real binary (UI-DESIGN-2 §9). A real `hae serve` on the knowledge
// crate's fixture project, its store built by `hae knowledge build`; a turn with a tool call and the model tier
// (answered by the mock provider, no real model) adds a topic and a fact. From the turn's outcome into the map; search
// lands on a symbol in its place; its lines open; Path… to another; Reject with Undo, then for good; what the
// session added listed. The fixture's planted key never reaches the page.
//
// "full scale" (UI-DESIGN-2-PLAN W6, acceptance 1) runs only with HAE_UI_FULLSCALE=1: it builds this
// repository's own store in a temporary data folder and walks the map, each concept, hae-core, src,
// permission.rs, a search and a path, asserting the draw budget, the script time per action, no long task, the
// breadcrumb and the heap at every step.
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, realpathSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { answer, calls } from "./mock-provider";
import { backToChat, expect, pair, runBinary, send, Serve, setMode, test, transcript } from "./real-harness";

const here = dirname(fileURLToPath(import.meta.url));
const FIXTURE = resolve(here, "../../crates/hae-knowledge/tests/fixtures/proj");
const REPO = resolve(here, "../..");

const crumbs = (page: Page) => page.getByRole("navigation", { name: "Where you are" });
const inspector = (page: Page) => page.getByRole("complementary", { name: "Selected" });
const find = (page: Page) => page.getByRole("combobox", { name: /^(Find in the map|Path from .* to…)$/ });
const outline = (page: Page) => page.getByRole("tree", { name: "Outline of the map" });

async function openExplorer(page: Page) {
  await page.getByRole("combobox", { name: "Message" }).fill("/knowledge");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main", { name: "Knowledge" })).toBeVisible();
  await expect(page.locator(".kg-status")).toContainText("drawn of");
}

/** Types into the map's search and lands on the first result. */
async function land(page: Page, words: string, first: string | RegExp) {
  await find(page).fill(words);
  await expect(page.getByRole("listbox", { name: "Results" }).getByRole("option").first()).toContainText(first);
  await find(page).press("Enter");
}

/** The tier's reply (KC3's JSON): one fact on the turn, one topic over the fixture package. */
const TIER_REPLY = JSON.stringify({
  facts: [{ label: "Readme names the crate", text: "The README describes the fixture crate.", evidence: ["turn"] }],
  topics: [{ label: "Fixture layout", text: "How the fixture is laid out.", members: ["fixture"] }],
});

test("the real store: from a turn into the map, a symbol and its lines, a path, Reject with Undo, what the session added", async ({ page, provider }) => {
  test.setTimeout(120_000);
  const serve = new Serve(provider, { noGit: true, config: { knowledge: { model: { mode: "turn_end" } } } });
  cpSync(FIXTURE, serve.project, { recursive: true });
  // The fixture's project config points a provider elsewhere; this test talks to the mock only.
  rmSync(join(serve.project, "hae.jsonc"));
  const built = await runBinary(["knowledge", "build"], { cwd: serve.project, env: serve.env() });
  expect(built.code, built.stderr).toBe(0);
  await serve.start();
  try {
    await pair(page, serve);
    // A turn that reads a file, a person present: the model tier asks the (mock) provider once.
    provider.push(calls(["c1", "read", { filePath: "README.md" }]), answer("It describes the fixture."), answer(TIER_REPLY));
    await send(page, "what does the readme say");
    await expect(transcript(page)).toContainText("It describes the fixture.");
    await provider.requested(3);

    // The outcome's "In the map" opens the explorer on the file the turn read (Design §9.7).
    const evidence = transcript(page).locator(".outcome-evidence");
    await evidence.locator("summary").click();
    await evidence.getByRole("button", { name: "README.md" }).click();
    await expect(crumbs(page)).toHaveText(/README\.md$/);
    await expect(inspector(page)).toContainText("README.md");
    await page.getByRole("button", { name: "Map", exact: true }).click();

    // What the session added: the model's topic and fact, listed on the map's overview.
    await expect(crumbs(page)).toHaveText("Map");
    const fresh = inspector(page).getByRole("region", { name: "From your sessions" });
    await expect(fresh).toContainText("Fixture layout");

    // Search lands on a symbol in its place, with the spine to the concept; its lines open over the canvas.
    await land(page, "Store open", /^open|Store::open/);
    await expect(crumbs(page)).toHaveText(/^Map›Code›.*lib\.rs›(Store::)?open$/);
    await expect(inspector(page)).toContainText("Extracted from the files");
    await page.keyboard.press("o");
    const lines = page.getByRole("dialog", { name: /^Source lines, src\/lib\.rs:\d+/ });
    await expect(lines).toContainText("pub fn open() -> Store {");
    await page.keyboard.press("Escape");
    await expect(lines).toHaveCount(0);

    // Path… to another symbol: the path reads top to bottom with each relation.
    await page.keyboard.press("p");
    await land(page, "clean", "clean");
    await expect(crumbs(page)).toHaveText("Map›Path");
    await expect(inspector(page).locator(".via").first()).toHaveText("calls");
    await page.keyboard.press("Escape");

    // Reject a model-named node: Undo brings it back; left alone for 6 s, the store forgets it.
    await land(page, "fixture layout", "Fixture layout");
    await expect(inspector(page)).toContainText("Proposed by the model");
    await inspector(page).getByRole("button", { name: "Reject", exact: true }).click();
    const undo = page.locator(".kg-undo");
    await expect(undo).toContainText("Rejected “Fixture layout”");
    await undo.getByRole("button", { name: "Undo" }).click();
    await expect(crumbs(page)).toHaveText(/Fixture layout$/);
    await inspector(page).getByRole("button", { name: "Reject", exact: true }).click();
    await expect(undo).toBeVisible();
    await expect(undo).toHaveCount(0, { timeout: 10_000 });
    await expect(outline(page)).not.toContainText("Fixture layout");
    await find(page).fill("fixture layout");
    await expect(page.getByRole("listbox", { name: "Results" })).not.toContainText("Fixture layout");
    await expect(page.locator("body")).not.toContainText("PLANTED");
  } finally {
    provider.release();
    await serve.stop();
    serve.remove();
  }
});

/** What the page drew and spent since the last call: nodes and line segments in the SVG, the slowest
 * reply-to-render, the long tasks, the heap. */
async function sample(page: Page) {
  return page.evaluate(() => {
    const w = window as unknown as { __long: number[] };
    const svg = document.querySelector(".kg-svg")!;
    const segments = [...svg.querySelectorAll("path")].reduce((n, p) => n + ((p.getAttribute("d") ?? "").match(/M/g)?.length ?? 0), 0);
    const actions = performance.getEntriesByName("kg:action").map((e) => e.duration);
    performance.clearMeasures("kg:action");
    const wire = performance.getEntriesByName("kg:wire") as PerformanceMeasure[];
    performance.clearMeasures("kg:wire");
    const long = w.__long.splice(0);
    const heap = (performance as unknown as { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize ?? 0;
    return { nodes: svg.querySelectorAll("[data-key]").length, segments, slowest: Math.max(0, ...actions), long, heap, replies: wire.length, wire: Math.max(0, ...wire.map((e) => e.duration)), slowReply: [...wire].sort((a, b) => b.duration - a.duration)[0]?.detail ?? "" };
  });
}

test("full scale: this repository's store stays within the draw budget, fast and small", async ({ page, provider }) => {
  test.skip(process.env.HAE_UI_FULLSCALE !== "1", "set HAE_UI_FULLSCALE=1: builds this repository's knowledge store");
  test.setTimeout(20 * 60_000);
  const serve = new Serve(provider, { cwd: REPO });
  // HAE_UI_FULLSCALE_STORE=<a core.sqlite>: measure a copy of an existing store of this repository (with its
  // sessions and what the model named) instead of a fresh build. The copy goes where this checkout's store lives.
  const given = process.env.HAE_UI_FULLSCALE_STORE;
  if (given) {
    const hash = createHash("sha256").update(realpathSync(REPO)).digest("hex").slice(0, 16);
    const dir = join(serve.env().XDG_DATA_HOME!, "hae", "knowledge", hash);
    mkdirSync(dir, { recursive: true });
    for (const ext of ["", "-wal"]) if (existsSync(given + ext)) cpSync(given + ext, join(dir, `core.sqlite${ext}`));
  } else {
    const built = await runBinary(["knowledge", "build"], { cwd: REPO, env: serve.env() });
    expect(built.code, built.stderr).toBe(0);
  }
  const status = await runBinary(["knowledge", "status"], { cwd: REPO, env: serve.env() });
  const nodes = Number(/nodes\s+(\d+)/.exec(status.stdout)?.[1] ?? /(\d+) nodes/.exec(status.stdout)?.[1]);
  expect(nodes, status.stdout).toBeGreaterThan(5000);
  console.log(`store: ${status.stdout.trim().replace(/\s*\n\s*/g, "; ")}`);
  await page.addInitScript(() => {
    const w = window as unknown as { __long: number[] };
    w.__long = [];
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) w.__long.push(Math.round(e.duration));
    }).observe({ type: "longtask", buffered: false });
  });
  // What the wire carried per step (the store's replies are the page's only download).
  const received: number[] = [];
  page.on("websocket", (ws) => ws.on("framereceived", (f) => received.push(typeof f.payload === "string" ? Buffer.byteLength(f.payload) : f.payload.length)));
  await serve.start();
  try {
    await pair(page, serve);
    await openExplorer(page);
    await expect(page.locator(".kg-status")).toHaveText(new RegExp(`drawn of ${nodes.toLocaleString("en-US")} in the store`));
    const steps: [string, () => Promise<void>, RegExp][] = [];
    const step = async (name: string, act: () => Promise<void>, crumb: RegExp) => {
      await page.evaluate(() => (window as unknown as { __long: number[] }).__long.splice(0));
      received.splice(0);
      await act();
      await expect(crumbs(page)).toHaveText(crumb);
      // Let the motion finish (260 ms nodes, 300 ms camera) before reading what it cost.
      await page.waitForTimeout(450);
      const s = await sample(page);
      console.log(`${name}: ${s.nodes} nodes, ${s.segments} lines, slowest action ${s.slowest.toFixed(1)} ms, long tasks [${s.long.join(", ")}], heap ${(s.heap / 1048576).toFixed(0)} MB; ${s.replies} replies, slowest store reply ${s.wire.toFixed(0)} ms (${s.slowReply}), ${(received.splice(0).reduce((n, b) => n + b, 0) / 1024).toFixed(0)} KiB received`);
      expect(s.nodes, name).toBeLessThanOrEqual(400);
      expect(s.segments, name).toBeLessThanOrEqual(600);
      expect(s.slowest, name).toBeLessThan(100);
      expect(s.long, name).toEqual([]);
      expect(s.heap, name).toBeLessThan(150 * 1048576);
      steps.push([name, act, crumb]);
    };
    const row = (name: RegExp) => outline(page).getByRole("treeitem", { name }).first().locator(":scope > .orow");
    // HAE_UI_SHOTS=<dir> (UID-W7): the audit's problem 1 on this store, in both themes, for the owner to look at.
    const shoot = async (what: string) => {
      const dir = process.env.HAE_UI_SHOTS;
      if (!dir) return;
      await page.setViewportSize({ width: 1440, height: 900 });
      for (const scheme of ["light", "dark"] as const) {
        await page.emulateMedia({ colorScheme: scheme });
        await page.waitForTimeout(450);
        await page.screenshot({ path: join(dir, `01-knowledge-real-${what}-${scheme}-1440.png`) });
      }
    };
    if (process.env.HAE_UI_SHOTS) await page.setViewportSize({ width: 1440, height: 900 });
    await step("the map", async () => {}, /^Map$/);
    await shoot("map");
    for (const c of ["Documents", "Conversations", "History", "Fixtures and examples", "Code"]) {
      await step(c, () => row(new RegExp(`^${c}`)).click(), new RegExp(`^Map›${c}$`));
    }
    await step("hae-core", () => row(/^hae-core\b/).click(), /^Map›Code›hae-core$/);
    await shoot("package");
    await step("src", () => row(/^src\b/).click(), /^Map›Code›hae-core›src$/);
    await step("permission.rs", () => row(/^permission\.rs\b/).click(), /›src›permission\.rs$/);
    await step("search mode_rules", () => land(page, "mode_rules", "mode_rules"), /›permission\.rs›mode_rules$/);
    await step(
      "a path",
      async () => {
        await page.keyboard.press("p");
        await land(page, "PermissionManager", "PermissionManager");
      },
      /^Map›Path$/,
    );
    await step("Esc back to the map", async () => {
      for (let i = 0; i < 12 && (await crumbs(page).textContent()) !== "Map"; i++) await page.keyboard.press("Escape");
    }, /^Map$/);
  } finally {
    provider.release();
    await serve.stop();
    serve.remove();
  }
});

// CH5 (CHATS-IN-ONTOLOGY.md §4, §7, §9.4): a scripted chat through the mock provider writes a file; a note from its
// turn; the file's Made in names the chat and its turn; the chat's place lists the note; forgetting the open chat is
// refused in the engine's words; from a new chat it is forgotten, and the file's Made in says unknown.

/** Finds `name` and lands on the file of that name (a turn that names it ranks first). */
async function landFile(page: Page, name: string) {
  await find(page).fill(name);
  await page.getByRole("listbox", { name: "Results" }).getByRole("option").filter({ hasText: new RegExp(`^${name.replace(".", "\\.")}`) }).first().click();
  await expect(crumbs(page)).toHaveText(new RegExp(`›${name.replace(".", "\\.")}( \\(.*\\))?$`));
}
test("CH5: a chat's place, a file's Made in, a note from its turn, forget", async ({ page, provider }) => {
  test.setTimeout(120_000);
  const serve = new Serve(provider, { noGit: true });
  cpSync(FIXTURE, serve.project, { recursive: true });
  rmSync(join(serve.project, "hae.jsonc"));
  const built = await runBinary(["knowledge", "build"], { cwd: serve.project, env: serve.env() });
  expect(built.code, built.stderr).toBe(0);
  await serve.start();
  try {
    await pair(page, serve);
    await setMode(page, "accept edits");
    provider.push(calls(["w1", "write", { filePath: "notes.md", content: "first line\nsecond line\n" }]), answer("Wrote notes.md."));
    await send(page, "write notes.md please");
    await expect(transcript(page)).toContainText("Wrote notes.md.");

    // Save a note on the turn (a person's click), against the open chat's turn 1.
    const turn = transcript(page).locator("article.turn[data-turn='1']");
    await turn.locator(".request-wrap").hover();
    await turn.getByRole("button", { name: "Save a note" }).click();
    const sheet = page.locator(".ch-dlg");
    await sheet.locator("#ch-note-area").fill("Keep the notes in notes.md");
    await sheet.getByRole("button", { name: "Save the note" }).click();
    await expect(sheet).toHaveCount(0);
    await expect(page.getByRole("status", { name: "Notifications" })).toContainText("saved note");

    // The file it wrote: Made in 1 chat, turn 1.
    await openExplorer(page);
    await landFile(page, "notes.md");
    const made = inspector(page).locator(".ch-made");
    await expect(made.locator(".pv-head")).toHaveText("Made in 1 chat");
    await expect(made).toContainText("turn 1:");
    // Its chat's place: the note, the turn; forget refused while it is open.
    await made.locator(".ch-in .ev").first().click();
    await expect(inspector(page).locator(".kind")).toHaveText("Chat · 1 turn");
    await expect(inspector(page)).toContainText("Keep the notes in notes.md");
    await inspector(page).getByRole("button", { name: "Forget this chat…" }).click();
    await expect(sheet.getByRole("alert")).toContainText("this chat is open here");
    await sheet.getByRole("button", { name: "Close" }).click();

    // From a new chat: the engine's ask, then the forget.
    await backToChat(page);
    await page.getByRole("navigation", { name: "Chats and places" }).getByRole("button", { name: "New chat" }).click();
    await expect(transcript(page)).not.toContainText("Wrote notes.md.");
    await openExplorer(page);
    await landFile(page, "notes.md");
    await inspector(page).locator(".ch-made .ch-in .ev").first().click();
    await inspector(page).getByRole("button", { name: "Forget this chat…" }).click();
    await expect(sheet).toContainText("What it cannot reach");
    await expect(sheet).toContainText("Its 1 notes stay (your words)");
    await sheet.getByRole("button", { name: "Forget this chat" }).click();
    await expect(sheet).toHaveCount(0);
    await expect(page.getByRole("status", { name: "Notifications" })).toContainText("forgot");
    await landFile(page, "notes.md");
    await expect(inspector(page).locator(".ch-none")).toContainText("unknown: no chat on this machine changed it");
  } finally {
    await serve.stop();
    serve.remove();
  }
});
