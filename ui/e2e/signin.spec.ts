// Signing in to a server and to a forge from Settings (SETTINGS-UI.md §8.5, ST7b, ST7c) against the pretend host, with
// real (trusted) clicks: from the list to the sheet, the address read before the tab opens, the new tab on the person's
// click only and without a way back to the page, the end, sign out; another host named; the keyboard; axe.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";
import { teamOptions } from "./team-settings-fixtures";

async function open(page: Page, tab: "Connections" | "Team and forges", options: MockWireOptions, answer?: { elsewhere?: string; code?: string; open?: string; address?: string }) {
  const mock = await installMockWire(page, answer ? { ...options, settingsHost: { ...options.settingsHost!, signInAnswer: () => answer } } : options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: tab, exact: true }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText(tab);
  return mock;
}

/** Every page the browser is sent to outside the app, answered here: nothing leaves this machine. */
async function elsewhere(page: Page): Promise<string[]> {
  const opened: string[] = [];
  await page.context().route(/^https:\/\//, (route) => {
    opened.push(route.request().url());
    return route.fulfill({ contentType: "text/html", body: "<title>a sign-in page</title><p id=o></p><script>document.getElementById('o').textContent = String(window.opener)</script>" });
  });
  return opened;
}

const box = (page: Page, id: string) => page.getByRole("group", { name: `Signing in to ${id}` });

test("a server: from the list to its sheet, the address read before the click, a new tab, done, sign out", async ({ page }) => {
  const opened = await elsewhere(page);
  const mock = await open(page, "Connections", settingsOptions);
  await page.getByRole("button", { name: "Sign in to linear" }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("linear");
  const it = box(page, "linear");
  await expect(it).toContainText("https://linear/authorize");
  await page.waitForTimeout(300);
  expect(opened).toEqual([]); // nothing opens by itself
  const [tab] = await Promise.all([page.context().waitForEvent("page"), it.getByRole("link", { name: "Open it in a new tab" }).click()]);
  await expect(tab.locator("#o")).toHaveText("null"); // no way back to the page
  expect(opened[0]).toBe("https://linear/authorize?state=abc");
  await expect(it).toContainText("Finish signing in in the new tab…");
  mock.settingsHost!.endSignIn("done");
  await expect(it).toContainText("Signed in");
  await it.getByRole("button", { name: "Sign out of linear" }).click();
  await expect(it.getByRole("button", { name: "Sign in to linear" })).toBeVisible();
  expect(mock.settingsHost!.signInsAsked.filter((a) => !a.startsWith("signin/status"))).toEqual(["signin/start mcp linear", "signin/out mcp linear"]);
});

test("another host is named, cancelled by the keyboard, and the keyboard stays there", async ({ page }) => {
  await open(page, "Connections", settingsOptions, { open: "https://login.example/a?x=1", address: "https://login.example/a", elsewhere: "login.example" });
  await page.getByRole("button", { name: "Sign in to linear" }).click();
  const it = box(page, "linear");
  await expect(it).toContainText("it is on login.example. Go on only if you expect that.");
  await it.getByRole("button", { name: "Cancel" }).focus();
  await page.keyboard.press("Enter");
  await expect(it).toContainText("Signing in was cancelled. Nothing changed.");
  await expect(it).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(it.getByRole("button", { name: "Sign in to linear" })).toBeFocused();
});

test("github.com with a code, and a Gitea in its sheet, whose settings wait", async ({ page }) => {
  const opened = await elsewhere(page);
  const mock = await open(page, "Team and forges", teamOptions(), { code: "WDJB-MJHT" });
  await page.getByRole("button", { name: "Sign in to github.com" }).click();
  await expect(box(page, "github.com")).toContainText("Type this code there: WDJB-MJHT");
  await box(page, "github.com").getByRole("button", { name: "Cancel" }).click();
  await expect(box(page, "github.com")).toContainText("Signing in was cancelled.");
  await page.getByRole("button", { name: "Open git.home.lan" }).click();
  await expect(page.locator('[data-row="forge-app"]')).toContainText("Its sign-in app");
  await box(page, "git.home.lan").getByRole("button", { name: "Sign in to git.home.lan" }).click();
  await expect(box(page, "git.home.lan")).toContainText("https://git.home.lan/authorize");
  await expect(page.locator('[data-row="forge-app"]')).toHaveCount(0);
  expect(opened).toEqual([]);
  mock.settingsHost!.endSignIn("done");
  await expect(box(page, "git.home.lan")).toContainText("Signed in");
});

for (const colorScheme of ["light", "dark"] as const) {
  test(`axe finds nothing while a sign-in waits, in ${colorScheme}`, async ({ browser }) => {
    const context = await browser.newContext({ colorScheme, viewport: { width: 390, height: 844 }, baseURL: "http://127.0.0.1:4173" });
    const page = await context.newPage();
    await open(page, "Team and forges", teamOptions(), { code: "WDJB-MJHT", open: `https://login.example/${"a".repeat(200)}?x=1`, address: `https://login.example/${"a".repeat(200)}`, elsewhere: "login.example" });
    await page.getByRole("button", { name: "Sign in to github.com" }).click();
    await expect(box(page, "github.com")).toContainText("WDJB-MJHT");
    const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa"]).analyze();
    expect(violations).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await context.close();
  });
}
