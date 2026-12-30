// RW6 (REWIND.md §7): going back in a chat, in a real browser with a real hand (`isTrusted`), over the mock wire.
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWire } from "./mock-wire";
import { CHAT, FULL, SIMPLE, type RewindFixture } from "./rewind-fixtures";

const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
const main = (page: Page) => page.getByRole("main", { name: "Transcript" });
const word = (page: Page, name: string, i = -1) => main(page).getByRole("button", { name, exact: true }).nth(i);
const sheet = (page: Page) => page.getByRole("dialog");
const turns = (page: Page) => main(page).locator(".request-wrap");

async function open(page: Page, rewind: RewindFixture = {}): Promise<MockWire> {
  const mock = await installMockWire(page, { rewind, attach: {}, pace: 5, snapshot: { history: CHAT, title: "The history panel" } });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  return mock;
}

test("go back, then redo, with the pointer", async ({ page }) => {
  await open(page, { plan: () => SIMPLE });
  await word(page, "Go back", 1).hover();
  await expect(main(page).locator(".rw-leaving")).toHaveCount(2);
  await word(page, "Go back", 1).click();
  await expect(sheet(page)).toContainText("Put back (4)");
  await sheet(page).getByRole("button", { name: "Go back", exact: true }).click();
  await expect(sheet(page)).toHaveCount(0);
  await expect(turns(page)).toHaveCount(1);
  await expect(main(page).locator(".rw-line")).toContainText("2 messages and their answers are out of the chat. 4 files put back.");
  await expect(editor(page)).toHaveValue(CHAT[2]!.content!);
  await main(page).getByRole("button", { name: "Redo" }).click();
  await expect(turns(page)).toHaveCount(3);
  await expect(editor(page)).toHaveValue("");
});

test("edit and send, and what it says when something stays", async ({ page }) => {
  const f: RewindFixture = { plan: () => SIMPLE };
  await open(page, f);
  await word(page, "Edit", 1).click();
  await expect(editor(page)).toBeFocused();
  await expect(page.locator(".rw-band")).toContainText("4 files go back");
  await expect(turns(page)).toHaveCount(3);
  await editor(page).fill("Put the width in panel.css");
  await page.keyboard.press("Enter");
  await expect(main(page)).toContainText("echo: Put the width in panel.css");
  await expect(turns(page)).toHaveCount(2);
  await expect(page.locator(".rw-band")).toHaveCount(0);
  // Now a file stays: Send shows the sheet first, and Esc there leaves the words.
  f.plan = () => FULL;
  await word(page, "Edit").click();
  await expect(page.locator(".rw-band")).toBeVisible();
  await expect(editor(page)).toBeFocused(); // a frame after the band: before it, Enter is still on the word Edit
  await page.keyboard.press("Enter");
  await expect(sheet(page).getByRole("button", { name: "Go back and send" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(sheet(page)).toHaveCount(0);
  await expect(page.locator(".rw-band")).toBeVisible();
  await page.getByRole("button", { name: "Send" }).click();
  await sheet(page).getByRole("button", { name: "Go back and send" }).click();
  await expect(page.locator(".rw-band")).toHaveCount(0);
  await expect(turns(page)).toHaveCount(2);
});

test("a script's click changes nothing", async ({ page }) => {
  await open(page, { plan: () => SIMPLE });
  await word(page, "Edit").evaluate((b: HTMLElement) => b.click());
  await word(page, "Go back").evaluate((b: HTMLElement) => b.click());
  await expect(page.locator(".rw-band, [role=dialog]")).toHaveCount(0);
  await word(page, "Go back").click();
  await sheet(page).getByRole("button", { name: "Go back", exact: true }).evaluate((b: HTMLElement) => b.click());
  await expect(sheet(page)).toBeVisible();
  await expect(turns(page)).toHaveCount(3);
});

test("the whole act with the keyboard, and the focus comes back", async ({ page }) => {
  await open(page, { plan: () => FULL });
  await word(page, "Go back").focus();
  await page.keyboard.press("Enter");
  await expect(sheet(page)).toBeVisible();
  const radio = (name: string) => sheet(page).getByRole("radio", { name });
  await radio("The chat and the files").focus();
  await page.keyboard.press("ArrowRight");
  await expect(radio("The chat only")).toBeFocused();
  await expect(radio("The chat only")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(word(page, "Go back")).toBeFocused();
  await page.keyboard.press("Enter");
  await sheet(page).getByRole("button", { name: "Go back", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(turns(page)).toHaveCount(2);
  await expect(editor(page)).toBeFocused();
});

for (const [width, place] of [[1440, "the margin"], [1280, "above the message"], [390, "under the message"]] as const)
  test(`the words are inside the window at ${width}: ${place}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await open(page);
    await turns(page).nth(1).hover();
    const row = (await turns(page).nth(1).locator(".msg-actions").boundingBox())!;
    const text = (await turns(page).nth(1).locator("h2").first().boundingBox())!;
    expect(row.x + row.width).toBeLessThanOrEqual(width);
    if (width === 1440) expect(row.x).toBeGreaterThanOrEqual(text.x + text.width);
    if (width === 1280) expect(row.y + row.height).toBeLessThanOrEqual(text.y + 2);
    if (width === 390) expect(row.y).toBeGreaterThanOrEqual(text.y + text.height - 1);
    // What is seen is what a hand reaches.
    await word(page, "Go back", 1).click();
    await expect(sheet(page)).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });
