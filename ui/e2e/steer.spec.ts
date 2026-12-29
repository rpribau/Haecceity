// AT5b (ATTACH-STEER-IMAGES.md §9.4): Queue, Steer and Stop beside a running turn, in a real browser.
import { expect, test, type Page } from "@playwright/test";
import { attachOptions, give, shot } from "./attach-fixtures";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
const main = (page: Page) => page.getByRole("main", { name: "Transcript" });

test.beforeEach(async ({ page }) => {
  await installMockWire(page, attachOptions({ hold: true }));
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await editor(page).fill("Fix the retry message");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
});

test("Enter queues; the platform's key and the button steer, with what is attached", async ({ page }) => {
  await editor(page).fill("Then run the tests");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("list", { name: "Queued prompts" })).toHaveText("Next:Then run the tests");
  await editor(page).fill("Look at 390 px as well");
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(main(page).getByText("Look at 390 px as well")).toBeVisible();
  await give(page, "paste", [shot()]);
  await editor(page).fill("Like this one");
  await page.getByRole("button", { name: "Steer" }).click();
  await expect(main(page).locator(".att-steer").last()).toContainText("Like this one");
  await expect(main(page).locator(".att-pic")).toHaveCount(1);
  await expect(editor(page)).toBeFocused();
  await expect(page.getByRole("button", { name: "Steer" })).toHaveCount(0);
});

test("a queued message says how many things go with it", async ({ page }) => {
  await give(page, "paste", [shot()]);
  await editor(page).fill("Compare it");
  await page.getByRole("button", { name: "Queue" }).click();
  await expect(page.getByRole("list", { name: "Queued prompts" })).toHaveText("Next:Compare it · 1 attachment");
});

for (const width of [1440, 390])
  test(`the row of three acts fits at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await editor(page).fill("Now this");
    await expect(page.getByRole("button", { name: "Steer" })).toBeVisible();
    const over = await page.locator(".composer-row").evaluate((row) => row.scrollWidth - row.clientWidth);
    expect(over).toBeLessThanOrEqual(0);
    await expect(page.getByRole("button", { name: /^Model and thinking/ })).toBeVisible({ visible: width > 860 });
  });
