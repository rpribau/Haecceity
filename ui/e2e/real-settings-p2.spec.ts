// Package SET-P2 on the real binary: a rule and a check command are saved in the page, read back from the settings file
// in the temporary HOME, and the next chat asks by the rule. The provider is the scripted fake on loopback.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import ts from "typescript";
import { answer, calls } from "./mock-provider";
import { backToChat, editor, expect, pair, send, test, transcript } from "./real-harness";

const fileOf = (home: string) => readFileSync(join(home, "config/hae/hae.jsonc"), "utf8");
// eslint-disable-next-line @typescript-eslint/no-explicit-any
const settingsOf = (home: string): any => ts.parseConfigFileTextToJson("hae.jsonc", fileOf(home)).config;

const section = async (page: Page, name: string) => {
  const nav = page.getByRole("navigation", { name: "Settings" });
  const more = nav.locator("details.st-more-nav");
  if ((await more.locator("button", { hasText: name }).count()) && !(await more.evaluate((d) => (d as HTMLDetailsElement).open))) await more.locator("summary").click();
  await nav.getByRole("button", { name, exact: true }).click();
  await expect(page.locator("#set-h")).toHaveText(name);
};
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);
async function confirm(page: Page) {
  const sheet = page.getByRole("dialog");
  await expect(sheet).toBeVisible();
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await yes.scrollIntoViewIfNeeded();
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(sheet).toBeHidden();
}

test("P2: a rule and a check command are saved, and the next chat asks by the rule", async ({ page, serve, provider }) => {
  writeFileSync(join(serve.project, "notes.txt"), "secret plans\n");
  await pair(page, serve);
  await backToChat(page);
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();

  await section(page, "Permissions");
  const rules = row(page, "permission");
  const table = rules.getByRole("table", { name: "Your rules", exact: true });
  const what = rules.getByRole("textbox", { name: "What matches (empty: everything)" });
  const tool = rules.getByRole("combobox", { name: "Tool" });
  // A rule that only asks is saved at once.
  await tool.selectOption("read");
  await what.pressSequentially("*.txt");
  await rules.getByRole("button", { name: "Ask first" }).click();
  await expect(table.getByRole("row")).toHaveCount(2);
  await expect(what).toHaveValue("");
  expect(settingsOf(serve.home).permission).toEqual({ read: { "*.txt": "ask" } });
  // One that asks less waits for the host's own view.
  await tool.selectOption("bash");
  await what.pressSequentially("echo *");
  await rules.getByRole("button", { name: "Allow without asking…" }).click();
  await expect(page.getByRole("dialog")).toContainText("Run a command: echo * → Allow without asking");
  expect(settingsOf(serve.home).permission.bash).toBeUndefined();
  await confirm(page);
  await expect(table.getByRole("row")).toHaveCount(3);
  // Order: moving the command above the read is the order of the file.
  await rules.getByRole("button", { name: "Move up: Run a command, echo *" }).click();
  const moved = page.getByRole("dialog");
  await expect(table.or(moved).first()).toBeVisible();
  if (await moved.isVisible()) await confirm(page);
  await expect(table.getByRole("row").nth(1)).toContainText("echo *");
  expect(Object.keys(settingsOf(serve.home).permission)).toEqual(["bash", "read"]);
  // What the file held beside the rules is kept.
  expect(settingsOf(serve.home).provider.base_url).toBe(provider.url);
  // Usable at 390 px (nothing to scroll sideways) and no axe violation in either theme.
  await page.setViewportSize({ width: 390, height: 844 });
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    // `.st-quiet` is every row's Reset and Details (settings.css): 4.43 to 1 in the dark theme, not this package's.
    // Polled: the buttons fade from one theme's colours to the other's.
    await expect.poll(async () => (await new AxeBuilder({ page }).include(".sbody").exclude(".st-quiet").analyze()).violations).toEqual([]);
    await rules.screenshot({ path: `test-results/p2-rules-${colorScheme}.png` });
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.setViewportSize({ width: 1280, height: 720 });

  await section(page, "Checks");
  const check = row(page, "verify.command").getByRole("textbox");
  await check.pressSequentially("test -f notes.txt");
  await check.press("Enter");
  expect(settingsOf(serve.home).verify?.command).toBeUndefined();
  await confirm(page);
  expect(settingsOf(serve.home).verify.command).toBe("test -f notes.txt");

  // The next chat: the mode reads without asking, the rule asks.
  await backToChat(page);
  const before = page.url();
  await send(page, "/new");
  await expect.poll(() => page.url()).not.toBe(before);
  provider.push(calls(["r1", "read", { filePath: join(serve.project, "notes.txt") }]), answer("read it"));
  await send(page, "read the notes");
  const card = transcript(page).locator("section.ask");
  await expect(card).toContainText("notes.txt");
  await card.getByRole("button", { name: / once$/ }).click();
  await expect(transcript(page)).toContainText("read it");
});
