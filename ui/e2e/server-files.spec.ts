// 0.3.2 MP2 (V0.3.2-PART-B.md §5.3) in a real browser: `@linear:` lists what the server can give; one chosen is a chip and
// goes with the message.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { attachOptions, serverFiles, serverOffers } from "./attach-fixtures";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

for (const width of [1280, 390]) {
  test(`find, choose and send a server's file at ${width}`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" }); // a popover half faded in has no contrast yet
    await page.setViewportSize({ width, height: 800 });
    const mock = await installMockWire(page, { ...attachOptions({ resources: serverFiles }), pace: 5 });
    await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
    await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
    serverOffers.forEach((e) => mock.emit("s1", e));
    const editor = page.getByRole("combobox", { name: "Message" });
    await editor.fill("Is this fixed? @linear:");
    const list = page.getByRole("listbox", { name: "Files of the server linear" });
    await expect(list.getByRole("option")).toHaveCount(5);
    const box = (await page.locator(".att-pop").boundingBox())!;
    expect(box.x >= 0 && box.x + box.width <= width && box.y >= 0).toBe(true);
    expect((await new AxeBuilder({ page }).include("form.composer").withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze()).violations).toEqual([]);
    await editor.pressSequentially("abc-12");
    await expect(list.getByRole("option")).toHaveCount(3);
    await page.keyboard.press("ArrowDown");
    await expect(list.getByRole("option", { name: /the screenshot/ })).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("Enter");
    await expect(editor).toHaveValue("Is this fixed? ");
    await expect(page.locator(".att-chip")).toContainText("ABC-12: the screenshot");
    await expect(page.locator(".att-chip")).toContainText("from linear");
    await page.keyboard.press("Enter");
    await expect(page.locator(".att-chip")).toHaveCount(0);
    await expect(page.locator(".att-sent")).toContainText("ABC-12: the screenshot");
  });
}
