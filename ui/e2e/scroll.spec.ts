// Following a streamed answer and leaving it (T137-001, T137-002): the reader's own movement decides, however small.
import { expect, test, type Page } from "@playwright/test";
import type { AgentEvent, Message } from "../src/gen";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

test.use({ hasTouch: true });

const history: Message[] = [
  { role: "user", content: "Explain the parser" },
  { role: "assistant", content: Array.from({ length: 60 }, (_, i) => `Earlier paragraph ${i}.`).join("\n\n") },
  { role: "user", content: "Go on" },
];

async function streaming(page: Page, pace: number) {
  const script: AgentEvent[] = [
    { type: "turn_started" },
    ...Array.from({ length: 600 }, (_, i): AgentEvent => ({ type: "text_delta", text: `Paragraph ${i} of the answer.\n\n` })),
  ];
  await installMockWire(page, { snapshot: { history }, script, pace });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  const main = page.getByRole("main", { name: "Transcript" });
  await expect(main).toContainText("Paragraph 3 of");
  await expect.poll(() => off(page)).toBeLessThanOrEqual(1);
  return main;
}

/** How far the page is from the end of the text. */
const off = (page: Page) => page.locator("main.transcript").evaluate((el) => (el.firstElementChild as HTMLElement).offsetHeight - el.clientHeight - el.scrollTop);
const top = (page: Page) => page.locator("main.transcript").evaluate((el) => el.scrollTop);
const jump = (page: Page) => page.getByRole("button", { name: "Jump to latest" });

/** The reader went up: the page stays there while the answer goes on. */
async function stays(page: Page, main: ReturnType<Page["locator"]>) {
  await expect(jump(page)).toBeVisible();
  await page.waitForTimeout(200); // a key's own scroll is animated
  const at = await top(page);
  const n = (await main.locator(".msg-assistant").last().innerText()).length;
  await expect.poll(async () => (await main.locator(".msg-assistant").last().innerText()).length, { timeout: 10_000 }).toBeGreaterThan(n + 40);
  expect(await top(page)).toBe(at);
}

test("a wheel step of 10 px up leaves the end and stays", async ({ page }) => {
  const main = await streaming(page, 300);
  await main.hover();
  const before = await top(page);
  await page.mouse.wheel(0, -10);
  await stays(page, main);
  expect(await top(page)).toBeLessThan(before + 1);
});

test("one press of the up arrow leaves the end and stays", async ({ page }) => {
  const main = await streaming(page, 300);
  await main.locator("h2.request").last().click();
  await page.keyboard.press("ArrowUp");
  await stays(page, main);
});

test("dragging the text a little with a finger leaves the end and stays", async ({ page }) => {
  const main = await streaming(page, 300);
  const box = (await main.boundingBox())!;
  const cdp = await page.context().newCDPSession(page);
  // 30 px of finger, of which the first ones are the browser's slop: a small move.
  await cdp.send("Input.synthesizeScrollGesture", { x: box.x + box.width / 2, y: box.y + box.height / 2, yDistance: 30, speed: 100, gestureSourceType: "touch", preventFling: true });
  await stays(page, main);
});

test("a reader who comes back to the end is followed again, and so is Jump to latest", async ({ page }) => {
  const main = await streaming(page, 100);
  await main.hover();
  await page.mouse.wheel(0, -200);
  await stays(page, main);
  await page.mouse.wheel(0, 5000);
  await expect(jump(page)).toHaveCount(0);
  await expect(main).toContainText(/Paragraph [6-9]\d of/);
  await expect.poll(() => off(page)).toBeLessThanOrEqual(1);
  await page.mouse.wheel(0, -200);
  await stays(page, main);
  await jump(page).click();
  await expect(jump(page)).toHaveCount(0);
  await expect.poll(() => off(page)).toBeLessThanOrEqual(1);
});

test("a lower window and a growing draft keep the following with fast text", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await streaming(page, 20);
  for (let i = 0; i < 4; i++) {
    await page.setViewportSize({ width: 1440, height: 600 });
    await page.getByRole("combobox", { name: "Message" }).fill("one\ntwo\nthree\nfour\nfive\nsix");
    await page.waitForTimeout(150);
    await expect(jump(page)).toHaveCount(0);
    await expect.poll(() => off(page)).toBeLessThanOrEqual(1);
    await page.getByRole("combobox", { name: "Message" }).fill("");
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.waitForTimeout(150); // drawn once at this size: nobody resizes twice within a frame
  }
});
