// Settings (UI-DESIGN-2 §5.3, plan W5b) against the mock wire, which answers S1's data from e2e/settings-fixtures.ts:
// origin chips, Needs you, Find a setting and the palette landing on a row, a save through `/config set` with Undo,
// the MCP switch, the narrow drill-in, and axe in both themes.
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
  await expect(page.locator(".place")).toHaveAccessibleName(/Settings/);
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  return mock;
}

const section = (page: Page, name: string) => page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name, exact: true }).click();
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);

test("Overview: Needs you with where to act, At a glance with origins and who receives your turns", async ({ page }) => {
  await open(page);
  const needs = page.locator('section[aria-labelledby="needs-h"]');
  await expect(needs).toContainText("openrouter has no key");
  await expect(needs).toContainText("Set OPENROUTER_API_KEY where hae serve runs");
  await expect(needs).toContainText("linear needs you to sign in");
  await expect(needs).toContainText("1 config warning");
  const glance = page.locator('section[aria-labelledby="glance-h"]');
  await expect(glance).toContainText("Who receives your turns");
  await expect(glance.locator(".origin").first()).toContainText("Your config");
  await needs.getByRole("button", { name: /openrouter has no key/ }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Providers and keys");
});

test("rows carry their origin chip and the exact change, key state by variable name only", async ({ page }) => {
  await open(page);
  await section(page, "Verification");
  await expect(row(page, "verify.protected").locator(".origin")).toContainText("Project");
  await expect(row(page, "verify.protected").locator(".how-text")).toHaveText(`"verify": { "protected": ["tests/**"] }`);
  await section(page, "Providers and keys");
  const providers = page.getByRole("table", { name: "Providers" });
  await expect(providers).toContainText("OPENROUTER_API_KEY");
  await expect(providers).toContainText("Not set");
});

test("Find a setting lands on the row by its label and by its key; Esc clears the search", async ({ page }) => {
  await open(page);
  const find = page.getByRole("searchbox", { name: "Find a setting" });
  await find.fill("compact long");
  await expect(page.getByRole("list", { name: "Settings found" })).toContainText("Compact long chats");
  await find.press("Escape");
  await expect(find).toHaveValue("");
  await find.fill("lsp.enabled");
  await find.press("Enter");
  await expect(row(page, "lsp.enabled")).toBeFocused();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Language servers and hooks");
});

test("the palette finds a setting by its key and lands on its row", async ({ page }) => {
  await open(page);
  await page.keyboard.press("ControlOrMeta+k");
  const dialog = page.getByRole("dialog", { name: "Go to anything" });
  await dialog.getByRole("combobox").fill("verify.remind");
  await expect(dialog.getByRole("option", { name: /verify\.remind/ }).first()).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(row(page, "verify.remind")).toBeFocused();
});

test("a switch saves to your config through /config set; a script's click saves nothing; Undo puts it back", async ({ page }) => {
  await open(page);
  await section(page, "Language servers and hooks");
  const lsp = row(page, "lsp.enabled");
  const toggle = lsp.getByRole("switch");
  await expect(toggle).toHaveAttribute("aria-checked", "false");
  await toggle.evaluate((b) => (b as HTMLButtonElement).click());
  await expect(lsp.getByRole("status")).toContainText("only a click or a key of yours");
  await expect(lsp.locator(".origin")).toContainText("Default");
  await toggle.click();
  await expect(lsp.getByRole("status")).toContainText("saved to ~/.config/hae/hae.jsonc");
  await expect(toggle).toHaveAttribute("aria-checked", "true");
  await expect(lsp.locator(".origin")).toContainText("Your config");
  await lsp.getByRole("button", { name: "Undo" }).click();
  await expect(toggle).toHaveAttribute("aria-checked", "false");
});

test("the MCP switch is the project's choice, by a person's click only", async ({ page }) => {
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
  const nav = page.getByRole("navigation", { name: "Settings" });
  await expect(nav).toBeVisible();
  await section(page, "Knowledge");
  await expect(nav).toBeHidden();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Knowledge");
  await page.getByRole("button", { name: "‹ Settings" }).click();
  await expect(nav).toBeVisible();
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(390);
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: Settings has no serious violation, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const found: string[] = [];
    for (const name of [null, "Providers and keys", "Knowledge", "Language servers and hooks", "Permissions"]) {
      if (name) await section(page, name);
      const result = await new AxeBuilder({ page }).analyze();
      found.push(
        ...result.violations
          .filter((v) => v.impact === "serious" || v.impact === "critical")
          .map((v) => `${name ?? "Overview"}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`),
      );
    }
    expect(found).toEqual([]);
  });
}
