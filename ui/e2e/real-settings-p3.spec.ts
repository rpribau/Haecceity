// P3 on the real binary (map-SETTINGS §4): agents and commands made in the page, and the helpers' limits, read back
// from the person's own file in a temporary HOME. The provider is the scripted fake on loopback.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { AxeBuilder } from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import ts from "typescript";
import { answer } from "./mock-provider";
import { backToChat, editor, expect, pair, send, test, transcript } from "./real-harness";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const settingsOf = (home: string): any => ts.parseConfigFileTextToJson("hae.jsonc", readFileSync(join(home, "config/hae/hae.jsonc"), "utf8")).config;

async function openAgents(page: Page) {
  await backToChat(page);
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  const nav = page.getByRole("navigation", { name: "Settings" });
  const more = nav.locator("details.st-more-nav");
  if (!(await more.evaluate((d) => (d as HTMLDetailsElement).open))) await more.locator("summary").click();
  await nav.getByRole("button", { name: "Agents and commands", exact: true }).click();
  await expect(page.locator("#set-h")).toHaveText("Agents and commands");
}
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

/** The host's confirmation, confirmed with a person's click. */
async function confirm(page: Page, ...words: string[]) {
  const sheet = page.getByRole("dialog");
  await expect(sheet).toBeVisible();
  for (const w of words) await expect(sheet).toContainText(w);
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await yes.scrollIntoViewIfNeeded();
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(sheet).toBeHidden();
}

test("P3: an agent added in the page answers the next chat with its instructions; the agent of new chats cannot be removed", async ({ page, serve, provider }) => {
  await pair(page, serve);
  await openAgents(page);

  // Added: the whole entry, asked in words, written only on the confirm. Typed key by key: no letter is lost.
  await button(page, "Add an agent").click();
  await expect(page.locator("#new-name")).toBeFocused();
  await page.keyboard.type("reviewer");
  await page.getByRole("textbox", { name: "Its instructions" }).pressSequentially("You review. Say PINEAPPLE first.");
  await button(page, "Next").click();
  expect(settingsOf(serve.home).agent).toBeUndefined();
  await confirm(page, "Add the agent reviewer?");
  await expect.poll(() => settingsOf(serve.home).agent?.reviewer?.prompt).toBe("You review. Say PINEAPPLE first.");

  // A value changed on its sheet, and read back.
  await button(page, "Open reviewer").click();
  const steps = row(page, "agent-steps").getByRole("spinbutton");
  await steps.click();
  await steps.pressSequentially("20");
  await steps.press("Enter");
  await expect.poll(async () => (await page.getByRole("dialog").count()) || settingsOf(serve.home).agent.reviewer.steps === 20).toBeTruthy();
  if (await page.getByRole("dialog").count()) await confirm(page);
  await expect.poll(() => settingsOf(serve.home).agent.reviewer.steps).toBe(20);

  // New chats start in it, so it is not removed; the sheet stays and says why.
  await button(page, "‹ Agents and commands").click();
  // A person's key on the select (a script's `selectOption` is not a gesture, and the page says so).
  await row(page, "default_agent").getByRole("combobox").focus();
  await page.keyboard.type("reviewer");
  await expect.poll(() => settingsOf(serve.home).default_agent).toBe("reviewer");
  await button(page, "Open reviewer").click();
  await button(page, "Remove reviewer").click();
  await expect(page.getByRole("alert")).toContainText("New chats start in this agent.");
  expect(settingsOf(serve.home).agent.reviewer.steps).toBe(20);

  // The next chat's system prompt is the agent's.
  provider.push(answer("PINEAPPLE"));
  await send(page, "/new");
  await send(page, "look at it");
  await expect(transcript(page)).toContainText("PINEAPPLE");
  expect(JSON.stringify(provider.requests.at(-1))).toContain("Say PINEAPPLE first.");
});

test("P3: a built-in agent's own value and its Reset, a command added, run and removed, and a helpers' limit", async ({ page, serve, provider }) => {
  await pair(page, serve);
  await openAgents(page);

  // A built-in agent nobody changed: its first field writes the entry; Reset takes it back.
  await button(page, "Open build").click();
  await page.getByText("More", { exact: true }).click();
  const heat = row(page, "agent-temperature").getByRole("spinbutton");
  await heat.click();
  await heat.pressSequentially("0.4");
  await heat.press("Enter");
  await expect(row(page, "agent-temperature").getByRole("status")).toContainText("Saved.");
  expect(settingsOf(serve.home).agent.build.temperature).toBe(0.4);
  await row(page, "agent-temperature").getByRole("button", { name: "Reset" }).click();
  await expect.poll(() => settingsOf(serve.home).agent?.build?.temperature).toBeUndefined();
  await button(page, "‹ Agents and commands").click();

  await button(page, "Add a command").click();
  await expect(page.locator("#new-name")).toBeFocused();
  await page.keyboard.type("ship");
  await page.getByRole("textbox", { name: "Its text" }).pressSequentially("Ship $ARGUMENTS now");
  await button(page, "Next").click();
  await confirm(page, "Add the command /ship?");
  await expect.poll(() => settingsOf(serve.home).command?.ship?.template).toBe("Ship $ARGUMENTS now");
  await button(page, "Open ship").click();
  await expect(row(page, "command-template").getByRole("button", { name: "Reset" })).toHaveCount(0);
  await button(page, "‹ Agents and commands").click();

  // Run in the next chat: its text reaches the model.
  provider.push(answer("shipped"));
  await send(page, "/new");
  await send(page, "/ship the fix");
  await expect(transcript(page)).toContainText("shipped");
  expect(JSON.stringify(provider.requests.at(-1))).toContain("Ship the fix now");
  await openAgents(page);
  await button(page, "Open ship").click();
  await button(page, "Remove ship").click();
  await expect.poll(() => settingsOf(serve.home).command?.ship).toBeUndefined();
  await expect(page.locator("#set-h")).toHaveText("Agents and commands");

  // Raising a limit asks first.
  const parallel = row(page, "subagents.parallel").getByRole("spinbutton");
  await parallel.fill("5");
  await parallel.press("Enter");
  await confirm(page, "More helpers may then run at once.");
  await expect.poll(() => settingsOf(serve.home).subagents?.parallel).toBe(5);
});

for (const scheme of ["dark", "light"] as const) {
  test(`P3: the lists, a sheet and a form have no serious axe violation and fit 390 px, ${scheme} theme`, async ({ page, serve }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await pair(page, serve);
    await openAgents(page);
    await page.setViewportSize({ width: 390, height: 844 });
    const found: string[] = [];
    const check = async (where: string) => {
      const result = await new AxeBuilder({ page }).analyze();
      found.push(...result.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `${where}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`));
      const width = await page.evaluate(() => Math.max(document.documentElement.scrollWidth, ...[...document.querySelectorAll(".sbody")].map((e) => e.scrollWidth)));
      if (width > 390) found.push(`${where}: ${width} px wide`);
    };
    await check("the section");
    await button(page, "Open build").click();
    await expect(page.locator("#set-h")).toHaveText("build");
    await check("a sheet");
    await button(page, "‹ Agents and commands").click();
    await button(page, "Add a command").click();
    await expect(page.locator("#new-name")).toBeFocused();
    await check("a form");
    await page.screenshot({ path: `test-results/p3-form-${scheme}.png`, fullPage: true });
    expect(found).toEqual([]);
  });
}
