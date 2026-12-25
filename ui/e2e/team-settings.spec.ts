// Settings › Team and forges (SETTINGS-UI.md §9.6, [A5], [A11]; ST6d) against the mock wire's pretend host
// (e2e/team-settings-fixtures.ts): "Add your own Gitea" in its three parts with trusted clicks and a real file chooser,
// the host's confirmation (a weakening), the forge listed after; a forge signed in keeps its controls away; the team
// rows' confirmed direction; axe in both themes; visual baselines of the screens, light and dark, wide and narrow.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { ROOT_PEM, teamOptions } from "./team-settings-fixtures";

async function open(page: Page, options: MockWireOptions = teamOptions()) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  const narrow = (page.viewportSize()?.width ?? 1440) <= 860;
  if (narrow) await page.getByRole("button", { name: "Team and forges" }).click();
  else await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Team and forges", exact: true }).click();
  await expect(page.getByRole("heading", { level: 2, name: "Team and forges" })).toBeVisible();
  return mock;
}

const pem = { name: "home-ca.pem", mimeType: "application/x-pem-file", buffer: Buffer.from(ROOT_PEM) };

async function threeParts(page: Page) {
  await page.getByRole("button", { name: "Add your own Gitea" }).click();
  await page.getByLabel("Its address").fill("git.lab.lan");
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("switch", { name: "It is on my own network" })).toHaveAttribute("aria-checked", "true");
  await page.getByRole("button", { name: "Next" }).click();
  await page.locator('input[type="file"]').setInputFiles(pem);
  await expect(page.getByText("home-ca.pem · 1 certificate")).toBeVisible();
}

test("Add your own Gitea: three parts, the host's confirmation, then the forge in the list", async ({ page }) => {
  const mock = await open(page);
  await threeParts(page);
  expect(mock.settingsHost!.writes).toEqual([]);
  await page.getByRole("button", { name: "Add git.lab.lan" }).click();
  const sheet = page.getByRole("dialog", { name: "Add your own Gitea at git.lab.lan?" });
  await expect(sheet).toBeVisible();
  await expect(sheet).toContainText("This makes Haecceity less careful");
  await expect(sheet).toContainText("Compare the fingerprint with the one your administrator gave you");
  const yes = sheet.getByRole("button", { name: "Add your own Gitea at git.lab.lan" });
  await expect(yes).toBeEnabled();
  expect(mock.settingsHost!.writes).toEqual([]);
  await yes.click();
  await expect(sheet).toBeHidden();
  expect(mock.settingsHost!.writes).toEqual([
    { key: 'forge."git.lab.lan".kind', value: "gitea", confirmed: true },
    { key: 'forge."git.lab.lan".allow_private', value: true, confirmed: true },
    { key: 'forge."git.lab.lan".ca_file', value: ROOT_PEM, confirmed: true },
  ]);
  const list = page.getByRole("list", { name: "Forges" });
  await expect(list).toContainText("git.lab.lan");
  await expect(list.getByRole("listitem").filter({ hasText: "git.lab.lan" })).toContainText("On your own network · your own certificate");
});

test("a forge not signed in: its network off is direct; a forge signed in: Sign out first, no controls", async ({ page }) => {
  let mock = await open(page);
  await page.getByRole("button", { name: "Open git.home.lan" }).click();
  await expect(page.getByRole("heading", { level: 2, name: "git.home.lan" })).toBeVisible();
  await page.getByRole("switch", { name: "It is on my own network" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Saved" })).toBeVisible();
  expect(mock.settingsHost!.writes).toEqual([{ key: 'forge."git.home.lan".allow_private', value: false, confirmed: false }]);
  mock = await open(page, teamOptions(true));
  await page.getByRole("button", { name: "Open git.home.lan" }).click();
  await expect(page.locator(".note")).toContainText("Sign out of git.home.lan first.");
  await expect(page.getByRole("switch")).toHaveCount(0);
  await expect(page.locator('input[type="file"]')).toHaveCount(0);
  expect(mock.settingsHost!.writes).toEqual([]);
});

test("sharing from a chat: Notes asks first, Nothing is direct", async ({ page }) => {
  const mock = await open(page);
  const r = page.locator('[data-row="team.chats.share"]');
  await r.getByRole("radio", { name: "Notes", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Change “Sharing from a chat”?" });
  await expect(sheet).toContainText("More of a chat may then be shared with the team.");
  await sheet.getByRole("button", { name: /^(Keep|Cancel)/ }).click();
  await expect(sheet).toBeHidden();
  expect(mock.settingsHost!.writes).toEqual([]);
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: Team and forges and Add your own Gitea, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const found: string[] = [];
    const check = async (where: string) => {
      const result = await new AxeBuilder({ page }).analyze();
      found.push(...result.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `${where}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`));
    };
    await check("Team and forges");
    await threeParts(page);
    await check("Add your own Gitea");
    await page.getByRole("button", { name: "Add git.lab.lan" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await check("the confirmation");
    expect(found).toEqual([]);
  });
}

const SCREENS: Record<string, { options?: MockWireOptions; act?: (page: Page) => Promise<void>; ready: (page: Page) => Promise<void> }> = {
  "team-settings": { ready: async (page) => expect(page.getByRole("list", { name: "Forges" })).toContainText("git.home.lan") },
  "team-add-gitea": {
    act: threeParts,
    ready: async (page) => expect(page.getByRole("button", { name: "Add git.lab.lan" })).toBeVisible(),
  },
  "team-gitea-confirm": {
    act: async (page) => {
      await threeParts(page);
      await page.getByRole("button", { name: "Add git.lab.lan" }).click();
    },
    ready: async (page) => expect(page.getByRole("dialog").getByRole("button", { name: "Add your own Gitea at git.lab.lan" })).toBeEnabled(),
  },
  "team-forge-signed-in": {
    options: teamOptions(true),
    act: async (page) => page.getByRole("button", { name: "Open git.home.lan" }).click(),
    ready: async (page) => expect(page.locator(".note")).toContainText("Sign out of git.home.lan first."),
  },
};

for (const scheme of ["dark", "light"] as const) {
  test.describe(`${scheme}`, () => {
    test.use({ colorScheme: scheme });
    for (const [width, height] of [
      [1440, 900],
      [390, 844],
    ] as const) {
      for (const [name, s] of Object.entries(SCREENS)) {
        test(`${name} at ${width}`, async ({ page }) => {
          await page.setViewportSize({ width, height });
          await open(page, s.options);
          await s.act?.(page);
          await s.ready(page);
          await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
          await page.mouse.move(0, 0);
          await page.evaluate(() => document.fonts.ready);
          await expect(page).toHaveScreenshot(`${name}-${scheme}-${width}.png`, { animations: "disabled", caret: "hide", maxDiffPixelRatio: 0.01, fullPage: true });
        });
      }
    }
  });
}
