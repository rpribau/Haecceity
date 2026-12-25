// Takes the web UI images of the README into docs/assets/ from the mock wire and its fixtures (acme, alice, bob).
// Not part of the suite: run it with `HAE_UI_HOST_NODE=1 ui/tools/node.sh npx playwright test --config
// e2e/playwright.shots.config.ts` (docs/assets/README.md). It writes images only; no baseline is read or changed.
import { expect, test, type Page } from "@playwright/test";
import { fileURLToPath } from "node:url";
import type { AgentEvent, Message, Verdict } from "../src/gen";
import { K } from "./knowledge-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { configData, settingsOptions } from "./settings-fixtures";
import { teamFixture } from "./team-fixtures";
import { startFixture } from "./team-start-fixtures";

const OUT = fileURLToPath(new URL("../../docs/assets/", import.meta.url));
const project = { root: "/work/billing", name: "billing" };
const hours = (n: number) => Date.now() - n * 3_600_000;
const sessions = [
  { id: "ses_a", title: "Retry the export on a timeout", updated_ms: hours(0.2), history: [] },
  { id: "ses_b", title: "Why is the nightly report slow?", updated_ms: hours(27), history: [] },
  { id: "ses_c", title: "Rename the Invoice::total field", updated_ms: hours(50), history: [] },
];

const verdict: Verdict = {
  evidence: "checked",
  flags: [],
  gaps: [],
  last_change: { seq: 9, step: 3, path: "crates/billing/src/export.rs", program: null, exit: null },
  last_run: { seq: 11, step: 4, path: null, program: "cargo test -p billing", exit: { code: 0 } },
  check: null,
  changed_files: 1,
  flagged_paths: [],
  backoff_ms: 0,
  tool_timeout_ms: 0,
  wall_ms: 52000,
  summary: "edited 1 file; cargo test -p billing passed after the last edit",
};
const diff =
  "--- a/crates/billing/src/export.rs\n+++ b/crates/billing/src/export.rs\n@@ -61,7 +61,11 @@ pub fn export_csv(account: &Account) -> Result<Csv> {\n" +
  "-    let invoices = store.all_invoices(account.id)?;\n-    write_all(&invoices)\n" +
  "+    let mut csv = Csv::new();\n+    for page in store.invoice_pages(account.id, PAGE_SIZE) {\n+        csv.append(&page?)?;\n+    }\n+    Ok(csv)\n }\n";
const asked: Message[] = [{ role: "user", content: "The invoice export times out for accounts with more than 50,000 invoices. Find out why and fix it." }];
const call = (id: string, name: string, args: object): AgentEvent => ({ type: "tool_call_started", call: { id, name, arguments: JSON.stringify(args) } });
const done = (id: string, title: string, output: string, metadata?: { diff: string }): AgentEvent => ({
  type: "tool_call_finished", call_id: id, title, output, is_error: false, ...(metadata ? { metadata } : {}),
});
const finishedTurn: AgentEvent[] = [
  { type: "turn_started" },
  { type: "reasoning_delta", text: "The export loads every invoice before it writes the first row.\nPage the store instead." },
  { type: "text_delta", text: "`export_csv` reads all of an account's invoices into memory before it writes a row, so a large account runs out of time before the first row is out. I'll confirm in the code.\n" },
  call("r1", "read", { filePath: "crates/billing/src/export.rs" }),
  done("r1", "crates/billing/src/export.rs", "1 use crate::store::Store;"),
  call("g1", "grep", { pattern: "all_invoices" }),
  done("g1", "all_invoices", "4 matches"),
  call("e1", "edit", { filePath: "crates/billing/src/export.rs" }),
  done("e1", "crates/billing/src/export.rs", "edited", { diff }),
  call("b1", "bash", { command: "cargo test -p billing" }),
  done("b1", "cargo test -p billing", "test result: ok. 58 passed"),
  {
    type: "text_delta",
    text:
      "\n\nThe export now writes the CSV one page of invoices at a time, so memory and time grow with the page, not the account. The existing tests pass, including `export_matches_the_report`.\n",
  },
  { type: "turn_verdict", verdict },
  { type: "turn_finished", reason: { type: "completed" } },
];

const connected = async (page: Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
async function command(page: Page, line: string) {
  await page.getByRole("combobox", { name: "Message" }).fill(line);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
}
const rest = async (page: Page) => {
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.mouse.move(0, 0);
  await page.evaluate(() => document.fonts.ready);
};

// The fixture's last sync is years before its other dates.
const synced = teamFixture();
synced.status.last_sync = Date.UTC(2026, 11, 18, 6, 0) / 1000;

type Shot = { name: string; size?: [number, number]; options: MockWireOptions; act?: (page: Page) => Promise<void>; ready: (page: Page) => Promise<void> };
const main = (page: Page) => page.getByRole("main", { name: "Transcript" });

const SHOTS: Shot[] = [
  {
    name: "web-chat",
    size: [1440, 960],
    options: { snapshot: { history: asked }, script: finishedTurn, sessions },
    act: async (page) => {
      await expect(main(page).locator(".verdict")).toBeVisible();
      await main(page).locator("details.work-group > summary").click();
      await main(page).evaluate((el) => (el.scrollTop = 0));
    },
    ready: async (page) => expect(main(page).locator(".diff-add").first()).toBeVisible(),
  },
  {
    name: "web-ask",
    size: [1440, 560],
    options: { snapshot: { history: asked }, script: [{ type: "turn_started" }, call("w1", "bash", { command: "cargo test -p billing" }), { type: "permission_requested", request: { id: "p1", session_id: "ses_1", tool_call_id: "w1", permission: "bash", patterns: ["cargo test -p billing"], always: ["cargo test *"], metadata: { cwd: "/work/billing" } } }], sessions, pace: 10 },
    ready: async (page) => expect(page.getByRole("heading", { name: "Run this command?" })).toBeVisible(),
  },
  {
    name: "web-knowledge",
    size: [1600, 1040],
    // The fixture's map is shaped like this repository's, so the project is named for it and has no chats.
    options: { knowledge: true, project: { root: "/work/haecceity", name: "haecceity" } },
    act: async (page) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await command(page, "/knowledge");
      await page.getByRole("tree").locator('[data-key="pkg:crates/hae-core"] > .orow').click();
    },
    ready: async (page) => {
      await expect(page.getByRole("navigation", { name: "Where you are" })).toHaveText("Map›Code›hae-core");
      await expect(page.locator('.kg-svg [data-key="mod:crates/hae-core/src"]')).toBeVisible();
      await page.getByRole("button", { name: "Fit the map (0)" }).click();
      await page.waitForTimeout(600);
      // The suite's fixture plants a hostile package for its security tests; it is not part of the picture.
      await page.locator('[role="treeitem"][data-key="pkg:crates/evil"]').evaluate((el) => el.remove());
      await page.waitForTimeout(300);
    },
  },
  {
    name: "web-team",
    options: { team: synced, sessions },
    act: async (page) => command(page, "/kanban"),
    ready: async (page) => expect(page.locator(".lane-head").first()).toHaveText("Backlog 1"),
  },
  {
    name: "web-settings",
    options: {
      ...settingsOptions,
      sessions,
      settings: { ...settingsOptions.settings!, config: { ...configData, layers: [{ origin: "global", path: "~/.config/hae/hae.jsonc", code: "user" }, { origin: "project", path: ".hae/config.jsonc", code: "project" }], warnings: [] } },
    },
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Providers and keys" }).click();
    },
    ready: async (page) => expect(page.getByRole("table", { name: "Providers" })).toContainText("OPENROUTER_API_KEY"),
  },
  {
    name: "web-past-chat",
    size: [1600, 1040],
    options: { knowledge: true, chats: {}, project: { root: "/work/haecceity", name: "haecceity" }, sessions: [{ id: "ses_1", title: "Fix the forced ask in plan mode", updated_ms: hours(0.2), history: [] }] },
    act: async (page) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      // The fixture's second chat has a hostile title for the security tests: forget it, so no node or edge of it is drawn.
      await command(page, "/knowledge forget ses_2 --yes");
      await command(page, "/knowledge");
      const tree = page.getByRole("tree", { name: "Outline of the map" });
      await tree.getByRole("treeitem", { name: /^Conversations/ }).locator(".tw").click();
      await tree.locator(`[role="treeitem"][data-key="${K.ses}"] > .orow`).click();
    },
    ready: async (page) => {
      await expect(page.getByRole("complementary", { name: "Selected" })).toContainText("What came out of it");
      await page.getByRole("button", { name: "Fit the map (0)" }).click();
      await page.waitForTimeout(600);
      // The suite's fixture plants hostile rows for its security tests; they are not part of the picture.
      await page.locator('[data-key="pkg:crates/evil"]').evaluateAll((els) => els.forEach((el) => el.remove()));
      await page.waitForTimeout(300);
    },
  },
  {
    name: "web-team-start",
    size: [1440, 1100],
    options: { teamStart: startFixture({}), project: { root: "/work/tamarind", name: "tamarind" } },
    act: async (page) => page.getByRole("navigation", { name: "Chats and places" }).getByRole("button", { name: "Team" }).click(),
    ready: async (page) => expect(page.getByRole("main", { name: "Team" }).getByRole("heading", { level: 2 })).toHaveText("Start a team for acme/tamarind"),
  },
  {
    name: "web-setup",
    size: [1200, 800],
    options: { setup: { ready: "none", reading: "done" } },
    ready: async (page) => expect(page.locator(".setup-row").first()).toBeVisible(),
  },
  {
    name: "web-setup-key",
    size: [1200, 640],
    options: { setup: { ready: "none", reading: "done" } },
    act: async (page) => {
      await page.locator(".setup-row", { hasText: "OpenAI" }).click();
    },
    ready: async (page) => expect(page.locator("#setup-key")).toBeFocused(),
  },
  {
    name: "web-connections",
    options: { ...settingsOptions, sessions, catalog: {} },
    act: async (page) => {
      await command(page, "/config");
      await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections" }).click();
      await page.getByRole("button", { name: "Add a server" }).click();
      await page.getByRole("searchbox", { name: "Search server names" }).fill("weather");
      await page.getByRole("button", { name: "Search", exact: true }).click();
      await page.locator('.cat-row[data-name="org.example/weather"]').click();
    },
    ready: async (page) => {
      await expect(page.locator(".cat-json")).toContainText("weather");
      await page.waitForTimeout(400);
    },
  },
];

for (const scheme of ["dark", "light"] as const) {
  test.describe(scheme, () => {
    test.use({ colorScheme: scheme });
    for (const shot of SHOTS) {
      test(`${shot.name}-${scheme}`, async ({ page }) => {
        await page.setViewportSize({ width: shot.size?.[0] ?? 1440, height: shot.size?.[1] ?? 900 });
        await installMockWire(page, { project, ...shot.options });
        await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
        await connected(page);
        await shot.act?.(page);
        await shot.ready(page);
        await rest(page);
        await page.screenshot({ path: `${OUT}${shot.name}-${scheme}.png`, animations: "disabled", caret: "hide" });
      });
    }
  });
}
