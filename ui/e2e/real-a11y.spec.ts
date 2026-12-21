// Accessibility of each main screen against the real binary, in both themes (UI11 acceptance: axe 0 serious, also 0
// critical): the empty chat, a transcript with markdown, a table, code and a tool row, the model
// picker, the mode menu and the palette. @axe-core/playwright, test-only (never bundled).
import { AxeBuilder } from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { answer, calls } from "./mock-provider";
import { expect, pair, send, test, transcript } from "./real-harness";

async function serious(page: Page, screen: string): Promise<string[]> {
  // measure the settled screen: a dialog still fading in blends its text with what is behind it
  await page.evaluate(() =>
    Promise.all(document.getAnimations().filter((a) => a.effect?.getComputedTiming().iterations !== Infinity).map((a) => a.finished.catch(() => {}))),
  );
  const result = await new AxeBuilder({ page }).analyze();
  return result.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${screen}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
}

for (const scheme of ["dark", "light"] as const) {
  test(`axe: no serious or critical violation on the main screens, ${scheme} theme`, async ({ page, serve, provider }) => {
    await page.emulateMedia({ colorScheme: scheme });
    provider.push(
      calls(["r1", "read", { filePath: "missing.txt" }]),
      answer("Done: **bold**\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```js\nconsole.log(1)\n```\n"),
    );
    const found: string[] = [];
    await pair(page, serve);
    found.push(...(await serious(page, "empty chat")));
    await send(page, "show me things");
    await expect(transcript(page)).toContainText("Done:");
    found.push(...(await serious(page, "transcript")));
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByRole("dialog", { name: "Go to anything" }).getByRole("combobox").fill("show");
    await expect(page.getByRole("dialog", { name: "Go to anything" }).getByRole("option").first()).toBeVisible();
    found.push(...(await serious(page, "palette")));
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: /Model and thinking:/ }).click();
    await expect(page.getByRole("dialog", { name: "Model and thinking" })).toBeVisible();
    found.push(...(await serious(page, "model picker")));
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: /Mode:/ }).click();
    await expect(page.getByRole("dialog", { name: "Mode" })).toBeVisible();
    found.push(...(await serious(page, "mode menu")));
    await page.keyboard.press("Escape");
    expect(found).toEqual([]);
  });
}
