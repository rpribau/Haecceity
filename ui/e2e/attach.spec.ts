// AT5b (ATTACH-STEER-IMAGES.md §5, §19): the + menu, the finder, chips, paste, drop and an address, in a real browser
// under the server's own content policy.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { attachOptions, give, shot } from "./attach-fixtures";
import { installMockWire, MOCK_DEFAULTS, MOCK_LIMITS, type MockWireOptions } from "./mock-wire";

const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
const chips = (page: Page) => page.locator(".att-chip .att-open");
const plus = (page: Page) => page.getByRole("button", { name: "Attach or use a snippet" });

async function open(page: Page, options: MockWireOptions = attachOptions()) {
  await page.addInitScript(() => {
    const w = window as unknown as { violations: string[] };
    w.violations = [];
    document.addEventListener("securitypolicyviolation", (e) => w.violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  return { mock, violations: () => page.evaluate(() => (window as unknown as { violations: string[] }).violations) };
}

test("by keyboard alone: files, a folder and its card, then sent", async ({ page }) => {
  await open(page);
  await editor(page).focus();
  await page.keyboard.press("Shift+Tab"); // the mode changes in an empty editor: not a way to the +
  await plus(page).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitem", { name: /^Files/ })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem", { name: /^Folder/ })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(plus(page)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitem", { name: /^Files/ })).toBeFocused();
  await page.keyboard.press("Enter");
  const field = page.getByRole("combobox", { name: "Find a file or folder in this project" });
  await expect(field).toBeFocused();
  await field.fill("upl");
  await expect(page.getByRole("option")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(chips(page)).toHaveText(["panel/src/UploadRow.tsx 7 KB"]);
  await expect(field).toBeFocused();
  await field.fill("");
  await page.keyboard.press("Backspace");
  await expect(page.getByRole("menuitem", { name: /^Files/ })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  const folders = page.getByRole("combobox", { name: "Find a folder, or type a path such as ~/notes" });
  await expect(folders).toBeFocused();
  await expect(page.getByRole("option").first()).toContainText("panel/");
  await page.keyboard.press("Enter");
  await expect(editor(page)).toBeFocused();
  await expect(page.getByRole("dialog", { name: "What the agent gets for panel/" })).toContainText("src/UploadRow.tsx (62 links)");
  await page.keyboard.type("Fix the row");
  await expect(page.locator(".att-card")).toHaveCount(0); // it takes no key, and goes when one is typed
  await page.keyboard.press("Enter");
  await expect(chips(page)).toHaveCount(0);
  await expect(page.getByRole("list", { name: "Attached" })).toContainText("panel/src/UploadRow.tsx");
});

test("a picture pasted is drawn small, opened large, scaled when it is too large, and its removal reaches the host", async ({ page }) => {
  const seen = await open(page);
  await give(page, "paste", [shot(), shot("wide.png", 3000, 600)]);
  await expect(chips(page)).toHaveText(["320-before.png 640 × 1,040", "wide.png made smaller to send"]);
  expect([...seen.mock.uploads.values()][1]!.picture!.width).toBe(MOCK_LIMITS.picture_side);
  await expect.poll(() => page.locator(".att-thumb").evaluateAll((all) => (all as HTMLImageElement[]).map((i) => i.naturalWidth))).toEqual([640, 2576]);
  await chips(page).first().click();
  await expect(page.getByRole("dialog", { name: "Picture 320-before.png" }).locator("img")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(chips(page).first()).toBeFocused();
  await page.keyboard.press("Delete");
  await expect(chips(page)).toHaveCount(1);
  await expect.poll(() => seen.mock.drops).toEqual(["up_1"]);
  await expect(chips(page).first()).toBeFocused();
  expect(await seen.violations()).toEqual([]);
});

test("a file dropped on the chat is attached; what cannot be is said with its reason", async ({ page }) => {
  await open(page);
  const text = (name: string, bytes: number) => ({ name, data: Buffer.alloc(bytes, "a"), type: "text/plain" });
  await give(page, "dragover", [shot()]);
  await expect(page.locator(".att-drop")).toHaveText("Drop to attach");
  await give(page, "drop", [text("notes.md", 900), text("huge.log", 60_000), { name: "plan.pdf", data: Buffer.from("%PDF-1.7"), type: "application/pdf" }]);
  await expect(page.locator(".att-drop")).toHaveCount(0);
  await expect(chips(page)).toHaveText(["notes.md 900 B"]);
  await expect(page.locator(".att-note")).toContainText([/^huge\.log was not attached: it is 60 KB, and 50 KB of text/, /^plan\.pdf was not attached: PDF files cannot/]);
  await page.locator(".att-note").first().getByRole("button", { name: "Dismiss" }).click();
  await expect(page.locator(".att-note")).toHaveCount(1);
});

test("a file picked from the computer, the same one twice", async ({ page }) => {
  await open(page);
  for (const n of [1, 2]) {
    await plus(page).click();
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: /^Images/ }).click();
    await (await chooser).setFiles({ name: "a.png", mimeType: "image/png", buffer: shot().data });
    await expect(chips(page)).toHaveCount(n);
  }
});

test("Esc in a popover closes it and does not stop the turn", async ({ page }) => {
  await open(page, attachOptions({ hold: true }));
  await editor(page).fill("Go on");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  await plus(page).click();
  await page.getByRole("menuitem", { name: /^URL/ }).click();
  const address = page.getByRole("textbox", { name: "Address of the page" });
  await address.fill("example");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("That is not a web address. One looks like https://example.org/page.");
  await page.keyboard.press("Escape");
  await expect(address).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
});

test("a reload keeps the text and the chips", async ({ page }) => {
  await open(page);
  await give(page, "paste", [shot()]);
  await editor(page).fill("Half a thought");
  await expect(chips(page)).toHaveText(["320-before.png 640 × 1,040"]);
  await page.reload();
  await expect(chips(page)).toHaveText(["320-before.png 640 × 1,040"]);
  await expect(editor(page)).toHaveValue("Half a thought");
});

test("no accessibility violation in the menu, the finder, a card and a full composer", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" }); // a popover half faded in has no contrast yet
  await open(page);
  const clean = async () => expect((await new AxeBuilder({ page }).include(".composer-wrap").withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze()).violations.map((v) => `${v.id}: ${v.nodes[0]!.html}`)).toEqual([]);
  await give(page, "paste", [shot()]);
  await plus(page).click();
  await clean();
  await page.getByRole("menuitem", { name: /^Files/ }).click();
  await page.getByRole("option").nth(1).click();
  await expect(page.locator(".att-card")).toBeVisible();
  await clean();
  await plus(page).click();
  await page.getByRole("menuitem", { name: /^Files/ }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
  await clean();
});
