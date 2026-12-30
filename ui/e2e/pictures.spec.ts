// AT5c (ATTACH-STEER-IMAGES.md §10.3, R8): pictures in a real browser under the server's own content policy.
import { expect, test, type Page } from "@playwright/test";
import type { AgentEvent } from "../src/gen";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { blobs, pictureHistory } from "./picture-fixtures";

const main = (page: Page) => page.getByRole("main", { name: "Transcript" });
const loaded = (page: Page, scope = "main") =>
  page.locator(`${scope} .att-pic img`).evaluateAll((all) => (all as HTMLImageElement[]).map((i) => i.complete && i.naturalWidth > 0));

async function open(page: Page, options: MockWireOptions) {
  await page.addInitScript(() => {
    const w = window as unknown as { violations: string[] };
    w.violations = [];
    document.addEventListener("securitypolicyviolation", (e) => w.violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  const left: string[] = [];
  page.on("request", (r) => {
    if (!r.url().startsWith("http://127.0.0.1:4173/") && !r.url().startsWith("data:image/png;base64,")) left.push(r.url().slice(0, 200));
  });
  await installMockWire(page, { blobs, ...options });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  return { left, violations: () => page.evaluate(() => (window as unknown as { violations: string[] }).violations) };
}

test("no_request_leaves_the_origin_when_a_picture_shows", async ({ page }) => {
  const seen = await open(page, { snapshot: { history: pictureHistory } });
  const pics = main(page).locator(".att-pic");
  await expect(pics).toHaveCount(5);
  for (let i = 0; i < 5; i++) await pics.nth(i).scrollIntoViewIfNeeded();
  await expect(main(page)).toContainText("The picture’s file is gone");
  await expect.poll(() => loaded(page)).toEqual([true, true, true, true]);
  await pics.nth(1).click();
  await expect(page.getByRole("dialog", { name: "Picture after-390.png" }).locator("img")).toBeVisible();
  expect(seen.left).toEqual([]);
  expect(await seen.violations()).toEqual([]);
});

test("the viewer by keys, and nothing wider than a phone's page", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page, { snapshot: { history: pictureHistory } });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  const first = main(page).locator(".att-pic").first();
  await first.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toHaveAccessibleName("Picture before.png");
  await page.keyboard.press("ArrowRight");
  await expect(dialog).toHaveAccessibleName("Picture after-390.png");
  await dialog.getByRole("button", { name: "Real size" }).click();
  await expect(dialog.getByRole("button", { name: "Fit the window" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(first).toBeFocused();
});

test("a steer in the turn it cut", async ({ page }) => {
  const script: AgentEvent[] = [
    { type: "turn_started" },
    { type: "tool_call_started", call: { id: "b1", name: "bash", arguments: '{"command":"npm test"}' } },
    { type: "tool_call_started", call: { id: "r1", name: "read", arguments: '{"filePath":"a.css"}' } },
    { type: "tool_call_finished", call_id: "b1", title: "npm test", output: "[Tool execution was interrupted]", is_error: true },
    { type: "tool_call_finished", call_id: "r1", title: "read", output: "Not run: the person redirected the turn.", is_error: true },
    { type: "steered", text: "Skip the tests, look at 390 px.", cancelled: 2 },
    { type: "text_delta", text: "Looking at 390 px." },
    { type: "turn_finished", reason: { type: "completed" } },
  ];
  await open(page, { script, pace: 20, snapshot: { busy: true, history: [{ role: "user", content: "Fix the header." }] } });
  await expect(main(page).locator(".att-steer")).toContainText("Skip the tests, look at 390 px.");
  await expect(main(page)).toContainText("Looking at 390 px.");
  await expect(main(page).locator("article.turn")).toHaveCount(1);
  await expect(main(page).locator(".tool-state")).toHaveText(["stopped by you", "not run: you steered"]);
});
