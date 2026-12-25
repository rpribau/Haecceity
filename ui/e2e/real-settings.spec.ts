// ST5 on the real binary (SETTINGS-UI.md §9, §6.3, §6.5; ST2's verbs): Settings changes the person's own settings file
// with no file, no JSON and no terminal. One direct change (a switch), its Undo, Reset (the key is removed, D6), and
// one confirmed change (Auto as the start mode) through the host's own confirmation; Recent changes lists them. The
// file is read back after each step; what the file held before (the provider's address) is still there.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, pair, test, editor } from "./real-harness";
import type { Page } from "@playwright/test";

const fileOf = (home: string) => readFileSync(join(home, "config/hae/hae.jsonc"), "utf8");

async function openSettings(page: Page) {
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
}
const section = (page: Page, name: string) => page.getByRole("navigation", { name: "Settings" }).getByRole("button", name === "Overview" ? { name: /^Overview/ } : { name, exact: true }).click();
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);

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
