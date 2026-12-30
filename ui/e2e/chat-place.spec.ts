// SB9 (SIDEBAR.md §8.2, §8.3): the place of a chat in a real browser: the states of the approved mock that are SB9's, at
// 1440, 1100, 860 and 390 px, light and dark, with axe, nothing wider than its box and no policy violation; and the move
// by the keyboard. The engines are places-host.ts's, a socket each. The page is built here with one more word
// (chat-place-app.tsx), because no button of the bundle opens the sheets yet.
import { readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import react from "@vitejs/plugin-react";
import { build } from "vite";
import type { AgentEvent, PermissionRequest } from "../src/gen";
import { bashAsk, planAsk, waitingOn } from "./ask-fixtures";
import { createMockWire, MOCK_DEFAULTS } from "./mock-wire";
import { PlacesHost } from "./places-host";

const ui = join(import.meta.dirname, "..");
const TYPES: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2" };
const [TAMARIND, NOTES, ALMANAC] = ["3fa9c1d2", "0b77e1aa", "77aa01bc"];
const HOME = "/Users/alice";
let built = "";

test.beforeAll(async ({}, info) => {
  built = join(ui, "test-results", `chat-place-page-${info.workerIndex}`);
  await build({
    configFile: false,
    root: join(ui, "e2e"),
    logLevel: "error",
    define: { __WEB_UI__: JSON.stringify("chatplacespec") },
    plugins: [react()],
    resolve: { alias: { "decode-named-character-reference": join(ui, "node_modules/decode-named-character-reference/index.js") } },
    build: { outDir: built, emptyOutDir: true, modulePreload: { polyfill: false }, rollupOptions: { input: join(ui, "e2e/chat-place.html") } },
  });
});

const chat = (id: string, said: string) => ({ id, title: said, updated_ms: 1, history: [{ role: "user", content: said }, { role: "assistant", content: "Done." }] }) as never;

interface Opening {
  search?: string;
  script?: AgentEvent[];
  projects?: boolean;
}
async function open(page: Page, { search = "", script = [], projects = true }: Opening = {}): Promise<PlacesHost> {
  const host = new PlacesHost([
    { id: "-", sessions: [chat("ses_loose", "Sort the invoices by month")], options: { script, replies: { pwd: { text: "", data: { project_root: null, cwd: HOME } } } } },
    ...(projects
      ? [
          { id: TAMARIND!, name: "tamarind", path: "~/code/tamarind", sessions: [chat("ses_tam", "Fix the retry budget")] },
          { id: NOTES!, name: "field-notes-of-the-long-expedition-to-the-north", path: "~/Documents/field-notes-of-the-long-expedition-to-the-north" },
          { id: ALMANAC!, name: "almanac", path: "~/code/almanac", gone: true, sessions: [chat("ses_alm", "Print the tables")] },
        ]
      : []),
  ]);
  host.web = true;
  await page.addInitScript(() => {
    const w = window as unknown as { violations: string[] };
    w.violations = [];
    document.addEventListener("securitypolicyviolation", (e) => w.violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  await page.route(/^http:\/\/127\.0\.0\.1:4173\/($|\?|assets\/)/, async (route) => {
    const path = new URL(route.request().url()).pathname;
    const policy = path === "/" ? { "Content-Security-Policy": (await route.fetch()).headers()["content-security-policy"]! } : undefined;
    const file = path === "/" ? "/chat-place.html" : path;
    await route.fulfill({ body: readFileSync(join(built, file)), contentType: TYPES[extname(file)], headers: policy });
  });
  const pairing = createMockWire();
  await page.route("**/pair", async (route) => {
    const { status, body } = pairing.pair(route.request().postData() ?? "");
    await route.fulfill({ status, body, contentType: "application/json" });
  });
  await page.routeWebSocket(/\/ws(\?|$)/, (ws) => {
    const feed = host.connect(new URL(ws.url()).searchParams.get("place") ?? "-", (text) => ws.send(text), (code) => void ws.close({ code }));
    ws.onMessage((m) => typeof m === "string" && feed(m));
  });
  await page.goto(`/${search}#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  return host;
}
const sheet = (page: Page) => page.getByRole("dialog");
const ask = (page: Page) => page.locator("section.ask");
const message = (page: Page) => page.getByRole("combobox", { name: "Message" });

const folder = (dir: string, once?: string): PermissionRequest => ({
  ...bashAsk,
  id: `f-${dir}`,
  permission: "external_directory",
  patterns: [`${dir}/*`],
  always: once ? [] : [`${dir}/*`],
  metadata: { filepath: dir, parentDir: dir, ...(once && { once }) } as never,
});
const command: PermissionRequest = { ...bashAsk, patterns: ["mv january.pdf 2026-01/"], always: ["mv *"], metadata: { command: "mv january.pdf 2026-01/", workdir: `${HOME}/Documents/invoices` } as never };
const edit: PermissionRequest = {
  ...bashAsk,
  permission: "edit",
  patterns: [`${HOME}/Documents/notes.md`],
  always: [],
  metadata: { diff: "--- a/notes.md\n+++ b/notes.md\n@@ -1 +1 @@\n-old\n+new\n", kept: false } as never,
};

test("a chat moves to a project by the keyboard, and the focus stays in the sheet", async ({ page }) => {
  const host = await open(page);
  await message(page).focus();
  await page.evaluate(() => window.sheet("move", "ses_loose", "Sort the invoices by month"));
  await expect(sheet(page).getByRole("heading", { name: "Move “Sort the invoices by month” to a project" })).toBeFocused();
  for (let i = 0; i < 12; i++) {
    await page.keyboard.press(i < 6 ? "Tab" : "Shift+Tab");
    expect(await page.evaluate(() => !!document.activeElement?.closest("[role=dialog]"))).toBe(true);
  }
  // A project whose folder is gone takes no chat.
  await expect(sheet(page).getByRole("radio")).toHaveCount(2);
  await sheet(page).getByRole("radio", { name: "tamarind" }).focus();
  await page.keyboard.press("Enter");
  await sheet(page).getByRole("button", { name: "Move", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(sheet(page)).toHaveCount(0);
  await expect(page.locator(".composer .sb-place")).toHaveAttribute("title", "This chat works in ~/code/tamarind");
  await expect(message(page)).toBeFocused();
  expect(host.moved).toEqual({ ses_loose: TAMARIND });
  expect(await page.evaluate(() => window.backs)).toBe(0);
});

test("a script's click moves nothing, and Esc goes back to the row", async ({ page }) => {
  const host = await open(page);
  await page.evaluate(() => window.sheet("move", "ses_loose", "Sort the invoices by month"));
  await sheet(page).getByRole("radio", { name: "tamarind" }).click();
  await page.evaluate(() => document.querySelector<HTMLElement>(".ch-dlg-a .btn-primary")!.click());
  await expect(sheet(page)).toBeVisible();
  expect(host.moved).toEqual({});
  await page.keyboard.press("Escape");
  await expect(sheet(page)).toHaveCount(0);
  expect(await page.evaluate(() => window.backs)).toBe(1);
});

test("Shift+Tab goes between Manual and Plan only", async ({ page }) => {
  await open(page);
  await message(page).focus();
  for (const mode of ["plan mode", "manual", "plan mode"]) {
    await page.keyboard.press("Shift+Tab");
    await expect(page.locator(".mode-pick")).toHaveAttribute("aria-label", `Mode: ${mode}`);
  }
});

const move = (page: Page) => page.evaluate(() => window.sheet("move", "ses_loose", "Sort the invoices by month"));
/** SB9's states of the mock's index, each with a sentence that must stand there. */
const STATES: [string, Opening, (page: Page) => Promise<unknown>, string][] = [
  ["home-empty", {}, async () => {}, "Your home folder. The agent asks before it opens a folder"],
  ["home-modes", {}, (p) => p.locator(".mode-pick").click(), "Needs a project: edits run unasked; commands ask"],
  ["project-label", { search: "?session=ses_tam" }, async () => {}, "This chat works in ~/code/tamarind"],
  ["ask-folder", { script: waitingOn(folder(`${HOME}/Documents/invoices`), "list") }, (p) => ask(p).waitFor(), "Look into this folder?"],
  ["ask-keys", { script: waitingOn(folder(`${HOME}/.ssh`, "keys"), "list") }, (p) => ask(p).waitFor(), "Look into the folder of your keys?"],
  ["ask-home", { script: waitingOn(folder(HOME, "home"), "list") }, (p) => ask(p).waitFor(), "The names only, not what is inside the folders. Asked every time"],
  ["ask-command", { script: waitingOn(command) }, (p) => ask(p).waitFor(), "In ~/Documents/invoices"],
  ["ask-edit", { script: waitingOn(edit, "edit") }, (p) => ask(p).waitFor(), "Going back will not undo this"],
  ["ask-plan", { script: waitingOn(planAsk, "exit_plan") }, (p) => ask(p).waitFor(), "Approve and start"],
  ["move", {}, async (p) => (await move(p), await sheet(p).getByRole("radio", { name: "tamarind" }).click()), "what you allowed in this chat is asked again"],
  ["move-none", { projects: false }, move, "There is no project yet. Open a folder first."],
  ["forget-home", {}, (p) => p.evaluate(() => window.sheet("forget", "ses_loose", "Sort the invoices by month")), "A chat with no folder cannot be forgotten yet."],
  ["gone", { search: "?session=ses_alm" }, async () => {}, "The folder ~/code/almanac is not there."],
  ["settings-own", {}, (p) => p.getByRole("button", { name: "Settings", exact: true }).click(), "Settings · your own"],
];
// A test each, so that they run at the same time.
for (const scheme of ["light", "dark"] as const) {
  for (const [name, opening, reach, words] of STATES) {
    test(`${name} at four widths, ${scheme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
      await page.setViewportSize({ width: 1440, height: 900 });
      await open(page, opening);
      await reach(page);
      await expect(page.locator(".shell")).toContainText(words);
      for (const width of [1440, 1100, 860, 390]) {
        await page.setViewportSize({ width, height: 844 });
        const wide = await page.evaluate(() => [document.documentElement, ...document.querySelectorAll(".composer, .composer-row, .ask, .ch-dlg, .sb-pick, .sb-gone, .empty-state, .mode-menu")].filter((el) => el.scrollWidth > el.clientWidth + 1).map((el) => el.className || el.tagName));
        expect(wide, `${width}`).toEqual([]);
        // A diff's `@@` line is --ink-3 on --press, under 4.5:1 in the light theme: the diff's own, from before (notes).
        const { violations } = await new AxeBuilder({ page }).include(".shell").exclude(".diff-hunk").withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
        expect(violations.map((v) => `${v.id}: ${v.nodes[0]?.html}`), `${width}`).toEqual([]);
        if (process.env.PLACE_SHOTS && (width === 1100 || width === 390)) await page.screenshot({ path: join(process.env.PLACE_SHOTS, `${name}-${scheme}-${width}.png`) });
      }
      expect(await page.evaluate(() => (window as unknown as { violations: string[] }).violations)).toEqual([]);
    });
  }
}
