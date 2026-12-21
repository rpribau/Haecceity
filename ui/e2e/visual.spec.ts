// Visual regression of the visual system (UI-VISUAL §10.2): the main states against committed baselines, dark and
// light (the theme follows the system by default, so the emulated colour scheme picks it), at 1440, 820 and 390 px.
// Baselines are platform-specific: they were generated on the host's Google Chrome (macOS); the container path
// regenerates its own (`npx playwright test visual --update-snapshots`).
import { expect, test, type Page } from "@playwright/test";
import type { AgentEvent, Message, Verdict } from "../src/gen";
import { bashAsk, capabilities, planAsk, questionAsk, waitingOn } from "./ask-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";
import { teamFixture } from "./team-fixtures";

const verdict: Verdict = {
  evidence: "checked",
  flags: [],
  gaps: [],
  last_change: { seq: 9, step: 3, path: "crates/parser/src/lib.rs", program: null, exit: null },
  last_run: { seq: 11, step: 4, path: null, program: "cargo test -p parser -- --test-threads=4", exit: { code: 0 } },
  check: null,
  changed_files: 1,
  flagged_paths: [],
  backoff_ms: 0,
  tool_timeout_ms: 0,
  wall_ms: 41000,
  summary: "edited 1 file; cargo test -p parser passed after the last edit",
};

const diff =
  "--- a/crates/parser/src/lib.rs\n+++ b/crates/parser/src/lib.rs\n@@ -38,6 +38,8 @@ impl Tokenizer {\n" +
  "     pub fn reset(&mut self) {\n         self.pos = 0;\n-        self.line = 1\n+        self.line = 1;\n" +
  "+        self.pending.clear();\n+        self.depth = 0;\n     }\n";

const asked: Message[] = [
  { role: "user", content: "The parser test `tokenizer_resets_between_inputs` fails on CI but passes locally. Find out why and fix it." },
];

const call = (id: string, name: string, args: object): AgentEvent => ({ type: "tool_call_started", call: { id, name, arguments: JSON.stringify(args) } });
const done = (id: string, title: string, output: string, metadata?: { diff: string }): AgentEvent => ({
  type: "tool_call_finished",
  call_id: id,
  title,
  output,
  is_error: false,
  ...(metadata ? { metadata } : {}),
});

const finishedTurn: AgentEvent[] = [
  { type: "turn_started" },
  { type: "reasoning_delta", text: "CI runs test binaries with four threads.\nCheck the static before editing." },
  { type: "text_delta", text: "CI runs the test binary with `--test-threads=4`, so the cases share one `Tokenizer` through a static. I'll confirm that before changing anything.\n" },
  call("r1", "read", { filePath: "crates/parser/tests/tokenizer.rs" }),
  done("r1", "crates/parser/tests/tokenizer.rs", "1 #[test]"),
  call("g1", "grep", { pattern: "static TOKENIZER" }),
  done("g1", "static TOKENIZER", "3 matches"),
  call("e1", "edit", { filePath: "crates/parser/src/lib.rs" }),
  done("e1", "crates/parser/src/lib.rs", "edited", { diff }),
  call("b1", "bash", { command: "cargo test -p parser -- --test-threads=4" }),
  done("b1", "cargo test -p parser -- --test-threads=4", "test result: ok. 42 passed"),
  {
    type: "text_delta",
    text:
      "\n\nThe tokenizer kept `pending` and `depth` from the previous input. `reset` now clears both, and the test builds its own tokenizer:\n\n" +
      "```rust\n#[test]\nfn tokenizer_resets_between_inputs() {\n    let mut t = Tokenizer::new();\n    t.feed(\"let x = (1 +\");\n    t.reset();\n    assert_eq!(t.feed(\"2)\").unwrap_err(), Error::Unbalanced { at: 1 });\n}\n```\n\n" +
      "Runs of the parser suite:\n\n| Run | Threads | Result | Time |\n|---|---|---|---|\n| Before, local | 1 | 42 passed | 3.8 s |\n| Before, CI settings | 4 | 41 passed, 1 failed | 1.9 s |\n| After the fix | 4 | 42 passed | 2.0 s |\n",
  },
  { type: "turn_verdict", verdict },
  { type: "turn_finished", reason: { type: "completed" } },
];

const streamingTurn: AgentEvent[] = [
  { type: "turn_started" },
  { type: "todos_updated", todos: [
    { content: "Run the workspace tests", status: "in_progress", priority: "high" },
    { content: "Run clippy with warnings denied", status: "pending", priority: "high" },
    { content: "Read the failing test", status: "completed", priority: "high" },
  ] },
  { type: "usage_updated", usage: { prompt_tokens: 41000, completion_tokens: 900, reasoning_tokens: 0, total_tokens: 41900 }, context_window: 128000 },
  { type: "text_delta", text: "Running the full workspace suite first, then clippy with warnings denied. The suite takes about a minute" },
  call("w1", "bash", { command: "cargo test --workspace" }),
  { type: "permission_requested", request: { id: "p1", session_id: "ses_1", tool_call_id: "w1", permission: "bash", patterns: ["cargo test --workspace"], always: [], metadata: {} } },
];

type Scene = { options?: MockWireOptions; pair?: boolean; act?: (page: Page) => Promise<void>; ready: (page: Page) => Promise<void> };

/** Type a command and run it (Esc closes the slash popup first). */
async function command(page: Page, line: string) {
  await page.getByRole("combobox", { name: "Message" }).fill(line);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
}

const connected = async (page: Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
const main = (page: Page) => page.getByRole("main", { name: "Transcript" });

const SCENES: Record<string, Scene> = {
  empty: { ready: async (page) => expect(page.getByRole("combobox", { name: "Message" })).toBeVisible() },
  done: {
    options: { snapshot: { history: asked }, script: finishedTurn },
    ready: async (page) => expect(main(page).locator(".verdict")).toBeInViewport(),
  },
  "done-top": {
    options: { snapshot: { history: asked }, script: finishedTurn },
    act: async (page) => {
      await expect(main(page).locator(".verdict")).toBeVisible();
      await main(page).locator("details.work-group > summary").click();
      await main(page).locator("details.reasoning > summary").click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await main(page).evaluate((el) => (el.scrollTop = 0));
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(main(page).locator(".diff-add").first()).toBeVisible(),
  },
  streaming: {
    options: { snapshot: { history: asked }, script: streamingTurn },
    act: async (page) => {
      await expect(main(page)).toContainText("waits for you");
      await main(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
    },
    ready: async (page) => expect(main(page)).toContainText("waits for you"),
  },
  slash: {
    act: async (page) => page.getByRole("combobox", { name: "Message" }).fill("/"),
    ready: async (page) => expect(page.getByRole("listbox", { name: "Commands" })).toBeVisible(),
  },
  model: {
    act: async (page) => page.getByRole("button", { name: /Model and thinking:/ }).click(),
    ready: async (page) => expect(page.getByRole("dialog", { name: "Model and thinking" })).toBeVisible(),
  },
  mode: {
    act: async (page) => page.getByRole("button", { name: /Mode:/ }).click(),
    ready: async (page) => expect(page.getByRole("dialog", { name: "Mode" })).toBeVisible(),
  },
  toast: {
    act: async (page) => {
      await page.getByRole("combobox", { name: "Message" }).fill("/exit");
      await page.keyboard.press("Escape");
      await page.keyboard.press("Enter");
    },
    ready: async (page) => expect(page.getByRole("status", { name: "Notifications" })).toContainText("Close the tab"),
  },
  palette: {
    options: { sessions: [{ id: "ses_a", title: "Keep fixture packages off the map's top level", updated_ms: Date.now() - 1000, history: [] }] },
    act: async (page) => {
      await page.keyboard.press("ControlOrMeta+k");
      await page.getByRole("dialog", { name: "Go to anything" }).getByRole("combobox").fill("e");
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("dialog", { name: "Go to anything" }).getByRole("group", { name: "Do" })).toBeVisible(),
  },
  sheet: {
    options: { sessions: [{ id: "ses_a", title: "Keep fixture packages off the map's top level", updated_ms: Date.now() - 1000, history: [] }] },
    act: async (page) => {
      await page.getByRole("button", { name: "Chats and places" }).click();
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("navigation", { name: "Chats and places" })).toBeInViewport({ ratio: 1 }),
  },
  permission: {
    options: { snapshot: { history: asked }, script: waitingOn(bashAsk), pace: 10 },
    ready: async (page) => expect(page.getByRole("heading", { name: "Run this command?" })).toBeVisible(),
  },
  plan: {
    options: { snapshot: { history: asked, mode: "plan" }, script: waitingOn(planAsk, "exit_plan"), pace: 10 },
    ready: async (page) => expect(page.getByRole("heading", { name: "Plan ready: 4 steps" })).toBeVisible(),
  },
  question: {
    options: { snapshot: { history: asked }, script: waitingOn(questionAsk, "ask_user"), pace: 10 },
    ready: async (page) => expect(page.getByRole("heading", { name: "Which channel should the notes target?" })).toBeVisible(),
  },
  trust: {
    options: capabilities,
    act: async (page) => {
      await command(page, "/trust");
      await page.getByRole("list", { name: "Waiting to run" }).getByRole("button", { name: /^docs/ }).click();
      await page.waitForTimeout(700);
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.locator("article.detail")).toContainText("End of details"),
  },
  "settings-overview": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.locator('section[aria-labelledby="needs-h"]')).toContainText("linear needs you to sign in"),
  },
  "settings-providers": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Providers and keys" }).click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("table", { name: "Providers" })).toContainText("OPENROUTER_API_KEY"),
  },
  "settings-knowledge": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Knowledge", exact: true }).click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.locator('[data-row="knowledge.model.mode"]').getByRole("switch")).toBeVisible(),
  },
  memory: {
    options: capabilities,
    act: async (page) => {
      await command(page, "/trust");
      await page.getByRole("list", { name: "Memory writes" }).getByRole("button").click();
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("list", { name: "Pending memory writes" })).toBeVisible(),
  },
  // UID-W6: the explorer's first screen (five concepts), and the package level (Design §9.3 item 2: only the package,
  // its parts and the packages linked to it named; the others faint dots; the camera on the package). Reduced motion so
  // nodes and camera land at once (the tween is animation frames, not CSS).
  knowledge: {
    options: { knowledge: true },
    act: async (page) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await command(page, "/knowledge");
      await page.mouse.move(0, 0);
    },
    ready: async (page) => {
      await expect(page.locator(".kg-svg [data-key]")).toHaveCount(5);
      await page.waitForTimeout(200);
    },
  },
  "knowledge-package": {
    options: { knowledge: true },
    act: async (page) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await command(page, "/knowledge");
      await page.getByRole("tree").locator('[data-key="pkg:crates/hae-core"] > .orow').click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => {
      await expect(page.getByRole("navigation", { name: "Where you are" })).toHaveText("Map›Code›hae-core");
      await expect(page.locator('.kg-svg [data-key="mod:crates/hae-core/src"]')).toBeVisible();
      await page.waitForTimeout(200);
    },
  },
  // TK5: the Team place, its map (the team's five concepts) and its board (lanes, chips, the Unplanned rail).
  "team-map": {
    options: { team: teamFixture() },
    act: async (page) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await command(page, "/team");
      await page.mouse.move(0, 0);
    },
    ready: async (page) => {
      await expect(page.locator(".kg-svg [data-key]")).toHaveCount(5);
      await page.waitForTimeout(200);
    },
  },
  "team-board": {
    options: { team: teamFixture() },
    act: async (page) => {
      await command(page, "/kanban");
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.locator(".lane-head").first()).toHaveText("Backlog 1"),
  },
  evidence: {
    options: { snapshot: { history: asked }, script: finishedTurn },
    act: async (page) => {
      await expect(main(page).locator(".verdict")).toBeVisible();
      await main(page).locator(".outcome-evidence > summary").click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await main(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(main(page).locator(".outcome-evidence dl")).toContainText("cargo test -p parser -- --test-threads=4 · exit 0"),
  },
  nokey: {
    options: { script: [{ type: "turn_started" }, { type: "turn_finished", reason: { type: "failed", message: "no API key found: set NVIDIA_API_KEY (tried: NVIDIA_API_KEY)" } }], pace: 10 },
    ready: async (page) => expect(page.getByRole("heading", { name: "No key for nvidia" })).toBeVisible(),
  },
  unpaired: {
    pair: false,
    ready: async (page) => expect(page.getByRole("heading", { name: "Open the link from your terminal" })).toBeVisible(),
  },
};

const WIDTHS: [number, number, string[]][] = [
  [1440, 900, Object.keys(SCENES).filter((n) => n !== "sheet")],
  [820, 900, ["empty", "done", "permission", "plan", "question", "trust", "evidence", "nokey"]],
  [390, 844, ["empty", "palette", "sheet", "streaming", "unpaired", "permission", "plan", "question", "trust", "settings-overview", "settings-providers", "settings-knowledge", "evidence", "nokey", "knowledge", "team-board"]],
];

for (const scheme of ["dark", "light"] as const) {
  test.describe(`${scheme}`, () => {
    test.use({ colorScheme: scheme });
    for (const [width, height, names] of WIDTHS) {
      for (const name of names) {
        test(`${name} at ${width}`, async ({ page }) => {
          const scene = SCENES[name]!;
          await page.setViewportSize({ width, height });
          await installMockWire(page, scene.options);
          await page.goto(scene.pair === false ? "/" : `/#pair=${MOCK_DEFAULTS.secret}`);
          if (scene.pair !== false) await connected(page);
          await scene.act?.(page);
          await scene.ready(page);
          await page.evaluate(() => document.fonts.ready);
          await expect(page).toHaveScreenshot(`${name}-${scheme}-${width}.png`, {
            animations: "disabled",
            caret: "hide",
            maxDiffPixelRatio: 0.01,
          });
        });
      }
    }
  });
}
