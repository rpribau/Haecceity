// T89 (test-RET3, docs/bugs/T89-round.md), part 2: T85-007 (a field saves on leaving only after a person's own
// change) tried with shapes its tests do not use, in the built bundle against the mock wire. A finding is a
// `test.fail` with its number in the title: it runs, it must fail, and it turns red when it is fixed.
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";

async function open(page: Page, options: MockWireOptions = settingsOptions) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  return mock;
}
async function retries(page: Page) {
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Providers and keys", exact: true }).click();
  const r = page.locator('[data-row="provider.max_retries"]');
  await expect(r).toBeVisible();
  return r;
}
const mine = (mock: Awaited<ReturnType<typeof open>>) => mock.settingsHost!.rows.find((x) => x.key === "provider.max_retries")!.mine ?? "none";

test.fail("T89-014: a value a script inserts with the editing command is not saved when the script leaves the field", async ({ page }) => {
  const mock = await open(page);
  const field = (await retries(page)).getByRole("spinbutton");
  await field.click();
  // The browser's own editing command makes a trusted `input`; `blur()` makes a trusted leave.
  await field.evaluate((el: HTMLInputElement) => {
    el.select();
    document.execCommand("insertText", false, "9");
    setTimeout(() => el.blur(), 50);
  });
  await page.waitForTimeout(800);
  expect(mock.settingsHost!.writes, `saved: ${mine(mock)}`).toEqual([]);
});

test("what a script put in the field with no event is not saved with the person's next key", async ({ page }) => {
  const mock = await open(page);
  const field = (await retries(page)).getByRole("spinbutton");
  await field.click();
  await field.evaluate((el: HTMLInputElement) => Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, "9"));
  await page.keyboard.press("End");
  await page.keyboard.type("1"); // the person's key: they mean 1, or append to what they saw
  await page.keyboard.press("Tab");
  await page.waitForTimeout(800);
  expect(mine(mock), "the person typed 1").not.toBe(91);
});
