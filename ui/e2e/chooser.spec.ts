// SB10 (SIDEBAR.md §8.4): the folder chooser in a real browser, by real keys and mouse: every state of the approved mock,
// at 1440, 1100, 860 and 390 px, light and dark, with axe, nothing wider than its box and no policy violation. The page
// is the product's own, built here with one more word (chooser-app.tsx), because no button of the bundle opens it yet.
import { readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import react from "@vitejs/plugin-react";
import { build } from "vite";
import type { ChooseOptions } from "./chooser-app";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

const ui = join(import.meta.dirname, "..");
const TYPES: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".woff2": "font/woff2" };
let built = "";

test.beforeAll(async ({}, info) => {
  built = join(ui, "test-results", `chooser-page-${info.workerIndex}`);
  await build({
    configFile: false,
    root: join(ui, "e2e"),
    logLevel: "error",
    define: { __WEB_UI__: JSON.stringify("chooserspec0") },
    plugins: [react()],
    resolve: { alias: { "decode-named-character-reference": join(ui, "node_modules/decode-named-character-reference/index.js") } },
    build: { outDir: built, emptyOutDir: true, modulePreload: { polyfill: false }, rollupOptions: { input: join(ui, "e2e/chooser.html") } },
  });
});

async function open(page: Page, options: ChooseOptions = {}) {
  await page.addInitScript(() => {
    const w = window as unknown as { violations: string[] };
    w.violations = [];
    document.addEventListener("securitypolicyviolation", (e) => w.violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  await page.route(/^http:\/\/127\.0\.0\.1:4173\/($|assets\/)/, async (route) => {
    const path = new URL(route.request().url()).pathname;
    const policy = path === "/" ? { "Content-Security-Policy": (await route.fetch()).headers()["content-security-policy"]! } : undefined;
    const file = path === "/" ? "/chooser.html" : path;
    await route.fulfill({ body: readFileSync(join(built, file)), contentType: TYPES[extname(file)], headers: policy });
  });
  await installMockWire(page, { project: { root: "/Users/alice/.local/share/hae/no-project", name: "no-project" } });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).focus();
  await page.evaluate((o) => window.choose(o), options);
  await expect(sheet(page)).toBeVisible();
}
const sheet = (page: Page) => page.getByRole("dialog");
const field = (page: Page) => sheet(page).getByRole("combobox");
const row = (page: Page, name: string) => sheet(page).getByRole("option", { name });
const crumb = (page: Page, name: string) => sheet(page).getByRole("navigation", { name: "Where you are" }).getByRole("button", { name, exact: true });
const says = (page: Page) => page.locator("#sb-says");
const chose = (page: Page) => page.evaluate(() => window.chose);

test("letters_enter_enter_opens, by the keyboard alone", async ({ page }) => {
  await open(page);
  await expect(field(page)).toBeFocused();
  await expect(sheet(page).getByRole("button", { name: "Open this folder" })).toBeDisabled();
  await page.keyboard.type("code");
  await page.keyboard.press("Enter");
  await expect(crumb(page, "code")).toHaveAttribute("aria-current", "location");
  await expect(field(page)).toBeFocused();
  await page.keyboard.type("new");
  await expect(row(page, "new-thing")).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  await expect(says(page)).toHaveText("Opens ~/code/new-thing as a project.");
  await page.keyboard.press("Enter");
  await expect(sheet(page)).toHaveCount(0);
  expect(await chose(page)).toEqual([{ id: "0000000a", name: "new-thing", path: "~/code/new-thing" }]);
});

test("backspace_goes_one_folder_up, to the machine and no further", async ({ page }) => {
  await open(page);
  await row(page, "Documents").first().click({ position: { x: 20, y: 10 } });
  // The first is thesis's (its path says Documents): it has chats, so one press opened it.
  expect(await chose(page)).toEqual([{ id: "0000000a", name: "thesis", path: "~/Documents/thesis" }]);
  await page.evaluate(() => window.choose());
  await sheet(page).getByRole("group", { name: "Home" }).getByRole("option", { name: "Documents" }).click();
  await expect(field(page)).toBeFocused();
  for (const at of ["Home", "On marlin", "On marlin"]) {
    await page.keyboard.press("Backspace");
    await expect(crumb(page, at)).toHaveAttribute("aria-current", "location");
  }
  await expect(sheet(page).getByRole("option")).toHaveText(["Home", "Archive"]);
});

test("the_sheet_keeps_the_focus, and Esc gives it back", async ({ page }) => {
  await open(page);
  await row(page, "code").last().click();
  for (let i = 0; i < 14; i++) {
    await page.keyboard.press(i < 7 ? "Tab" : "Shift+Tab");
    expect(await page.evaluate(() => !!document.activeElement?.closest("[role=dialog]"))).toBe(true);
  }
  await page.keyboard.press("Escape");
  await expect(sheet(page)).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Message" })).toBeFocused();
  expect(await chose(page)).toEqual([]);
});

test("a script's click opens nothing", async ({ page }) => {
  await open(page);
  await page.evaluate(() => document.querySelector<HTMLElement>(".sb-dir")!.click());
  expect(await page.evaluate(() => window.askedOfHost.map(([m]) => m).filter((m) => m !== "folders/list"))).toEqual([]);
  await expect(sheet(page)).toBeVisible();
});

test("a tap at 390 px goes in, and the field takes no focus there", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page);
  await expect(field(page)).not.toBeFocused();
  await row(page, "code").last().click();
  await expect(crumb(page, "code")).toHaveAttribute("aria-current", "location");
  await expect(field(page)).not.toBeFocused();
  expect(await page.evaluate(() => !!document.activeElement?.closest("[role=dialog]"))).toBe(true);
  await row(page, "tide-api").click();
  await sheet(page).getByRole("button", { name: "Open this folder" }).click();
  expect(await chose(page)).toEqual([{ id: "0000000a", name: "tide-api", path: "~/code/tide-api" }]);
});

const into = async (page: Page, ...names: string[]) => {
  for (const name of names) {
    if (name === "/") await crumb(page, "On marlin").click();
    else await sheet(page).locator(".sb-dir:has(.sb-in)").filter({ hasText: name }).first().click();
  }
};
/** The states of the mock's index, each reached as a person reaches it, and a sentence that must stand there. */
const STATES: [string, ChooseOptions, (page: Page) => Promise<unknown>, string | RegExp][] = [
  ["open-folder", {}, async () => {}, "Folders with chats already"],
  ["open-folder-in", {}, (p) => into(p, "code"), "in your list"],
  ["open-folder-ready", {}, (p) => into(p, "code", "new-thing"), "Opens ~/code/new-thing as a project."],
  ["open-folder-filter", {}, async (p) => (await into(p, "code"), await field(p).fill("li")), "Opens ~/code/lighthouse as a project."],
  ["open-folder-none", {}, async (p) => (await into(p, "code"), await field(p).fill("tamarindo")), "No folder in code has “tamarindo” in its name."],
  ["open-folder-empty", {}, (p) => into(p, "Documents", "thesis"), "No folders in here."],
  ["open-folder-many", {}, (p) => into(p, "/", "Archive", "scans"), "1,040 more. Type some letters to find one."],
  ["open-folder-machine", {}, (p) => into(p, "/"), "Go into the folder you want."],
  ["open-folder-refused", {}, (p) => into(p, "Desktop"), "macOS does not let Haecceity look in here."],
  ["open-folder-slow", { why: { "~/work": "wait" } }, (p) => into(p, "work"), "Looking into work…"],
  ["open-folder-no-answer", { why: { "~/work": "slow" } }, (p) => into(p, "work"), "work does not answer. Try again, or choose another folder."],
  ["open-folder-far", { machine: "heron" }, async () => {}, "On heron"],
  ["open-folder-far-known", { machine: "heron", browse: false }, async () => {}, "On heron, folders are opened in its terminal"],
  ["open-folder-hostile", {}, (p) => into(p, "Downloads"), "photos\\u{202e}gnp.exe"],
  ["open-folder-keys", { refuse: { "~/code/new-thing": "keys" } }, async (p) => (await into(p, "code", "new-thing"), await sheet(p).getByRole("button", { name: "Open this folder" }).click()), "Haecceity does not open this folder: it holds keys."],
  ["gone-find", { as: "find" }, async () => {}, "Where is almanac now?"],
  ["move-pick", { as: "move" }, (p) => into(p, "Documents", "invoices"), "The chat goes to ~/Documents/invoices."],
];
for (const scheme of ["light", "dark"] as const) {
  test(`every state at four widths, ${scheme}`, async ({ page }) => {
    test.setTimeout(180_000);
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    for (const [name, options, reach, words] of STATES) {
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.evaluate((o) => window.choose(o), options);
      await reach(page);
      await expect(sheet(page), name).toContainText(words);
      for (const width of [1440, 1100, 860, 390]) {
        await page.setViewportSize({ width, height: 844 });
        const wide = await page.evaluate(() => [document.documentElement, ...document.querySelectorAll(".ch-sheet, .ch-dlg, .sb-dirs:not([hidden]), .sb-pick, .sb-crumbs")].filter((el) => el.scrollWidth > el.clientWidth).map((el) => el.className || el.tagName));
        expect(wide, `${name} at ${width}`).toEqual([]);
        const { violations } = await new AxeBuilder({ page }).include(".ch-sheet").analyze();
        expect(violations.map((v) => `${v.id}: ${v.nodes[0]?.html}`), `${name} at ${width}`).toEqual([]);
        if (process.env.CHOOSER_SHOTS && (width === 1100 || width === 390)) await page.screenshot({ path: join(process.env.CHOOSER_SHOTS, `${name}-${scheme}-${width}.png`) });
      }
    }
    expect(await page.evaluate(() => (window as unknown as { violations: string[] }).violations)).toEqual([]);
  });
}
