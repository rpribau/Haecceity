// Settings › Connections (SETTINGS-UI.md §9.4, ST6m) against the mock wire's pretend host, with real (trusted) clicks:
// Add a server at an address and as a program through the host's confirmation (a script's click saves nothing, the
// confirm waits for its gate), a server's sheet (the tools it offers, required, a wait) as direct changes, Remove, the
// registry's switch, the keyboard path, the narrow form and axe in both themes over every screen.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";

async function open(page: Page) {
  const mock = await installMockWire(page, settingsOptions);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections", exact: true }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Connections");
  return mock;
}

const h2 = (page: Page) => page.getByRole("heading", { level: 2 });
const addButton = (page: Page) => page.locator('[data-row="mcp-add"]').getByRole("button", { name: "Add a server" });
const servers = (page: Page) => page.getByRole("list", { name: "MCP servers" });
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);

/** The host's confirmation: its gate opens after 300 ms with its end on screen. */
async function confirmWith(page: Page, yes: string) {
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  const button = dialog.getByRole("button", { name: yes });
  await button.scrollIntoViewIfNeeded();
  await expect(button).toBeEnabled();
  await button.click();
  await expect(dialog).toHaveCount(0);
}

test("a server at an address: the form, the host's confirmation, written once, listed for the next chat", async ({ page }) => {
  const mock = await open(page);
  await addButton(page).click();
  await expect(h2(page)).toHaveText("Add a server");
  await page.getByRole("button", { name: /^At an address/ }).click();
  await expect(h2(page)).toHaveText("A server at an address");
  await expect(h2(page)).toBeFocused();
  await page.getByRole("textbox", { name: "Name" }).fill("github");
  await page.getByRole("textbox", { name: "Address" }).fill("https://mcp.wiki.example.com/mcp");
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("alert")).toHaveText("Another server is called github. Choose another name.");
  await page.getByRole("textbox", { name: "Name" }).fill("wiki");
  // A script's submit or click is not a person's: nothing is asked, nothing is written.
  await page.locator(".sbody form").evaluate((f) => (f as HTMLFormElement).requestSubmit());
  await page.getByRole("button", { name: "Next" }).evaluate((b) => (b as HTMLButtonElement).click());
  await expect(page.getByRole("alert")).toContainText("only a click or a key of yours");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.locator("#st-conf-h")).toHaveText("Add the server wiki?");
  await expect(page.getByRole("dialog")).toContainText("https://mcp.wiki.example.com/mcp");
  expect(mock.settingsHost!.writes).toEqual([]);
  await confirmWith(page, "Add the server wiki");
  await expect(h2(page)).toHaveText("Connections");
  const wiki = servers(page).locator("li", { hasText: "wiki" });
  await expect(wiki).toContainText("Starts in your next chat");
  expect(mock.settingsHost!.writes).toEqual([{ key: "mcp.wiki", value: { type: "remote", url: "https://mcp.wiki.example.com/mcp" }, confirmed: true }]);
});

test("a program on this computer, by keyboard: its arguments one per field, Cancel keeps the form, then confirmed", async ({ page }) => {
  const mock = await open(page);
  await addButton(page).focus();
  await page.keyboard.press("Enter");
  await expect(h2(page)).toBeFocused();
  await page.keyboard.press("Tab"); // From the registry
  await page.keyboard.press("Tab"); // At an address
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: /^A program on this computer/ })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(h2(page)).toHaveText("A program on this computer");
  await expect(h2(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("textbox", { name: "Name" })).toBeFocused();
  await page.keyboard.type("files");
  await page.getByRole("textbox", { name: "The program" }).fill("npx");
  await page.getByRole("button", { name: "Add an argument" }).click();
  await page.getByLabel("Argument 1", { exact: true }).fill("-y");
  await page.getByRole("button", { name: "Add an argument" }).click();
  await page.getByLabel("Argument 2", { exact: true }).fill("@modelcontextprotocol/server-filesystem");
  await page.getByRole("textbox", { name: "The program" }).press("Enter");
  const dialog = page.getByRole("dialog");
  await expect(dialog.locator("#st-conf-h")).toHaveText("Add a program as the server files?");
  await expect(dialog).toContainText("npx -y @modelcontextprotocol/server-filesystem");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(h2(page)).toHaveText("A program on this computer");
  await expect(page.getByLabel("Argument 2", { exact: true })).toHaveValue("@modelcontextprotocol/server-filesystem");
  expect(mock.settingsHost!.writes).toEqual([]);
  await page.getByRole("button", { name: "Next" }).click();
  await confirmWith(page, "Add a program as the server files");
  expect(mock.settingsHost!.writes).toEqual([{ key: "mcp.files", value: { type: "local", command: ["npx", "-y", "@modelcontextprotocol/server-filesystem"] }, confirmed: true }]);
});

test("a server's sheet: tools, required and a wait are direct; a project's server is only shown; Remove", async ({ page }) => {
  const mock = await open(page);
  await servers(page).getByRole("button", { name: "github", exact: true }).click();
  await expect(h2(page)).toHaveText("github");
  await expect(row(page, "srv-what")).toContainText("https://api.githubcopilot.com/…");
  const required = row(page, "srv-required").getByRole("switch", { name: "Stop the chat when it cannot start" });
  await required.evaluate((b) => (b as HTMLButtonElement).click());
  await expect(row(page, "srv-required").getByRole("status")).toContainText("only a click or a key of yours");
  await required.click();
  await expect(required).toHaveAttribute("aria-checked", "true");
  await expect(row(page, "srv-required").getByRole("status")).toContainText("Saved. New chats use it.");
  const tools = row(page, "srv-tools");
  await tools.getByRole("radio", { name: "Only these" }).click();
  await tools.getByLabel("create_pr").check();
  await tools.getByRole("button", { name: "Save" }).click();
  await expect(page.locator('[data-row="srv-tools"]').getByRole("radio", { name: "Only these" })).toHaveAttribute("aria-checked", "true");
  await page.locator(".sbody details.st-more > summary", { hasText: /^More$/ }).click();
  const wait = row(page, "srv-wait-tool").locator("input");
  await wait.fill("30");
  await wait.press("Enter");
  await expect(row(page, "srv-wait-tool").getByRole("status")).toContainText("Saved.");
  expect(mock.settingsHost!.writes).toEqual([
    { key: "mcp.github.required", value: true, confirmed: false },
    { key: "mcp.github.include", value: ["create_pr"], confirmed: false },
    { key: "mcp.github.tool_timeout_ms", value: 30000, confirmed: false },
  ]);
  await page.getByRole("button", { name: "‹ Connections" }).click();
  await servers(page).getByRole("button", { name: "docs", exact: true }).click();
  await expect(page.locator(".sbody .lede")).toContainText("set by this project");
  await expect(page.getByRole("button", { name: /^Remove/ })).toHaveCount(0);
  await expect(row(page, "srv-required").getByRole("switch")).toHaveCount(0);
  await page.getByRole("button", { name: "‹ Connections" }).click();
  await servers(page).getByRole("button", { name: "linear", exact: true }).click();
  await expect(row(page, "srv-signin").getByRole("button", { name: "Sign in to linear" })).toBeVisible();
  await page.getByRole("button", { name: "Remove linear" }).click();
  await expect(h2(page)).toHaveText("Connections");
  await expect(servers(page).locator("li", { hasText: "linear" })).toContainText("Removed: this chat keeps it until it ends");
  expect(mock.settingsHost!.writes.at(-1)).toEqual({ key: "mcp.linear", value: undefined, confirmed: false });
});

test("what it needs to sign in: a value typed once, a new header confirmed, removed; axe with the field open (ST7a)", async ({ page }) => {
  const mock = await open(page);
  const SECRET = "planted-e2e-secret";
  await servers(page).getByRole("button", { name: "linear", exact: true }).click();
  const needs = row(page, "srv-needs");
  await expect(needs.locator("li")).toContainText("Not set");
  await needs.getByRole("button", { name: "Add its value: X-Team" }).click();
  const field = page.getByRole("textbox", { name: "The value of X-Team" });
  await expect(field).toBeFocused();
  await expect(field).toHaveAttribute("type", "password");
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    // The buttons fade between the two themes' colours, from the next frame on: measured when they are there.
    await page.evaluate(async () => {
      for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
      await Promise.all(document.getAnimations().map((x) => x.finished));
    });
    expect((await new AxeBuilder({ page }).include(".sbody").analyze()).violations).toEqual([]);
  }
  await page.keyboard.type(SECRET);
  await page.keyboard.press("Enter");
  await expect(needs.getByRole("status")).toContainText("Kept as a secret. It is never shown again. New chats use it.");
  await expect(needs.locator("li .st")).toHaveText("Set");
  // A name the server does not have: the host's confirmation, which names it and not the value.
  await needs.getByRole("button", { name: "Add a header" }).click();
  await page.getByRole("textbox", { name: "The header's name" }).fill("X-Key");
  await page.getByLabel("Its value").fill(SECRET);
  await page.getByRole("button", { name: "Save as a secret" }).click();
  await expect(page.locator("#st-conf-h")).toHaveText("Give linear a new header?");
  await expect(page.getByRole("dialog")).toContainText("X-Key");
  await expect(page.getByRole("dialog")).not.toContainText(SECRET);
  expect(mock.settingsHost!.secrets).toHaveLength(1);
  await confirmWith(page, "Give linear a new header");
  await expect(needs.locator("li")).toHaveCount(2);
  await needs.getByRole("button", { name: "Remove X-Team" }).click();
  await expect(needs.locator("li")).toHaveCount(1);
  expect(mock.settingsHost!.secrets.map((s) => [s.name, s.length])).toEqual([["X-Team", SECRET.length], ["X-Key", SECRET.length]]);
  expect(await page.content()).not.toContain(SECRET);
});

test("the registry's switch is a direct change, at once", async ({ page }) => {
  const mock = await open(page);
  const r = row(page, "mcp_catalog.enabled");
  await r.getByRole("switch", { name: "Look for servers in the registry" }).click();
  await expect(r.getByRole("status")).toContainText("Saved.");
  expect(mock.settingsHost!.writes).toEqual([{ key: "mcp_catalog.enabled", value: false, confirmed: false }]);
});

test("narrow: a server's sheet and Add a server fit 390 px", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page);
  await servers(page).getByRole("button", { name: "github", exact: true }).click();
  const fits = async () => expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await fits();
  await page.getByRole("button", { name: "‹ Connections" }).click();
  await addButton(page).click();
  await page.getByRole("button", { name: /^A program on this computer/ }).click();
  await fits();
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: Connections and its sheets have no serious violation, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const found: string[] = [];
    const check = async (where: string) => {
      const result = await new AxeBuilder({ page }).analyze();
      found.push(...result.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `${where}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`));
    };
    await check("Connections");
    await servers(page).getByRole("button", { name: "github", exact: true }).click();
    await check("the sheet");
    await page.getByRole("button", { name: "‹ Connections" }).click();
    await addButton(page).click();
    await check("Add a server");
    await page.getByRole("button", { name: /^A program on this computer/ }).click();
    await page.getByRole("button", { name: "Add an argument" }).click();
    await check("a program");
    await page.getByRole("textbox", { name: "Name" }).fill("files");
    await page.getByRole("textbox", { name: "The program" }).fill("npx");
    await page.getByRole("button", { name: "Next" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await check("the confirmation");
    expect(found).toEqual([]);
  });
}
