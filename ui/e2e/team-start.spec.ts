// TS2: the Team place before there is a team against the mock wire (V0.3.1 §12.6 "TS2: tests"; the fake engine is
// e2e/team-start-fixtures.ts in TS1's shapes). Start and join by keyboard, the confirm gated as Review's approve, the
// refusals' words, the forge's people on a click, hostile names as text, 390 px, axe with no serious finding.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWire } from "./mock-wire";
import { HOSTILE_AUTHORS, startFixture, SUGGESTED, type StartFixture } from "./team-start-fixtures";

async function open(page: Page, fx: Partial<StartFixture> = {}): Promise<MockWire> {
  const mock = await installMockWire(page, { teamStart: startFixture(fx) });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("navigation", { name: "Chats and places" }).getByRole("button", { name: "Team" }).click();
  await expect(page.getByRole("main", { name: "Team" })).toBeVisible();
  return mock;
}
const heading = (page: Page) => page.getByRole("heading", { level: 2 });
/** What the page sent besides `/team` itself (the sidebar and the place each read it). */
const sent = (mock: MockWire) => mock.teamStart!.sent.filter((c) => c !== "/team");

/** Tab until `name` has the focus (the gate counts a key only after a focus that arrived by Tab). */
async function tabTo(page: Page, name: RegExp) {
  const target = page.getByRole("button", { name });
  await expect(target).toBeEnabled(); // a disabled button takes no focus
  for (let i = 0; i < 40 && !(await target.evaluate((el) => el === document.activeElement).catch(() => false)); i++) await page.keyboard.press("Tab");
  await expect(target).toBeFocused();
  await page.waitForTimeout(300); // Enter counts 250 ms after a focus that arrived by Tab (KEY_ARRIVAL_MS)
}

test("start by keyboard: Look, the whole plan, Enter on the confirm, the result's to-do list", async ({ page }) => {
  const mock = await open(page);
  await expect(heading(page)).toHaveText("Start a team for acme/tamarind");
  expect(sent(mock)).toEqual([]);
  await page.getByLabel("Team repository").focus();
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("Start the team team-knowledge");
  expect(sent(mock)).toEqual([`/team start ${SUGGESTED} --plan`]);
  await page.getByText("End of the plan").scrollIntoViewIfNeeded();
  await tabTo(page, /^Start the team/);
  await expect(page.getByRole("button", { name: /^Start the team/ })).toBeEnabled();
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("Team team-knowledge started");
  expect(sent(mock).at(-1)).toMatch(new RegExp(`^/team start ${SUGGESTED} --confirm sha256:[0-9a-f]{64}$`));
  await expect(page.locator(".ts-next > li")).toHaveCount(3);
  await expect(page.locator(".ts-next")).toContainText("Haecceity sends no invitation");
});

test("a script's click on the confirm sends nothing; a pointer's does", async ({ page }) => {
  const mock = await open(page);
  await page.getByRole("button", { name: "Look at this repository" }).click();
  const confirm = page.getByRole("button", { name: /^Start the team/ });
  await page.getByText("End of the plan").scrollIntoViewIfNeeded();
  await expect(confirm).toBeEnabled();
  await confirm.evaluate((b) => (b as HTMLButtonElement).click());
  await page.waitForTimeout(400);
  expect(sent(mock).some((c) => c.includes("--confirm"))).toBe(false);
  await confirm.click();
  await expect(heading(page)).toHaveText("Team team-knowledge started");
});

test("join by keyboard from a folder with no repository, with the lead's fingerprint", async ({ page }) => {
  const mock = await open(page, { state: "no_repository", found: "team" });
  await expect(heading(page)).toHaveText("A team follows work in a git repository");
  await tabTo(page, /^Invited to a team/);
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("Join a team");
  await page.getByLabel("Team repository").fill(SUGGESTED);
  await page.getByLabel("Your lead's key fingerprint (optional)").fill("SHA256:abc");
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("Join the team team-knowledge");
  await expect(page.locator(".ts-found")).toContainText("not yet verified on this machine");
  await page.getByText("End of the plan").scrollIntoViewIfNeeded();
  await tabTo(page, /^Join the team/);
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("You joined acme/team-knowledge");
  expect(sent(mock).at(-1)).toMatch(/^\/team join \S+ --lead-key SHA256:abc --confirm sha256:/);
});

for (const [push, words, here] of [
  ["refused", "github.com refused the push", "the key and the copy stay"],
  ["offline", "github.com did not answer (offline?)", "the key and the copy stay"],
  ["stale", "changed since the plan was made", "nothing was written"],
] as const)
  test(`a refused write (${push}) says what happened at each place`, async ({ page }) => {
    await open(page, { push });
    await page.getByRole("button", { name: "Look at this repository" }).click();
    await page.getByText("End of the plan").scrollIntoViewIfNeeded();
    await page.getByRole("button", { name: /^Start the team/ }).click();
    await expect(heading(page)).toHaveText("The team was not started");
    await expect(page.getByRole("alert")).toContainText(words);
    await expect(page.locator(".ts-facts")).toContainText(here);
    await expect(page.locator(".ts-facts")).toContainText("unchanged");
  });

test("the config could not be written: the team exists, the line to add is the first step", async ({ page }) => {
  await open(page, { push: "config" });
  await page.getByRole("button", { name: "Look at this repository" }).click();
  await page.getByText("End of the plan").scrollIntoViewIfNeeded();
  await page.getByRole("button", { name: /^Start the team/ }).click();
  await expect(heading(page)).toHaveText("Team team-knowledge started");
  await expect(page.locator(".note")).toContainText("Your settings were not changed.");
  await expect(page.locator(".ts-next > li").first()).toContainText(`"team": { "repository": "${SUGGESTED}" }`);
});

test("the forge's people only on a click, as a separate list; a 403 in one line", async ({ page }) => {
  const mock = await open(page);
  await page.getByRole("button", { name: "Ask GitHub who can push here" }).click();
  await expect(page.locator(".ts-sub4")).toContainText("from github.com");
  await expect(page.locator(".ts-people")).toContainText("<i>mallory</i>");
  expect(await page.locator(".ts-people i").count()).toBe(0);
  expect(sent(mock)).toEqual(["/team people --forge"]);
  const other = await open(page, { people: "forbidden" });
  await page.getByRole("button", { name: "Ask GitHub who can push here" }).click();
  await expect(page.locator(".ts-said")).toHaveText("github.com lists collaborators only to people with push access");
  expect(sent(other)).toEqual(["/team people --forge"]);
});

test("hostile author names are text in their column", async ({ page }) => {
  await open(page, { authors: HOSTILE_AUTHORS });
  await expect(page.locator(".ts-people")).toContainText("<img src=x onerror=alert(1)> Eve");
  await expect(page.locator(".ts-people")).toContainText("Trent\\nRole: lead");
  expect(await page.locator(".ts-people img").count()).toBe(0);
});

test("390 px: the start page, the plan and the result fit the width", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await installMockWire(page, { teamStart: startFixture() });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/team");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("Start a team for acme/tamarind");
  const width = () => page.evaluate(() => document.documentElement.scrollWidth);
  expect(await width()).toBeLessThanOrEqual(390);
  await page.getByRole("button", { name: "Look at this repository" }).click();
  await expect(heading(page)).toHaveText("Start the team team-knowledge");
  expect(await width()).toBeLessThanOrEqual(390);
  await page.getByText("End of the plan").scrollIntoViewIfNeeded();
  await page.getByRole("button", { name: /^Start the team/ }).click();
  await expect(heading(page)).toHaveText("Team team-knowledge started");
  expect(await width()).toBeLessThanOrEqual(390);
});

test("axe: no serious finding on the start page, the plan and the result, in both themes", async ({ page }) => {
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, { authors: HOSTILE_AUTHORS });
    const check = async (what: string) => {
      const r = await new AxeBuilder({ page }).analyze();
      const bad = r.violations.filter((v) => v.impact === "serious" || v.impact === "critical");
      expect(bad.map((v) => `${what}: ${v.id} ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
    };
    await check("start");
    await page.getByRole("button", { name: "Look at this repository" }).click();
    await expect(heading(page)).toHaveText("Start the team team-knowledge");
    await check("plan");
    await page.getByText("End of the plan").scrollIntoViewIfNeeded();
    await page.getByRole("button", { name: /^Start the team/ }).click();
    await expect(heading(page)).toHaveText("Team team-knowledge started");
    await check("done");
  }
});
