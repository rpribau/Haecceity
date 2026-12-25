// ST6m on the real binary (SETTINGS-UI.md §9.4, §7.1; the host's `settings/*` with the server list): a server at an
// address and a program are added through the host's own confirmation into the person's server list (`mcp.json`), never
// their settings file; a limit in a server's sheet is a direct change written there; Remove takes it out. The file is
// read back after each step. No server is contacted: adding one writes its entry; only a new chat would start it.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, pair, test, editor } from "./real-harness";
import type { Page } from "@playwright/test";

const listOf = (home: string) => {
  const path = join(home, "config/hae/mcp.json");
  return existsSync(path) ? (JSON.parse(readFileSync(path, "utf8")) as { mcp: Record<string, Record<string, unknown>> }).mcp : {};
};
const settingsOf = (home: string) => readFileSync(join(home, "config/hae/hae.jsonc"), "utf8");

async function openConnections(page: Page) {
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections", exact: true }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Connections");
}

const add = (page: Page) => page.locator('[data-row="mcp-add"]').getByRole("button", { name: "Add a server" });
const servers = (page: Page) => page.getByRole("list", { name: "MCP servers" });

async function confirm(page: Page) {
  const sheet = page.getByRole("dialog");
  await expect(sheet).toBeVisible();
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await yes.scrollIntoViewIfNeeded();
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(sheet).toBeHidden();
}

test("add a server at an address and a program, change a limit, remove: the server list read back each time", async ({ page, serve }) => {
  await pair(page, serve);
  await openConnections(page);
  const settings = settingsOf(serve.home);

  // At an address: confirmed by the host, written to the server list only on its confirm.
  await add(page).click();
  await page.getByRole("button", { name: /^At an address/ }).click();
  await page.getByRole("textbox", { name: "Name" }).fill("wiki");
  await page.getByRole("textbox", { name: "Address" }).fill("https://mcp.wiki.example.com/mcp");
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.locator("#st-conf-h")).toHaveText("Add the server wiki?");
  expect(listOf(serve.home).wiki).toBeUndefined();
  await confirm(page);
  expect(listOf(serve.home).wiki).toEqual({ type: "remote", url: "https://mcp.wiki.example.com/mcp" });
  expect(settingsOf(serve.home)).toBe(settings);
  await expect(servers(page).locator("li", { hasText: "wiki" })).toContainText("Starts in your next chat");

  // A program on this computer, its arguments one per field.
  await add(page).click();
  await page.getByRole("button", { name: /^A program on this computer/ }).click();
  await page.getByRole("textbox", { name: "Name" }).fill("files");
  await page.getByRole("textbox", { name: "The program" }).fill("npx");
  await page.getByRole("button", { name: "Add an argument" }).click();
  await page.getByLabel("Argument 1", { exact: true }).fill("-y");
  await page.getByRole("button", { name: "Add an argument" }).click();
  await page.getByLabel("Argument 2", { exact: true }).fill("@modelcontextprotocol/server-filesystem");
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.locator("#st-conf-h")).toHaveText("Add a program as the server files?");
  await confirm(page);
  expect(listOf(serve.home).files).toEqual({ type: "local", command: ["npx", "-y", "@modelcontextprotocol/server-filesystem"] });

  // A limit in its sheet: direct, in the server list.
  await servers(page).getByRole("button", { name: "wiki", exact: true }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("wiki");
  const required = page.locator('[data-row="srv-required"]').getByRole("switch", { name: "Stop the chat when it cannot start" });
  await required.click();
  await expect(page.locator('[data-row="srv-required"]').getByRole("status")).toContainText("Saved. New chats use it.");
  expect(listOf(serve.home).wiki).toEqual({ type: "remote", url: "https://mcp.wiki.example.com/mcp", required: true });

  // Remove: direct, gone from the list.
  await page.getByRole("button", { name: "Remove wiki" }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Connections");
  await expect.poll(() => listOf(serve.home).wiki).toBeUndefined();
  expect(listOf(serve.home).files).toBeDefined();
  expect(settingsOf(serve.home)).toBe(settings);
});
