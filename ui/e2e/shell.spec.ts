import { AxeBuilder } from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

const ready = (page: import("@playwright/test").Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");

test("a pairing link pairs, hides the secret and connects; no rail, no status bar", async ({ page }) => {
  await installMockWire(page);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.getByRole("heading", { name: "my-project", level: 2 })).toBeVisible();
  expect(page.url()).not.toContain("pair=");
  expect(await page.evaluate(() => localStorage.getItem("hae.token"))).toBe(MOCK_DEFAULTS.token);
  await expect(page.getByRole("navigation")).toHaveCount(1);
  await expect(page.getByRole("navigation", { name: "Chats and places" })).toBeVisible();
  await expect(page.getByRole("main", { name: "Transcript" })).toBeVisible();
  await expect(page.getByRole("form", { name: "Composer" })).toBeVisible();
  await expect(page.getByRole("contentinfo")).toHaveCount(0);
  await ready(page);
  await expect(page.getByRole("main", { name: "Transcript" }).getByRole("log", { name: "Turns" })).toHaveAttribute("aria-live", "off");

  // A reload reuses the token; the used link does not pair again.
  await page.reload();
  await ready(page);
});

test("the sidebar: the five places, Review only while something waits, the header is the place", async ({ page }) => {
  await installMockWire(page);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await ready(page);
  const nav = page.getByRole("navigation", { name: "Chats and places" });
  for (const name of ["New chat", /Go to anything/, "Knowledge", "Settings"]) await expect(nav.getByRole("button", { name })).toBeVisible();
  await expect(nav.getByRole("button", { name: /^Review/ })).toHaveCount(0);
  await nav.getByRole("button", { name: "Settings" }).click();
  await expect(page.getByRole("main", { name: "Settings" }).getByRole("heading", { level: 1 })).toHaveText("Settings");
  await expect(nav.getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "page");
  await expect(page.getByRole("main", { name: "Transcript" })).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("main", { name: "Settings" })).toHaveCount(0);
  await expect(page.getByRole("main", { name: "Transcript" })).toBeVisible();
  await expect(nav.getByRole("button", { name: "Settings" })).toBeFocused();
});

test("without a link the page says how to pair", async ({ page }) => {
  await installMockWire(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Open the link from your terminal" })).toBeVisible();
});

test("a used or wrong link is refused in words", async ({ page }) => {
  await installMockWire(page);
  await page.goto("/#pair=wrong-secret-0123456789");
  await expect(page.getByRole("main").getByRole("heading", { name: "That link was already used" })).toBeVisible();
});

test("narrow width: the sidebar is a sheet from the menu button; Esc closes it", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await installMockWire(page);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await ready(page);
  const nav = page.getByRole("navigation", { name: "Chats and places" });
  await expect(nav).toBeHidden();
  await expect(page.getByRole("form", { name: "Composer" })).toBeVisible();
  await expect(page.locator(".key-hints")).toBeHidden();
  await page.getByRole("button", { name: "Chats and places" }).click();
  await expect(nav).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(nav).toBeHidden();
  await page.getByRole("button", { name: "Chats and places" }).click();
  await nav.getByRole("button", { name: "Knowledge" }).click();
  await expect(nav).toBeHidden();
  await expect(page.getByRole("main", { name: "Knowledge" })).toBeVisible();
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: no violation on the shell, the palette, a place and the narrow sheet, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await installMockWire(page, { sessions: [{ id: "ses_a", title: "Fix the flaky test", updated_ms: Date.now() - 1000, history: [] }] });
    await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
    await ready(page);
    const scan = async (where: string) => {
      await page.evaluate(() => Promise.all(document.getAnimations().map((a) => a.finished)));
      // WCAG A and AA (the best-practice rules are the knowledge explorer's own suite).
      const r = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
      return r.violations.map((v) => `${where}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
    };
    const found = [...(await scan("shell"))];
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByRole("dialog", { name: "Go to anything" }).getByRole("combobox").fill("e");
    found.push(...(await scan("palette")));
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Settings" }).click();
    found.push(...(await scan("settings")));
    await page.setViewportSize({ width: 390, height: 800 });
    await page.getByRole("button", { name: "Chats and places" }).click();
    await expect(page.getByRole("navigation", { name: "Chats and places" })).toBeInViewport({ ratio: 1 });
    found.push(...(await scan("sheet")));
    expect(found).toEqual([]);
  });
}
