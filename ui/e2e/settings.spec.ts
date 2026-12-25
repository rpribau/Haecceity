// Settings, the page's core (SETTINGS-UI.md §9, §10, §6.3; ST5) against the mock wire, whose pretend host answers
// `settings/*` (e2e/settings-host.ts, rows of e2e/settings-fixtures.ts): Overview with Since you last looked and Recent
// changes, a direct change with Undo, a confirmed change through the host's sheet (pointer and keyboard), Reset, a
// stale row, Find a setting and the palette landing on a row, the folded sections, the narrow drill-in, axe in both
// themes. Every click here is a real (trusted) one; a script's click saves nothing.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { hostFixture, settingsOptions } from "./settings-fixtures";

async function open(page: Page, options: MockWireOptions = settingsOptions) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.locator(".place")).toHaveAccessibleName(/Settings/);
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  return mock;
}

const nav = (page: Page) => page.getByRole("navigation", { name: "Settings" });
const section = async (page: Page, name: string) => {
  const more = nav(page).locator("details.st-more-nav");
  if ((await more.locator("button", { hasText: name }).count()) && !(await more.evaluate((d) => (d as HTMLDetailsElement).open))) await more.locator("summary").click();
  await nav(page).getByRole("button", name === "Overview" ? { name: /^Overview/ } : { name, exact: true }).click();
};
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);

test("Overview: Since you last looked with Keep it, Needs you, At a glance with Change, Recent changes", async ({ page }) => {
  await open(page);
  const since = page.locator(".st-since");
  await expect(since).toContainText("At the end of a session was changed (Ask me → Publish by itself)");
  const needs = page.locator('section[aria-labelledby="needs-h"]');
  await expect(needs).toContainText("openrouter has no key yet");
  await expect(needs).not.toContainText("where hae serve runs");
  await expect(needs).toContainText("linear needs you to sign in");
  const recent = page.locator('section[aria-labelledby="recent-h"]');
  await expect(recent.getByRole("table")).toContainText("Cannot be undone");
  await since.getByRole("button", { name: "Keep it" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Kept. This page will not say it again" })).toBeVisible();
  await page.locator('section[aria-labelledby="glance-h"]').getByRole("button", { name: "Change" }).first().click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Models");
  await expect(row(page, "model")).toBeFocused();
});

test("a direct change: a script's click saves nothing, a person's saves, says when it applies, and Undo puts it back", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Memory and context");
  const r = row(page, "compaction.auto");
  const toggle = r.getByRole("switch", { name: "Shorten long chats by itself" });
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await toggle.evaluate((b) => (b as HTMLButtonElement).click());
  await expect(r.getByRole("status")).toContainText("only a click or a key of yours");
  expect(mock.settingsHost!.writes).toEqual([]);
  await toggle.click();
  await expect(r.getByRole("status")).toContainText("Saved. New chats use it.");
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await expect(r.locator(".origin")).toHaveText("Yours");
  await r.getByRole("button", { name: "Undo" }).click();
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await expect(r.getByRole("status")).toContainText("Undone.");
  expect(mock.settingsHost!.writes.map((w) => w.value)).toEqual([false, undefined]);
});

test("a confirmed change: the host's sheet, Cancel focused, the confirm waits; then Recent changes lists it", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Permissions");
  await row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ }).click();
  const sheet = page.getByRole("dialog", { name: "Start new chats in Auto?" });
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Keep Manual" })).toBeFocused();
  await expect(sheet).toContainText("Haecceity asks before it saves this · asked from this page");
  await expect(sheet).toContainText("In Auto, new chats run commands and change files without asking you first.");
  // Focus stays in the sheet: the section list is inert.
  expect(await page.locator(".snav").evaluate((e) => (e as HTMLElement).inert)).toBe(true);
  const yes = sheet.getByRole("button", { name: "Start new chats in Auto" });
  await expect(yes).toBeEnabled(); // the end is on screen and 300 ms passed
  expect(mock.settingsHost!.writes).toEqual([]);
  await yes.click();
  await expect(sheet).toBeHidden();
  await expect(row(page, "tui.permission_mode").getByRole("status")).toContainText("It is also written in the window where Haecceity runs.");
  await expect(row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ })).toHaveAttribute("aria-checked", "true");
  expect(mock.settingsHost!.writes).toEqual([{ key: "tui.permission_mode", value: "auto", confirmed: true }]);
  await section(page, "Overview");
  await expect(page.locator('section[aria-labelledby="recent-h"]').getByRole("table")).toContainText("Manual → Auto");
});

test("the sheet by keyboard: Escape cancels; Tab to the confirm and Enter writes", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Permissions");
  const auto = row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ });
  await auto.click();
  const sheet = page.getByRole("dialog", { name: "Start new chats in Auto?" });
  await expect(sheet.getByRole("button", { name: "Keep Manual" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(sheet).toBeHidden();
  expect(mock.settingsHost!.writes).toEqual([]);
  await auto.click();
  await expect(sheet.getByRole("button", { name: "Keep Manual" })).toBeFocused();
  const yes = sheet.getByRole("button", { name: "Start new chats in Auto" });
  await expect(yes).toBeEnabled();
  for (let i = 0; i < 6 && !(await yes.evaluate((b) => b === document.activeElement)); i++) await page.keyboard.press("Tab");
  await expect(yes).toBeFocused();
  await page.waitForTimeout(300); // rule 9: Enter acts 250 ms after focus arrived by Tab
  await page.keyboard.press("Enter");
  await expect(sheet).toBeHidden();
  expect(mock.settingsHost!.writes).toEqual([{ key: "tui.permission_mode", value: "auto", confirmed: true }]);
});

test("Reset removes your value; a stale row shows the new value and saves nothing", async ({ page }) => {
  const mock = await open(page, { ...settingsOptions, settingsHost: { ...hostFixture, staleOnce: "learn.ledger" } });
  await section(page, "Providers and keys");
  const retries = row(page, "provider.max_retries");
  await expect(retries).toContainText("99 is outside what this page offers");
  await retries.getByRole("button", { name: "Reset" }).click();
  await expect(retries.getByRole("status")).toContainText("Back to the default (5)");
  await expect(retries.getByRole("button", { name: "Reset" })).toHaveCount(0);
  await section(page, "Memory and context");
  const ledger = row(page, "learn.ledger");
  await ledger.getByRole("switch").click();
  await expect(ledger.getByRole("status")).toHaveText("This was changed outside this page a moment ago. It now shows the new value. Choose again if you still want to change it.");
  await expect(ledger.getByRole("switch")).toHaveAttribute("aria-checked", "false");
  expect(mock.settingsHost!.writes.map((w) => w.key)).toEqual(["provider.max_retries"]);
});

test("Find a setting lands on a row by its label and by its name; the folded sections open by themselves", async ({ page }) => {
  await open(page);
  const find = page.getByRole("searchbox", { name: "Find a setting" });
  await find.fill("shorten long");
  await expect(page.getByRole("list", { name: "Settings found" })).toContainText("Shorten long chats by itself");
  await find.press("Escape");
  await expect(find).toHaveValue("");
  await find.fill("lsp.enabled");
  await expect(page.getByRole("list", { name: "Settings found" })).toContainText("lsp.enabled");
  await find.press("Enter");
  await expect(row(page, "lsp.enabled")).toBeFocused();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Code helpers");
  await expect(nav(page).locator("details.st-more-nav")).toHaveAttribute("open", "");
  // The name in the settings is in Details only.
  await expect(row(page, "lsp.enabled").locator(".sm")).not.toContainText("lsp.enabled");
  await row(page, "lsp.enabled").getByRole("button", { name: "Details" }).click();
  await expect(row(page, "lsp.enabled").locator(".st-details")).toContainText("lsp.enabled");
});

test("the palette finds a setting by its name and lands on its row", async ({ page }) => {
  await open(page);
  await page.keyboard.press("ControlOrMeta+k");
  const dialog = page.getByRole("dialog", { name: "Go to anything" });
  await dialog.getByRole("combobox").fill("verify.remind");
  await expect(dialog.getByRole("option", { name: /verify\.remind/ }).first()).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(row(page, "verify.remind")).toBeFocused();
});

test("the server switch is the project's choice, by a person's click only", async ({ page }) => {
  await open(page);
  await section(page, "Connections");
  const github = page.getByRole("list", { name: "MCP servers" }).locator("li", { hasText: "github" });
  const use = github.getByRole("switch", { name: "Use github in this project" });
  await use.evaluate((b) => (b as HTMLButtonElement).click());
  await page.waitForTimeout(300);
  await expect(use).toHaveAttribute("aria-checked", "true");
  await use.click();
  await expect(use).toHaveAttribute("aria-checked", "false");
  await expect(github).toContainText("Not used in this project");
});

test("narrow: the sections, then one section with a way back", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page);
  await expect(nav(page)).toBeVisible();
  await section(page, "Knowledge and chats");
  await expect(nav(page)).toBeHidden();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Knowledge and chats");
  await page.getByRole("button", { name: "‹ Settings" }).click();
  await expect(nav(page)).toBeVisible();
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(390);
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: Settings has no serious violation, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const found: string[] = [];
    const check = async (where: string) => {
      const result = await new AxeBuilder({ page }).analyze();
      found.push(...result.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `${where}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`));
    };
    await check("Overview");
    for (const name of ["Providers and keys", "Knowledge and chats", "Memory and context", "Code helpers", "Settings file", "Permissions"]) {
      await section(page, name);
      await check(name);
    }
    await row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await check("the confirmation");
    expect(found).toEqual([]);
  });
}
