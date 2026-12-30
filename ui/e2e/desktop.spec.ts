// DA3: the page inside the desktop app, in a pretend window (app-window.ts): the approved mock's states
// (ui-mock-3/desktop.html). The real window is crates/hae-app/tests/smoke.rs.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { AppWindow, openInApp } from "./app-window";

const project = { root: "/work/tamarind", name: "tamarind" };
const line = (page: Page) => page.getByText("The engine stopped. Your chats are saved up to the last step.");
const ready = (page: Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");

async function fine(page: Page, name: string) {
  for (const theme of ["dark", "light"])
    for (const width of [1100, 390]) {
      await page.setViewportSize({ width, height: 760 });
      await page.evaluate((t) => document.documentElement.setAttribute("data-theme", t), theme);
      await page.evaluate(() => Promise.allSettled(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished)));
      const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
      expect(violations.map((v) => `${name} ${theme} ${width} ${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: `test-results/desktop-${name}-${theme}-${width}.png` });
    }
  await page.setViewportSize({ width: 1100, height: 760 });
}

test("the engine stops while a turn runs, and starts again by a click", async ({ page }) => {
  const app = new AppWindow(() => ({ project, attach: { hold: true } }));
  await openInApp(page, app);
  await ready(page);
  const editor = page.getByRole("combobox", { name: "Message" });
  await editor.fill("Make the upload retry stop");
  await editor.press("Enter");
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  app.mock.emit("s1", { type: "tool_call_started", call: { id: "c1", name: "bash", arguments: '{"command":"cargo test retry"}' } });
  await expect.poll(() => app.runs.at(-1)).toEqual({ turns: 1, terminals: 0, waiting: false });
  await editor.fill("and then the docs");
  app.end({ end: "stopped", detail: "hae: the disk is full" });
  await expect(line(page)).toBeVisible();
  await expect(page.getByRole("button", { name: "Send" })).toBeDisabled();
  await fine(page, "stopped");
  await page.getByText("What it said last").click();
  await expect(page.getByText("hae: the disk is full")).toBeVisible();
  // In every place.
  await page.getByRole("button", { name: "Settings" }).click();
  await expect(page.getByRole("main", { name: "Settings" }).getByText("The engine stopped.")).toBeVisible();
  await fine(page, "stopped-settings");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Start again" }).click();
  await ready(page);
  await expect(line(page)).toHaveCount(0);
  await expect(editor).toHaveValue("and then the docs");
  await expect(page.getByText(/Nothing was lost|hae serve/)).toHaveCount(0);
});

test("updated while it was open: the install line, and Copy", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const app = new AppWindow();
  app.end({ end: "version", engine: "0.3.2-rc.1", app: "0.3.2-rc.2" });
  await openInApp(page, app);
  await expect(page.getByRole("heading", { name: "Haecceity was updated." })).toBeVisible();
  await fine(page, "updated");
  await page.getByRole("button", { name: "Copy the install line" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/^curl .*install\.sh \| HAE_VERSION=0\.3\.2-rc\.2 sh$/);
});

test("the shell did not answer: on a new chat, and on the set-up that opens by itself", async ({ page }) => {
  const app = new AppWindow(() => ({ project }));
  app.shellUnread = true;
  await openInApp(page, app);
  await ready(page);
  await expect(page.getByText("Haecceity could not read your shell’s settings.")).toBeVisible();
  await fine(page, "no-shell");
});
