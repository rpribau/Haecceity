// ST6r (SETTINGS-UI.md §9.4 Web, §9.5, §9.7 Terminal) against the mock wire with real (trusted) clicks: a web source
// turned off (a new entry of the map), the two questions of Knowledge and chats, plain characters as three choices, a
// budget typed, and axe on Web, Knowledge and chats, Memory and context and Terminal, the question open, in both themes.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";
import { st6rOptions } from "./settings-st6r-fixtures";

async function open(page: Page) {
  const mock = await installMockWire(page, st6rOptions);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  return mock;
}

const nav = (page: Page) => page.getByRole("navigation", { name: "Settings" });
const section = async (page: Page, name: string) => {
  const more = nav(page).locator("details.st-more-nav");
  if ((await more.locator("button", { hasText: name }).count()) && !(await more.evaluate((d) => (d as HTMLDetailsElement).open))) await more.locator("summary").click();
  await nav(page).getByRole("button", { name, exact: true }).click();
};
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);
const moreRows = async (page: Page) => {
  const more = page.locator(".sbody details.st-more").first();
  if (!(await more.evaluate((d) => (d as HTMLDetailsElement).open))) await more.locator("summary").click();
};

test("Web: a budget typed, and a source turned off with a real click, then read back as the host's row", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Web");
  const turn = row(page, "web.limits.searches_per_turn").getByRole("spinbutton");
  await turn.fill("12");
  await turn.press("Enter");
  await expect(row(page, "web.limits.searches_per_turn").getByRole("status")).toContainText("It applies the next time Haecceity starts.");
  await moreRows(page);
  const sources = row(page, "web.sources");
  await expect(sources).toContainText("GitHub · Needs a key");
  await expect(page.locator(".sbody")).not.toContainText("GITHUB_TOKEN");
  const wiki = sources.getByRole("switch", { name: "Wikipedia" });
  await wiki.evaluate((b) => (b as HTMLButtonElement).click());
  await expect(sources.getByRole("status")).toContainText("only a click or a key of yours");
  await wiki.click();
  await expect(wiki).toHaveAttribute("aria-checked", "false");
  await expect(sources.getByRole("status")).toContainText("Saved. It applies the next time Haecceity starts.");
  expect(mock.settingsHost!.writes).toEqual([
    { key: "web.limits.searches_per_turn", value: 12, confirmed: false },
    { key: "web.sources.wikipedia.enabled", value: false, confirmed: false },
  ]);
  await sources.getByRole("button", { name: "Undo" }).click();
  await expect(wiki).toHaveAttribute("aria-checked", "true");
});

test("Knowledge and chats: turning chats off and emptying old text each ask in the page first", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Knowledge and chats");
  const chats = row(page, "knowledge.chats.enabled");
  await chats.getByRole("switch").click();
  const ask = chats.getByRole("group", { name: "Turn off chats on the map?" });
  await expect(ask).toContainText("The chats themselves stay.");
  await ask.getByRole("button", { name: "Keep them" }).click();
  await expect(ask).toHaveCount(0);
  await expect(chats.getByRole("switch")).toHaveAttribute("aria-checked", "true");
  expect(mock.settingsHost!.writes).toEqual([]);
  await chats.getByRole("switch").click();
  await chats.getByRole("button", { name: "Turn off" }).click();
  await expect(chats.getByRole("switch")).toHaveAttribute("aria-checked", "false");
  const retain = row(page, "knowledge.chats.retain_days");
  await retain.getByRole("radio", { name: "After" }).click();
  const empty = retain.getByRole("group", { name: "Empty the text of chats older than 30 days?" });
  await empty.getByRole("button", { name: "Empty it" }).click();
  await expect(retain.getByRole("status")).toContainText("the text already emptied does not come back.");
  expect(mock.settingsHost!.writes).toEqual([
    { key: "knowledge.chats.enabled", value: false, confirmed: false },
    { key: "knowledge.chats.retain_days", value: 30, confirmed: false },
  ]);
});

test("Terminal: plain characters is Automatic, Always or Never; Keys waits for the second step", async ({ page }) => {
  const mock = await open(page);
  await section(page, "Terminal");
  const ascii = row(page, "tui.ascii");
  await expect(ascii.getByRole("radio", { name: "Automatic" })).toHaveAttribute("aria-checked", "true");
  await ascii.getByRole("radio", { name: "Never" }).click();
  await expect(ascii.getByRole("radio", { name: "Never" })).toHaveAttribute("aria-checked", "true");
  await ascii.getByRole("radio", { name: "Automatic" }).click();
  await expect(ascii.getByRole("radio", { name: "Automatic" })).toHaveAttribute("aria-checked", "true");
  expect(mock.settingsHost!.writes).toEqual([
    { key: "tui.ascii", value: false, confirmed: false },
    { key: "tui.ascii", value: undefined, confirmed: false },
  ]);
  await expect(row(page, "tui.mouse")).toContainText("Applies the next time the terminal UI starts.");
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: ST6r's sections have no serious violation, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const found: string[] = [];
    const check = async (where: string) => {
      const result = await new AxeBuilder({ page }).analyze();
      found.push(...result.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `${where}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`));
    };
    for (const name of ["Web", "Memory and context", "Terminal", "Knowledge and chats"]) {
      await section(page, name);
      await moreRows(page);
      await expect(page.locator(".sbody [data-row]").first()).toBeVisible();
      await check(name);
    }
    await row(page, "knowledge.chats.enabled").getByRole("switch").click();
    await expect(page.getByRole("group", { name: "Turn off chats on the map?" })).toBeVisible();
    await check("the question");
    expect(found).toEqual([]);
  });
}
