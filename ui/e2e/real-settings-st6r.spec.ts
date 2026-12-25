// ST6r on the real binary (SETTINGS-UI.md §9.4, §9.5, §9.7; ST2's verbs): one flow per kind of change ST6r adds, the
// settings file read back after each. A web source turned off: a new entry of the map `web.sources`, from the real
// `/web sources` list. A change the page asks about first: chats on the map turned off (Keep them writes nothing).
// Plain characters: Never writes false, Automatic removes the key.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, pair, test, editor } from "./real-harness";
import type { Page } from "@playwright/test";

const fileOf = (home: string) => JSON.parse(readFileSync(join(home, "config/hae/hae.jsonc"), "utf8"));

async function openSettings(page: Page) {
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
}
const nav = (page: Page) => page.getByRole("navigation", { name: "Settings" });
const section = async (page: Page, name: string) => {
  const more = nav(page).locator("details.st-more-nav");
  if ((await more.locator("button", { hasText: name }).count()) && !(await more.evaluate((d) => (d as HTMLDetailsElement).open))) await more.locator("summary").click();
  await nav(page).getByRole("button", { name, exact: true }).click();
};
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);

test("a web source turned off is a new entry of your settings, and Undo takes it back", async ({ page, serve, provider }) => {
  await pair(page, serve);
  await openSettings(page);
  await section(page, "Web");
  await page.locator("details.st-more > summary").first().click();
  const sources = row(page, "web.sources");
  const first = sources.getByRole("switch").first();
  await expect(first).toHaveAttribute("aria-checked", "true");
  const name = (await first.getAttribute("aria-label"))!;
  await first.click();
  await expect(sources.getByRole("status")).toContainText("Saved. It applies the next time Haecceity starts.");
  await expect(first).toHaveAttribute("aria-checked", "false");
  const written = fileOf(serve.home).web.sources as Record<string, { enabled?: boolean }>;
  expect(Object.values(written)).toEqual([{ enabled: false }]);
  expect(JSON.stringify(fileOf(serve.home))).toContain(provider.url); // what the file held is kept
  await expect(page.locator(".sbody")).not.toContainText("_TOKEN");
  await sources.getByRole("button", { name: "Undo" }).click();
  await expect(sources.getByRole("switch", { name })).toHaveAttribute("aria-checked", "true");
  expect(Object.values((fileOf(serve.home).web?.sources ?? {}) as Record<string, { enabled?: boolean }>).some((s) => s.enabled === false)).toBe(false);
});

test("chats on the map: turning it off asks in the page; Keep them writes nothing, Turn off writes", async ({ page, serve }) => {
  await pair(page, serve);
  await openSettings(page);
  await section(page, "Knowledge and chats");
  const chats = row(page, "knowledge.chats.enabled");
  await chats.getByRole("switch").click();
  await chats.getByRole("group", { name: "Turn off chats on the map?" }).getByRole("button", { name: "Keep them" }).click();
  expect(fileOf(serve.home).knowledge?.chats?.enabled).toBeUndefined();
  await chats.getByRole("switch").click();
  await chats.getByRole("button", { name: "Turn off" }).click();
  await expect(chats.getByRole("status")).toContainText("Saved.");
  expect(fileOf(serve.home).knowledge.chats.enabled).toBe(false);
});

test("plain characters: Never writes false, Automatic removes the key", async ({ page, serve }) => {
  await pair(page, serve);
  await openSettings(page);
  await section(page, "Terminal");
  const ascii = row(page, "tui.ascii");
  await expect(ascii.getByRole("radio", { name: "Automatic" })).toHaveAttribute("aria-checked", "true");
  await ascii.getByRole("radio", { name: "Never" }).click();
  await expect(ascii.getByRole("radio", { name: "Never" })).toHaveAttribute("aria-checked", "true");
  expect(fileOf(serve.home).tui.ascii).toBe(false);
  await ascii.getByRole("radio", { name: "Automatic" }).click();
  await expect(ascii.getByRole("radio", { name: "Automatic" })).toHaveAttribute("aria-checked", "true");
  expect(fileOf(serve.home).tui?.ascii).toBeUndefined();
});
