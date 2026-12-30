// T92 (test-STR4, docs/bugs/T92-round.md): a typed secret and a sign-in in the built bundle, with real clicks and keys,
// against the mock wire. A finding is a `test.fail` with its number in the title.
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";

const SECRET = "planted-t92-browser-secret";

async function open(page: Page, options: MockWireOptions = settingsOptions) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections", exact: true }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Connections");
  return mock;
}
const box = (page: Page, id: string) => page.getByRole("group", { name: `Signing in to ${id}` });

test("a typed secret is in no storage, address, history or element of the page after it is saved, refused or left", async ({ page }) => {
  const said: string[] = [];
  page.on("console", (m) => void said.push(m.text()));
  const mock = await open(page);
  await page.locator('[data-row="connections"]').or(page.locator(".sbody")).getByRole("button", { name: "linear", exact: true }).first().click();
  const needs = page.locator('[data-row="srv-needs"]');
  const everywhere = async () =>
    (await page.content()) +
    (await page.evaluate(async () => {
      const dbs = await indexedDB.databases();
      const caches_ = "caches" in window ? await caches.keys() : [];
      const fields = [...document.querySelectorAll("input, textarea")].map((e) => (e as HTMLInputElement).value);
      return JSON.stringify([{ ...localStorage }, { ...sessionStorage }, document.cookie, location.href, history.state, dbs, caches_, fields, performance.getEntries().map((e) => e.name)]);
    }));
  // Left with Cancel.
  await needs.getByRole("button", { name: "Add its value: X-Team" }).click();
  await page.keyboard.type(SECRET);
  // While it is typed, the page's own text and a copy do not hold it.
  await page.keyboard.press("ControlOrMeta+a");
  expect(await page.evaluate(() => String(getSelection()))).not.toContain(SECRET);
  expect(await page.content()).not.toContain(SECRET);
  await needs.getByRole("button", { name: "Cancel" }).click();
  expect(await everywhere()).not.toContain(SECRET);
  // Opened again: empty. A script's submit and click save nothing.
  await needs.getByRole("button", { name: "Add its value: X-Team" }).click();
  await expect(page.locator('input[type="password"]')).toHaveValue("");
  await page.keyboard.type(SECRET);
  await page.evaluate(() => {
    const form = document.querySelector('input[type="password"]')!.closest("form");
    form?.requestSubmit();
    form?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });
  expect(mock.settingsHost!.secrets).toHaveLength(0);
  // Saved by the person's key.
  await page.locator('input[type="password"]').focus();
  await page.keyboard.press("Enter");
  await expect(needs.getByRole("status")).toContainText("Kept as a secret");
  expect(await everywhere()).not.toContain(SECRET);
  expect(said.join("\n")).not.toContain(SECRET);
});

for (const how of ["a double click", "a held Enter"] as const) {
  test(`${how} on Sign in opens nothing: the address is there to be read first`, async ({ page }) => {
    const opened: string[] = [];
    await page.context().route(/^https:\/\//, (route) => (opened.push(route.request().url()), route.fulfill({ body: "x" })));
    const mock = await open(page);
    await page.getByRole("button", { name: "Sign in to linear" }).click();
    const it = box(page, "linear");
    await it.getByRole("button", { name: "Cancel" }).click();
    const again = it.getByRole("button", { name: "Sign in to linear" });
    await expect(again).toBeVisible();
    if (how === "a double click") {
      const b = (await again.boundingBox())!;
      const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
      await page.mouse.click(x, y);
      await page.waitForTimeout(120);
      await page.mouse.click(x, y);
    } else {
      await again.focus();
      for (let i = 0; i < 12; i++) {
        await page.keyboard.down("Enter"); // each repeat of a held key
        await page.waitForTimeout(40);
      }
      await page.keyboard.up("Enter");
    }
    await page.waitForTimeout(300);
    expect(opened).toEqual([]);
    expect(mock.settingsHost!.signInsAsked.filter((a) => a.startsWith("signin/start"))).toHaveLength(2);
  });
}

test("a very long address hides neither its host, the warning nor the way out, at 390 px", async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, baseURL: "http://127.0.0.1:4173" });
  const page = await context.newPage();
  const host = `accounts.famous.example.${"a".repeat(60)}.${"b".repeat(60)}.evil.example`;
  const address = `https://${host}/${"path/".repeat(700)}`;
  await open(page, { ...settingsOptions, settingsHost: { ...settingsOptions.settingsHost!, signInAnswer: () => ({ open: `${address}?x=1`, address, elsewhere: host }) } });
  await page.getByRole("button", { name: "Sign in to linear" }).click();
  const it = box(page, "linear");
  await expect(it.locator(".si-address")).toHaveText(address);
  await expect(it.locator(".swarn b")).toHaveText(host);
  for (const part of [it.locator(".si-address"), it.locator(".swarn b")]) {
    // Nothing is cut: no clipping, no ellipsis, no line limit.
    expect(await part.evaluate((e) => [e.scrollWidth <= e.clientWidth + 1 || getComputedStyle(e).display === "inline", getComputedStyle(e).textOverflow])).toEqual([true, "clip"]);
  }
  await it.getByRole("button", { name: "Cancel" }).scrollIntoViewIfNeeded();
  await expect(it.getByRole("button", { name: "Cancel" })).toBeInViewport();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await context.close();
});
