// Settings › About (notes/ABOUT.md) in the built page: the mark is drawn, Copy, the documentation in a new tab and the
// page where it was, the states of the updates; each fits and passes axe, light and dark, at 1440, 860 and 390.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { aboutOptions, BUILD, UPDATES } from "./about-build";
import { AppWindow, openInApp } from "./app-window";
import type { UpdateInfo } from "../src/gen/UpdateInfo";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";

const DOCS = "https://haecceity.rpribau.dev/docs";

async function about(page: Page) {
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "About", exact: true }).click();
  await expect(page.getByRole("heading", { level: 2, name: "About" })).toBeVisible();
}

async function fits(page: Page, name: string, part = ".sbody") {
  for (const width of [1440, 860, 390]) {
    await page.setViewportSize({ width, height: 844 });
    for (const theme of ["light", "dark"]) {
      await page.evaluate((t) => document.documentElement.setAttribute("data-theme", t), theme);
      await page.evaluate(() => Promise.allSettled(document.getAnimations().map((a) => a.finished)));
      expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), `${name} ${width}`).toBeLessThanOrEqual(0);
      await page.screenshot({ path: `test-results/about-${name}-${theme}-${width}.png` });
      const { violations } = await new AxeBuilder({ page }).include(part).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
      expect(violations.map((v) => `${name} ${theme} ${width} ${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
    }
  }
}

test("About: what runs, Copy, the install line, and the documentation in a new tab", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await context.route(`${DOCS}**`, (r) => r.fulfill({ contentType: "text/html", body: "<title>docs</title>" }));
  await installMockWire(page, aboutOptions(BUILD));
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await about(page);
  expect(await page.locator(".about-top img").evaluate((i) => (i as HTMLImageElement).naturalWidth)).toBe(256);
  await expect(page.locator(".about-top")).toContainText(BUILD);
  await expect(page.getByText("another build")).toHaveCount(0); // the page's own id is the one of its BUILD.json
  await page.getByRole("button", { name: "Copy the install line" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/^curl .*install\.sh \| sh$/);
  const here = page.url();
  const [tab] = await Promise.all([context.waitForEvent("page"), page.getByRole("link", { name: "Documentation" }).click()]);
  await tab.waitForLoadState();
  expect(tab.url()).toBe(DOCS);
  expect(await tab.evaluate(() => window.opener)).toBeNull();
  await tab.close();
  expect(page.url()).toBe(here);
  await fits(page, "today");
});

// The app's window, for the button that no browser has. What an update comes to is what the engine answers.
const ENDS = {
  none: [UPDATES.none, undefined, "No newer version is known."],
  "from-source": [UPDATES["from source"], undefined, "Update it the way you installed it."],
  "first-start": [UPDATES["first start"], undefined, "No newer version is known."],
  updating: [UPDATES.new, {}, "Updating to 0.3.3…"],
  installed: [UPDATES.new, { end: { ok: true, version: "0.3.3", lines: ["hae 0.3.3 is installed in ~/.local/bin"] } }, "0.3.3 is installed. Quit and open Haecceity to use it."],
  failed: [UPDATES.new, { end: { ok: false, version: "0.3.3", lines: ["error: the checksum of hae-0.3.3-aarch64-apple-darwin.tar.gz does not match"] } }, "Not updated. Run hae update in a terminal to see why."],
  unchecked: [UPDATES.new, { refuse: "could_not_check" }, "Could not check for a new version. Try again later."],
  restart: [UPDATES.new, { refuse: "restart" }, "Haecceity was already updated. Quit it and open it again."],
} satisfies Record<string, [UpdateInfo, MockWireOptions["updateStart"], string]>;
for (const [name, [update, start, words]] of Object.entries(ENDS)) {
  test(`the updates in the app: ${name}`, async ({ page }) => {
    const app = new AppWindow(() => aboutOptions(BUILD, update, start));
    await openInApp(page, app);
    await about(page);
    const updates = page.locator(".about-updates");
    if (start) {
      await updates.getByRole("button", { name: "Update", exact: true }).click();
      await page.getByRole("button", { name: "Update and open again" }).click();
    }
    await expect(updates).toContainText(words);
    if (!start) await expect(page.getByRole("button", { name: "Update", exact: true })).toHaveCount(0);
    expect(app.opens).toEqual(name === "installed" ? ["u"] : []);
    await fits(page, name);
  });
}

test("a new version in the app: the sidebar's line and the question", async ({ page }) => {
  await openInApp(page, new AppWindow(() => aboutOptions(BUILD, UPDATES.new)));
  const line = page.locator(".update-line");
  await expect(line).toContainText("0.3.3 is out");
  await expect(line.getByRole("link", { name: "What changed" })).toHaveAttribute("href", "https://github.com/rpribau/Haecceity/releases/tag/v0.3.3");
  await fits(page, "line", ".update-line");
  await page.setViewportSize({ width: 1440, height: 844 });
  await line.getByRole("button", { name: "Update" }).click();
  await expect(page.getByRole("dialog", { name: "Update Haecceity to 0.3.3?" })).toBeVisible();
  await fits(page, "question", ".ch-dlg");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("a new version, in a browser", async ({ page }) => {
  await installMockWire(page, aboutOptions(BUILD, UPDATES.new));
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await about(page);
  await expect(page.locator(".about-updates")).toContainText("0.3.3 is out. You have 0.3.2. What changedTo update, run this in a terminal.hae update");
  await expect(page.getByRole("button", { name: "Update", exact: true })).toHaveCount(0);
  await fits(page, "new-browser");
});
