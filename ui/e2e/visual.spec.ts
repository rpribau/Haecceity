// Visual regression of the visual system (UI-VISUAL §10.2): the main states against committed baselines, dark and
// light (the theme follows the system by default, so the emulated colour scheme picks it), at 1440, 820 and 390 px.
// Baselines are platform-specific: they were generated on the host's Google Chrome (macOS); the container path
// regenerates its own (`npx playwright test visual --update-snapshots`).
import { expect, test, type Page } from "@playwright/test";
import type { AgentEvent, Message, Verdict } from "../src/gen";
import { bashAsk, capabilities, planAsk, questionAsk, waitingOn } from "./ask-fixtures";
import { attachOptions, give, proposing, shot, snippetAsk, snippetFixture } from "./attach-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { aboutOptions, BUILD } from "./about-build";
import { settingsOptions } from "./settings-fixtures";
import { st6rOptions } from "./settings-st6r-fixtures";
import { batchAsking, batchHistory, batchLimited, batchRunning } from "./batch-fixtures";
import { AGENTS, asking, BRIEF, finished, history, personRunning, running, taskAsking, taskHelp } from "./subagent-fixtures";
import { teamFixture } from "./team-fixtures";
import { CHAT, FULL, REFUSED, SIMPLE, type RewindFixture } from "./rewind-fixtures";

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

type Scene = { options?: MockWireOptions; pair?: boolean; before?: (page: Page) => Promise<void>; act?: (page: Page) => Promise<void>; ready: (page: Page) => Promise<void> };

/** Type a command and run it (Esc closes the slash popup first). */
async function command(page: Page, line: string) {
  await page.getByRole("combobox", { name: "Message" }).fill(line);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
}

const connected = async (page: Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
const main = (page: Page) => page.getByRole("main", { name: "Transcript" });

/** ST6r: one section of Settings on ST6r's rows, with its More open when `more`. */
function st6rSection(name: string, more = false): Scene {
  return {
    options: st6rOptions,
    act: async (page) => {
      await command(page, "/config");
      const nav = page.getByRole("navigation", { name: "Settings" });
      if (name === "Terminal") await nav.locator("details.st-more-nav > summary").click();
      await nav.getByRole("button", { name, exact: true }).click();
      if (more) await page.locator("details.st-more > summary").first().click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("heading", { level: 2 })).toHaveText(name),
  };
}

const subAsked: Message[] = [{ role: "user", content: "Where is the wait before an upload retry decided, and what calls it?" }];
/** The clock stands still, so a running child's seconds do not move between two runs. */
const still = async (page: Page) => page.clock.setFixedTime(new Date("2026-12-24T12:00:00Z"));
const blurred = async (page: Page) => {
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.mouse.move(0, 0);
};
const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
const childLine = (page: Page) => main(page).locator("details.subagent > summary");

/** The + menu, or one of its rows. */
async function plusRow(page: Page, name?: RegExp) {
  await page.getByRole("button", { name: "Attach or use a snippet" }).click();
  if (name) await page.getByRole("menuitem", { name }).click();
}

const SCENES: Record<string, Scene> = {
  // SA7c: the approved mock's `one-running`, `report`, `ask`, `reloaded`, `task-runs`, `task-help`, `at-agent`, `at-file`.
  "subagent-running": {
    options: { snapshot: { history: subAsked, busy: true }, script: running(), pace: 5 },
    before: still,
    ready: async (page) => expect(childLine(page)).toContainText('step 2 · Searching "fn next_delay"'),
  },
  "subagent-report": {
    options: { snapshot: { history: subAsked }, script: finished(), pace: 5 },
    act: async (page) => {
      await expect(main(page)).toContainText("The wait is decided in next_delay.");
      await main(page).locator(".tool-row:has(> .subagent) > details:not(.subagent) > summary").click();
      await blurred(page);
    },
    ready: async (page) => expect(main(page).locator(".sa-facts")).toBeVisible(),
  },
  "subagent-ask": {
    options: { snapshot: { history: subAsked, busy: true }, script: asking(), pace: 5 },
    before: still,
    ready: async (page) => expect(main(page).locator(".ask-from")).toContainText("From subagent explore"),
  },
  "subagent-task-ask": {
    options: { snapshot: { history: subAsked, busy: true }, script: taskAsking(), pace: 5 },
    before: still,
    ready: async (page) => expect(main(page).locator(".ask-brief")).toBeVisible(),
  },
  // SA7d: the mock's `three-running` and `rate-limited`, here as one batch call; its result; two of its items asking.
  "subagent-batch": {
    options: { snapshot: { history: subAsked, busy: true }, script: batchRunning(), pace: 5 },
    before: still,
    ready: async (page) => expect(childLine(page).nth(2)).toContainText("on glm-5.3-flash"),
  },
  "subagent-limited": {
    options: { snapshot: { history: subAsked, busy: true }, script: batchLimited(), pace: 5 },
    before: still,
    ready: async (page) => {
      await expect(page.locator(".status-line.state-warn")).toContainText("subagents now run one at a time");
      await expect(childLine(page).nth(1)).toContainText("Reading src/headers.rs");
    },
  },
  "subagent-batch-done": {
    options: { snapshot: { history: batchHistory() } },
    act: async (page) => {
      for (const at of [2, 0]) await main(page).locator(".work > .block > .tool-row > details:not(.subagent) > summary").nth(at).click();
      await blurred(page);
    },
    ready: async (page) => expect(main(page).locator(".sa-facts")).toBeVisible(),
  },
  "subagent-batch-ask": {
    options: { snapshot: { history: subAsked, busy: true }, script: batchAsking(), pace: 5 },
    before: still,
    ready: async (page) => expect(main(page).locator(".ask-queued")).toBeVisible(),
  },
  "subagent-reloaded": {
    options: { snapshot: { history: history() } },
    act: async (page) => {
      await childLine(page).click();
      await blurred(page);
    },
    ready: async (page) => expect(main(page).locator(".sa-kept")).toBeVisible(),
  },
  "subagent-task": {
    options: { onPrompt: personRunning },
    before: still,
    act: async (page) => {
      await command(page, `/task ${BRIEF}`);
      await blurred(page);
    },
    ready: async (page) => expect(main(page).locator(".tool-state").first()).toHaveText("running · by you"),
  },
  "subagent-help": {
    options: { onPrompt: () => taskHelp },
    act: async (page) => {
      await command(page, "/task");
      await blurred(page);
    },
    ready: async (page) => expect(main(page).locator(".command-reply")).toContainText("@explore"),
  },
  "subagent-at": {
    options: { subagents: AGENTS, snapshot: { history: subAsked } },
    act: async (page) => editor(page).fill("@"),
    ready: async (page) => expect(page.getByRole("listbox", { name: "Subagents and files" })).toBeVisible(),
  },
  "subagent-at-file": {
    options: { subagents: [{ ...AGENTS[1]!, file: true }], snapshot: { history: subAsked } },
    act: async (page) => editor(page).fill("@explore which tests cover the upload retry?"),
    ready: async (page) => expect(page.locator(".sa-note")).toBeVisible(),
  },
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
    options: { attach: {}, sessions: [{ id: "ses_a", title: "Keep fixture packages off the map's top level", updated_ms: Date.now() - 1000, history: [] }] },
    act: async (page) => {
      await page.getByRole("button", { name: "Chats and places" }).click();
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("navigation", { name: "Chats and places" })).toBeInViewport({ ratio: 1 }),
  },
  // PG2: a chat's title as a field, with a refusal.
  "chat-rename": {
    options: { attach: {}, refuseRename: [-32005, "the chat is being written by another program: rename it there"], sessions: ["Keep fixture packages off the map's top level", "Release notes", "Export: three tries"].map((title, i) => ({ id: `ses_${i}`, title, updated_ms: Date.now() - 1000 * (i + 1), history: [] })) },
    act: async (page) => {
      if (page.viewportSize()!.width <= 860) await page.getByRole("button", { name: "Chats and places" }).click();
      await page.getByRole("link", { name: "Release notes" }).press("F2");
      await page.getByRole("textbox", { name: "The chat's name" }).fill("Release notes for 0.3.2");
      await page.keyboard.press("Enter");
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("alert").filter({ hasText: "another program" })).toBeVisible(),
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
    options: { ...settingsOptions, setup: { ready: "all" } },
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Providers and keys" }).click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("table", { name: "Providers" })).toContainText("Saved here on 21 Dec."),
  },
  // ST6a: the model sheet (SETTINGS-UI.md §19.5): the ready providers, the measured models and the provider's own list.
  "settings-model-sheet": {
    options: { ...settingsOptions, setup: { ready: "all" } },
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Models", exact: true }).click();
      await page.locator('[data-row="model"]').getByRole("button", { name: /nemotron-3-ultra/ }).click();
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("dialog", { name: "Model for new chats" })).toContainText("Asked integrate.api.nvidia.com for its list just now."),
  },
  "settings-knowledge": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Knowledge and chats", exact: true }).click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.locator('[data-row="knowledge.model.mode"]').getByRole("switch")).toBeVisible(),
  },
  // ST6r: Web (with More open: the sources), Memory and context, Terminal, and the page's own question in Knowledge.
  "settings-web": st6rSection("Web", true),
  "settings-memory": st6rSection("Memory and context"),
  "settings-terminal": st6rSection("Terminal"),
  "settings-knowledge-ask": {
    options: st6rOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Knowledge and chats", exact: true }).click();
      await page.locator('[data-row="knowledge.chats.enabled"]').getByRole("switch").click();
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("group", { name: "Turn off chats on the map?" })).toBeVisible(),
  },
  // ST5: the host's confirmation of a confirmed change (SETTINGS-UI.md §19.8), with its gate open.
  "settings-confirm": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Permissions", exact: true }).click();
      await page.locator('[data-row="tui.permission_mode"]').getByRole("radio", { name: /^Auto/ }).click();
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("dialog").getByRole("button", { name: "Start new chats in Auto" })).toBeEnabled(),
  },
  // ST6m: Connections (the list, a server's sheet, Add a server › A program on this computer).
  "settings-connections": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections", exact: true }).click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.locator('[data-row="mcp_catalog.enabled"]').getByRole("switch")).toBeVisible(),
  },
  "settings-about": {
    options: aboutOptions(BUILD),
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "About", exact: true }).click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("link", { name: "Documentation" })).toBeVisible(),
  },
  "settings-server": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections", exact: true }).click();
      await page.getByRole("button", { name: "github", exact: true }).click();
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("button", { name: "Remove github" })).toBeVisible(),
  },
  "settings-add-program": {
    options: settingsOptions,
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections", exact: true }).click();
      await page.locator('[data-row="mcp-add"]').getByRole("button", { name: "Add a server" }).click();
      await page.getByRole("button", { name: /^A program on this computer/ }).click();
      await page.getByRole("textbox", { name: "Name" }).fill("files");
      await page.getByRole("textbox", { name: "The program" }).fill("npx");
      await page.getByRole("button", { name: "Add an argument" }).click();
      await page.getByLabel("Argument 1", { exact: true }).fill("@modelcontextprotocol/server-filesystem");
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);
    },
    ready: async (page) => expect(page.getByRole("button", { name: "Next" })).toBeVisible(),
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
    options: { team: teamFixture(), attach: {} },
    act: async (page) => {
      await command(page, "/kanban");
      // The place takes the focus in an effect: blurred before that, its outline stays at the sidebar's edge.
      await expect(page.locator("main.place")).toBeFocused();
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
  // AT5b: the states of ATTACH-STEER-IMAGES.md §19 that are the composer's.
  "attach-menu": {
    options: attachOptions({ snippets: snippetFixture }),
    act: async (page) => plusRow(page),
    ready: async (page) => {
      await expect(page.getByRole("menuitem", { name: /^All snippets/ })).toBeVisible();
      await expect(page.getByRole("menuitem", { name: /^Files/ })).toBeFocused();
    },
  },
  // AT7w: the list, the sheet with a refusal, and the agent's proposal that replaces one.
  "attach-snippets": {
    options: attachOptions({ snippets: snippetFixture }),
    act: async (page) => {
      await plusRow(page, /^All snippets/);
      await page.getByRole("button", { name: "Delete /check-widths" }).click();
    },
    ready: async (page) => expect(page.getByRole("button", { name: "Keep it" })).toBeVisible(),
  },
  "attach-snippet-sheet": {
    options: attachOptions({ snippets: snippetFixture }),
    act: async (page) => {
      await plusRow(page, /^New snippet/);
      await page.getByRole("textbox", { name: "Name" }).fill("check-widths");
      await page.getByRole("textbox", { name: "Text" }).fill("Take screenshots at 390 px too.");
      await page.getByRole("button", { name: "Save snippet" }).click();
    },
    ready: async (page) => expect(page.getByRole("button", { name: "Replace it" })).toBeVisible(),
  },
  "attach-snippet-ask": {
    options: { ...attachOptions({ snippets: snippetFixture }), script: proposing(snippetAsk({ old_text: snippetFixture[1]!.text, old_description: snippetFixture[1]!.description }, "check-widths")), pace: 5 },
    ready: async (page) => expect(page.getByRole("button", { name: "Replace it" })).toBeEnabled(),
  },
  "attach-finder": {
    options: attachOptions(),
    act: async (page) => {
      await plusRow(page, /^Files/);
      await page.getByRole("combobox", { name: /^Find a file/ }).fill("pan");
    },
    ready: async (page) => expect(page.getByRole("option")).toHaveCount(5),
  },
  "attach-folder": {
    options: attachOptions(),
    act: async (page) => {
      await plusRow(page, /^Folder/);
      await page.getByRole("option").first().click();
    },
    ready: async (page) => expect(page.locator(".att-card")).toContainText("62 links"),
  },
  "attach-url": {
    options: attachOptions(),
    act: async (page) => {
      await plusRow(page, /^URL/);
      await page.getByRole("textbox", { name: "Address of the page" }).fill("http://10.0.0.4/panel");
      await page.keyboard.press("Enter");
    },
    ready: async (page) => expect(page.getByRole("alert")).toBeVisible(),
  },
  "attach-chips": {
    options: { ...attachOptions(), snapshot: { settings: { agent: "build", model: "nvidia/small", thinking: true, reasoning_budget: null } } },
    act: async (page) => {
      await plusRow(page, /^Files/);
      for (const i of [0, 4]) await page.getByRole("option").nth(i).click();
      await page.keyboard.press("Escape");
      await give(page, "paste", [shot(), { name: "plan.pdf", data: Buffer.from("%PDF-1.7"), type: "application/pdf" }]);
      await page.getByRole("combobox", { name: "Message" }).fill("The message is cut off at phone width.");
    },
    ready: async (page) => {
      await expect(page.locator(".att-chip")).toHaveCount(3);
      await expect(page.locator(".att-note")).toHaveCount(2);
      await expect(page.locator(".att-thumb")).toBeVisible();
    },
  },
  "attach-drop": {
    options: attachOptions(),
    act: async (page) => give(page, "dragover", [shot()]),
    ready: async (page) => expect(page.locator(".att-drop")).toBeVisible(),
  },
  steer: {
    options: attachOptions({ hold: true }),
    act: async (page) => {
      const editor = page.getByRole("combobox", { name: "Message" });
      await editor.fill("Fix the retry message");
      await page.keyboard.press("Enter");
      await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
      await editor.fill("Then run the tests");
      await page.keyboard.press("Enter");
      await editor.fill("Look at 390 px as well, and leave the buttons alone.");
    },
    ready: async (page) => {
      await expect(page.getByRole("button", { name: "Steer" })).toBeVisible();
      await expect(page.getByRole("list", { name: "Queued prompts" })).toBeVisible();
    },
  },
  // PG1: two messages wait, one of them being changed.
  "queue-edit": {
    options: attachOptions({ hold: true }),
    act: async (page) => {
      const editor = page.getByRole("combobox", { name: "Message" });
      for (const text of ["Fix the retry message", "Then update docs/EXPORT.md.", "Tell bob it is done."]) {
        await editor.fill(text);
        await page.keyboard.press("Enter");
      }
      await page.getByRole("button", { name: "Edit “Then update docs/EXPORT.md.”" }).click();
      await page.getByRole("textbox", { name: "Your waiting message" }).fill("Then update docs/EXPORT.md, and say how long it waits.");
    },
    ready: async (page) => expect(page.getByRole("list", { name: "Queued prompts" }).getByRole("button", { name: "Keep" })).toBeVisible(),
  },
  ...rewindScenes(),
  unpaired: {
    pair: false,
    ready: async (page) => expect(page.getByRole("heading", { name: "Open the link from your terminal" })).toBeVisible(),
  },
};

/** RW6: the states of REWIND.md §18 on the page. */
function rewindScenes(): Record<string, Scene> {
  const at = (rewind: RewindFixture, more: MockWireOptions = {}): MockWireOptions => ({ rewind, attach: {}, pace: 5, snapshot: { history: CHAT, title: "The history panel" }, ...more });
  const word = (page: Page, name: string, i = -1) => main(page).getByRole("button", { name, exact: true }).nth(i);
  const dialog = (page: Page) => page.getByRole("dialog");
  const still = async (page: Page) => {
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.mouse.move(0, 0);
  };
  const sheet = async (page: Page, i = 1) => {
    await word(page, "Go back", i).click();
    await expect(dialog(page)).toBeVisible();
    await page.mouse.move(0, 0);
  };
  const back = async (page: Page, i = 1) => {
    await sheet(page, i);
    await dialog(page).getByRole("button", { name: "Go back", exact: true }).click();
    await expect(page.locator(".rw-line")).toBeVisible();
    await page.mouse.move(0, 0);
  };
  const event = (e: AgentEvent): MockWireOptions => at({}, { script: [e] });
  const open = (plan: RewindFixture, words: string, act?: (page: Page) => Promise<void>): Scene => ({
    options: at(plan),
    act: async (page) => (await sheet(page), await act?.(page)),
    ready: async (page) => expect(dialog(page)).toContainText(words),
  });
  const pick = (name: string) => (page: Page) => dialog(page).getByRole("radio", { name }).click();
  const paths = Array.from({ length: 200 }, (_, i) => ({ path: `crates/a-crate-with-a-long-name/src/generated/deeply/nested/module_${i + 1}.rs`, how: "restore" as const, bytes: 10 }));
  const evil = "docs/<img src=x onerror=alert(1)>/\u202egpj.exe";
  return {
    "rewind-rest": { options: at({}), act: still, ready: async (page) => expect(word(page, "Try again")).toBeVisible() },
    "rewind-hover": {
      options: at({}),
      act: async (page) => word(page, "Go back", 1).hover(),
      ready: async (page) => expect(page.locator(".rw-leaving")).toHaveCount(2),
    },
    "rewind-focus": {
      options: at({}),
      act: async (page) => {
        await word(page, "Edit", 2).focus();
        await page.keyboard.press("Tab");
        await page.mouse.move(0, 0);
      },
      ready: async (page) => expect(word(page, "Go back", 2)).toBeFocused(),
    },
    "rewind-busy": {
      options: at({}, { attach: { hold: true } }),
      act: async (page) => {
        await page.getByRole("combobox", { name: "Message" }).fill("Go on");
        await page.keyboard.press("Enter");
        await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
        await word(page, "Go back", 2).click({ force: true }); // aria-disabled: it says why
        await page.mouse.move(0, 0);
      },
      ready: async (page) => expect(page.getByText("Haecceity is still working. Press Stop first, then go back.")).toBeVisible(),
    },
    "rewind-sheet": open({ plan: () => SIMPLE }, "Put back (4)"),
    "rewind-sheet-all": open({ plan: () => FULL, first: true }, "Not put back (16)"),
    "rewind-sheet-rest": open({ plan: () => FULL, first: true }, "Not put back (16)", (page) => dialog(page).locator(".rw-foot-words").scrollIntoViewIfNeeded()),
    "rewind-sheet-chat": open({ plan: () => SIMPLE }, "Your files stay as they are now", pick("The chat only")),
    "rewind-sheet-files": open({ plan: () => SIMPLE }, "The chat keeps every message.", pick("The files only")),
    "rewind-sheet-long": open({ plan: () => ({ back: paths, more: [37, 0, 0] }) }, "and 37 more, not listed", async (page) => {
      await dialog(page).getByRole("button", { name: "Show all 200" }).click();
      await dialog(page).getByText("and 37 more, not listed").scrollIntoViewIfNeeded();
    }),
    "rewind-sheet-before": open({ plan: () => ({ left: [{ path: "ui/src/panels/panel.css", why: "before" }] }) }, "Your files stay as they are now"),
    "rewind-sheet-old": open({ plan: () => FULL, refuse: (line) => (line.includes("--is") ? REFUSED.plan : null) }, "Your files changed while the sheet was open", (page) => dialog(page).getByRole("button", { name: "Go back", exact: true }).click()),
    "rewind-sheet-twenty": open({ plan: () => SIMPLE, refuse: (line) => (line.includes("--is") ? REFUSED.twenty : null) }, "You went back 20 times", (page) => dialog(page).getByRole("button", { name: "Go back", exact: true }).click()),
    "rewind-sheet-hostile": {
      options: at({ plan: () => ({ back: [{ path: evil, how: "restore", bytes: 1 }], outside: [{ server: "<b>tracker</b>", tool: "<i>x</i>", calls: 2 }] }) }, { snapshot: { history: [{ role: "user", content: "<h1>Hello</h1> \u202eolleh" }, CHAT[1]!] } }),
      act: async (page) => sheet(page, 0),
      ready: async (page) => expect(dialog(page)).toContainText("<b>tracker</b>"),
    },
    "rewind-list": {
      options: at({ turn: (n) => (n === 2 ? { edits: 3, commands: 1 } : {}) }),
      act: async (page) => command(page, "/rewind"),
      ready: async (page) => expect(dialog(page)).toContainText("3 files · ran 1 command"),
    },
    "rewind-edit": {
      options: at({ plan: () => SIMPLE }),
      act: async (page) => (await word(page, "Edit", 1).click(), await page.mouse.move(0, 0)),
      ready: async (page) => expect(page.locator(".rw-band")).toContainText("this message and the one after it leave the chat, and 4 files go back."),
    },
    "rewind-edit-chips": {
      options: at({ plan: () => FULL, first: true }, {
        snapshot: { title: "The history panel", history: [...CHAT.slice(0, 2), { role: "user", content: "/review ui/src", attachments: [{ kind: "file", name: "HistoryPanel.tsx", path: "ui/src/panels/HistoryPanel.tsx" }, { kind: "file", name: "notes-of-monday.txt" }] }, CHAT[3]!] },
      }),
      act: async (page) => (await word(page, "Edit", 1).click(), await page.mouse.move(0, 0)),
      ready: async (page) => expect(page.locator(".att-chip")).toHaveCount(2),
    },
    "rewind-went": { options: at({ plan: () => FULL, first: true }), act: (page) => back(page), ready: async (page) => expect(main(page).getByRole("button", { name: "Redo" })).toBeVisible() },
    "rewind-went-open": {
      options: at({ plan: () => FULL }),
      act: async (page) => (await back(page), await main(page).getByRole("button", { name: "What was not put back" }).click(), await page.mouse.move(0, 0)),
      ready: async (page) => expect(page.locator(".rw-line .rw-files li")).toHaveCount(16),
    },
    "rewind-redone": {
      options: at({ plan: () => SIMPLE }),
      act: async (page) => (await back(page), await main(page).getByRole("button", { name: "Redo" }).click(), await page.mouse.move(0, 0)),
      ready: async (page) => expect(page.locator(".rw-line")).toContainText("Brought back 2 messages and their answers and 4 files."),
    },
    "rewind-again": {
      options: at({ asks: true, plan: () => ({ commands: FULL.commands, commands_count: 3, outside: FULL.outside }) }),
      act: async (page) => (await word(page, "Try again").click(), await page.mouse.move(0, 0)),
      ready: async (page) => expect(dialog(page)).toContainText("npm run build"),
    },
    "rewind-replaced": {
      options: at({}),
      act: async (page) => (await word(page, "Try again").click(), await still(page)),
      ready: async (page) => (await expect(main(page)).toContainText("Asked again. The first answer was replaced."), await expect(word(page, "Try again")).toBeVisible()),
    },
    "rewind-half": { options: event({ type: "error", message: REFUSED.half }), ready: async (page) => expect(page.getByRole("button", { name: "Finish going back" })).toBeVisible() },
    "rewind-other": { options: event({ type: "error", message: REFUSED.elsewhere }), ready: async (page) => expect(page.getByRole("button", { name: "Open the chat as it is now" })).toBeVisible() },
    "rewind-full": {
      options: event({ type: "error", message: "This chat's checkpoints are full (256 MiB). Going back will not put back what the agent changes from now on." }),
      ready: async (page) => expect(main(page)).toContainText("There is no room to keep more earlier versions"),
    },
    "rewind-branch": {
      options: at({}),
      act: async (page) => (await word(page, "Branch from here", 1).click(), await still(page)),
      ready: async (page) => expect(main(page).getByRole("button", { name: "Open that chat" })).toBeVisible(),
    },
  };
}

const WIDTHS: [number, number, string[]][] = [
  [1440, 900, Object.keys(SCENES).filter((n) => n !== "sheet")],
  [820, 900, ["empty", "done", "permission", "plan", "question", "trust", "evidence", "nokey"]],
  [390, 844, ["empty", "palette", "sheet", "streaming", "unpaired", "permission", "plan", "question", "trust", "settings-overview", "settings-providers", "settings-model-sheet", "settings-knowledge", "settings-confirm", "settings-web", "settings-memory", "settings-terminal", "settings-knowledge-ask", "settings-connections", "settings-about", "settings-server", "settings-add-program", "evidence", "nokey", "knowledge", "team-board", ...Object.keys(SCENES).filter((n) => /^(subagent-|attach-|rewind-|steer$|queue-edit$|chat-rename$)/.test(n))]],
];

for (const scheme of ["dark", "light"] as const) {
  test.describe(`${scheme}`, () => {
    test.use({ colorScheme: scheme });
    for (const [width, height, names] of WIDTHS) {
      for (const name of names) {
        test(`${name} at ${width}`, async ({ page }) => {
          const scene = SCENES[name]!;
          await page.setViewportSize({ width, height });
          await scene.before?.(page);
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
