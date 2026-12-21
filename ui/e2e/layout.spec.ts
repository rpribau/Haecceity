// The shell's geometry (UI-DESIGN-2 §4.1, §7): a 264 px sidebar beside the place, no rail and no status bar; the
// sidebar's rows fit inside it at every width; at ≤ 860 px the sidebar leaves the grid and the place takes the width.
import { expect, test } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

const SIZES: [number, number][] = [
  [1440, 900],
  [1024, 860],
  [861, 860],
];
for (const [width, height] of SIZES) {
  test(`the sidebar is 264 px and its rows fit at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await installMockWire(page, { sessions: [{ id: "ses_long", title: "A chat whose title is far too long to fit in the sidebar at all", updated_ms: Date.now(), history: [] }] });
    await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
    await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
    const nav = page.getByRole("navigation", { name: "Chats and places" });
    await expect(nav).toBeVisible();
    const problems = await nav.evaluate((el) => {
      const box = el.getBoundingClientRect();
      const out: string[] = [];
      if (Math.round(box.width) !== 264) out.push(`the sidebar is ${box.width} px`);
      for (const row of el.querySelectorAll<HTMLElement>(".side-row")) {
        const r = row.getBoundingClientRect();
        if (r.left < box.left - 0.5 || r.right > box.right + 0.5) out.push(`"${row.textContent}" leaves the sidebar`);
        if (r.height < 32) out.push(`"${row.textContent}" is ${r.height} px high`);
      }
      const header = document.querySelector<HTMLElement>("header.band")!.getBoundingClientRect();
      if (Math.round(header.height) !== 48) out.push(`the header is ${header.height} px`);
      if (header.left < box.right - 0.5) out.push("the header starts under the sidebar");
      return out;
    });
    expect(problems).toEqual([]);
  });
}

test("at 860 px the place takes the whole width", async ({ page }) => {
  await page.setViewportSize({ width: 860, height: 860 });
  await installMockWire(page);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.getByRole("navigation", { name: "Chats and places" })).toBeHidden();
  const left = await page.locator("header.band").evaluate((h) => h.getBoundingClientRect().left);
  expect(left).toBe(0);
  await expect(page.getByRole("form", { name: "Composer" })).toBeVisible();
});
