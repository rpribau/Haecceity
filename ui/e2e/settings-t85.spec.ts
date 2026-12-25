// T85 (docs/bugs/T85-round.md): the settings page tried by a tester who did not write it, in the built bundle against
// the mock wire's pretend host. Real gestures only: what a double click, a blur, a second window and a reload do.
// A finding is a `test.fail` with its number in the title: it runs, it must fail, and it turns red when it is fixed.
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";

async function open(page: Page, options: MockWireOptions = settingsOptions) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await settings(page);
  return mock;
}
async function settings(page: Page) {
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
}
const section = (page: Page, name: string) => page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name, exact: true }).click();
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);
/** A number with a value of the person's own (Reset shows). */
async function retries(page: Page) {
  await section(page, "Providers and keys");
  const r = row(page, "provider.max_retries");
  await expect(r).toBeVisible();
  return r;
}
async function askAuto(page: Page) {
  await section(page, "Permissions");
  await row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ }).click();
  const sheet = page.getByRole("dialog", { name: "Start new chats in Auto?" });
  await expect(sheet.getByRole("button", { name: "Start new chats in Auto" })).toBeEnabled();
  return sheet;
}

test("T85-004: a double click on the confirm saves once and never says that nothing was changed", async ({ page }) => {
  const mock = await open(page);
  const sheet = await askAuto(page);
  await sheet.getByRole("button", { name: "Start new chats in Auto" }).dblclick();
  await expect.poll(() => mock.settingsHost!.writes.length).toBe(1);
  await page.waitForTimeout(500); // the second click's answer, which opens the sheet again
  await expect(sheet).toBeHidden({ timeout: 2000 });
  await expect(page.getByText("Nothing was changed.")).toHaveCount(0);
});

test("T85-004: a double click on a switch does not say that something outside the page changed it", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Memory and context");
  const r = row(page, "compaction.auto");
  await r.getByRole("switch").dblclick();
  await expect(r.getByRole("status")).toBeVisible();
  expect(mock.settingsHost!.writes.length).toBeGreaterThan(0);
  await expect(r.getByRole("status")).not.toContainText("changed outside this page", { timeout: 2000 });
});

test("T85-007: Reset pressed while a number is being typed puts the default back", async ({ page }) => {
  const mock = await open(page);
  const r = await retries(page);
  await r.getByRole("spinbutton").fill("7");
  await r.getByRole("button", { name: "Reset" }).click();
  await expect(r.getByRole("status")).toBeVisible();
  await expect.poll(() => mock.settingsHost!.rows.find((x) => x.key === "provider.max_retries")!.mine ?? "none", { timeout: 2000 }).toBe("none");
});

test("T85-007: a value a script typed is not saved when the script leaves the field", async ({ page }) => {
  const mock = await open(page);
  const field = (await retries(page)).getByRole("spinbutton");
  await field.click();
  await field.evaluate((el: HTMLInputElement) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, "7");
    el.dispatchEvent(new Event("input", { bubbles: true }));
    setTimeout(() => el.blur(), 50);
  });
  await expect((await retries(page)).getByRole("status")).toBeVisible();
  expect(mock.settingsHost!.writes).toEqual([]);
});

test("Escape while a value is being typed leaves Settings and saves nothing", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Knowledge and chats");
  await row(page, "knowledge.map_tokens").getByRole("spinbutton").fill("700");
  await page.keyboard.press("Escape");
  await expect(page.locator(".place")).toHaveCount(0);
  await page.waitForTimeout(300);
  expect(mock.settingsHost!.writes).toEqual([]);
});

test("a double click that opens a sheet never reaches its confirm; a click in its first 300 ms does nothing", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Permissions");
  await row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ }).dblclick();
  const yes = page.getByRole("dialog").getByRole("button", { name: "Start new chats in Auto" });
  const box = (await yes.boundingBox())!;
  await page.getByRole("dialog").getByRole("button", { name: "Keep Manual" }).click();
  await row(page, "tui.permission_mode").getByRole("radio", { name: /^Auto/ }).click();
  await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2);
  await page.waitForTimeout(150);
  expect(mock.settingsHost!.writes).toEqual([]);
});

test("a reload drops a pending change and applies nothing", async ({ page }) => {
  const mock = await open(page);
  await askAuto(page);
  await page.reload();
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(mock.settingsHost!.writes).toEqual([]);
});
