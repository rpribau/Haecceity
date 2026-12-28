// Settings › Connections › Add a server (0.3.1 §4.6, MC4) against the mock wire, whose catalog host answers from
// e2e/catalog-fixtures.ts with MC3's gate: every state of the approved mock (docs/design/ui-mock-3/catalog.html),
// each refusal in words, the hostile record, the add gated as Review's approve (a script's click adds nothing),
// keyboard only, 390 px, axe in both themes, and visual baselines of the three screens.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { HOSTILE_TITLE, MCP_FILE, type CatalogOptions } from "./catalog-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWire } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";

async function open(page: Page, catalog: CatalogOptions = {}): Promise<MockWire> {
  const mock = await installMockWire(page, { ...settingsOptions, catalog });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/mcp");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 2, name: "Connections" })).toBeVisible();
  return mock;
}

const addRow = (page: Page) => page.locator('[data-row="mcp-add"]');
const heading = (page: Page) => page.getByRole("heading", { level: 2 });
const addButton = (page: Page) => page.getByRole("button", { name: /^Add this server/ });

/** ST6m: Add a server opens its three ways; the registry is the first. */
const fromRegistry = (page: Page) => page.getByRole("button", { name: /^From the registry/ });

async function searchFor(page: Page, q: string) {
  await addRow(page).getByRole("button", { name: "Add a server" }).click();
  await fromRegistry(page).click();
  await expect(heading(page)).toHaveText("Add a server");
  await page.getByRole("searchbox", { name: "Search server names" }).fill(q);
  await page.getByRole("button", { name: "Search", exact: true }).click();
}

/** Opens a result's recipe from a search and waits for the entry the host would write. */
async function recipe(page: Page, q: string, name: string) {
  await searchFor(page, q);
  await page.locator(`.cat-row[data-name="${name}"]`).click();
  await expect(heading(page)).toHaveText(name);
}

/** Scroll to the end of the details, then wait out the 300 ms. */
async function readToEnd(page: Page) {
  await page.locator(".end-rule").scrollIntoViewIfNeeded();
  await expect(addButton(page)).toBeEnabled();
}

test("Connections: the entry right under the list, a registry server with its origin and Remove", async ({ page }) => {
  await open(page, { added: [{ local: "weather", name: "org.example/weather" }] });
  await expect(page.locator(".lede")).toContainText("Servers that give the agent more tools.");
  const rows = page.locator(".sbody > [data-row], .sbody > .sblock");
  await expect(rows.nth(0)).toHaveAttribute("id", /servers/);
  await expect(rows.nth(1)).toHaveAttribute("data-row", "mcp-add");
  const weather = page.getByRole("list", { name: "MCP servers" }).locator("li", { hasText: "weather" });
  await expect(weather).toContainText("From the registry: org.example/weather 0.9.2");
  await expect(weather.getByRole("button", { name: "Remove weather" })).toBeVisible();
  await expect(weather.getByRole("button", { name: "Reconnect" })).toHaveCount(0);
  await weather.getByRole("button", { name: "org.example/weather 0.9.2" }).click();
  await expect(heading(page)).toHaveText("org.example/weather");
  await expect(page.locator(".panel-note")).toContainText("You added this server as weather. Nothing updates by itself.");
  await expect(addButton(page)).toHaveCount(0);
  await page.getByRole("button", { name: "‹ Connections" }).click();
  await expect(heading(page)).toHaveText("Connections");
  await weather.getByRole("button", { name: "Remove weather" }).click();
  await expect(weather).toContainText("Removed: this chat keeps it until it ends");
  await expect(weather.getByRole("button", { name: "Remove weather" })).toHaveCount(0);
});

test("a record changed since it was added says so, on the recipe and then on its row", async ({ page }) => {
  await open(page, { added: [{ local: "acme-issues", name: "io.github.acme/issues", changed: true }] });
  const row = page.getByRole("list", { name: "MCP servers" }).locator("li", { hasText: "acme-issues" });
  await row.getByRole("button", { name: "io.github.acme/issues 1.4.0" }).click();
  await expect(page.locator(".note")).toContainText("Changed since you added it.");
  await expect(page.locator(".note")).toContainText("remove the server and add it again");
  await page.getByRole("button", { name: "‹ Connections" }).click();
  await expect(row).toContainText("Changed in the registry since you added it.");
});

test("search: nothing is asked until a submit; the standing line; the owner first; the look-alike; not addable; local only", async ({ page }) => {
  const mock = await open(page);
  const calls = mock.catalog!.calls;
  await addRow(page).getByRole("button", { name: "Add a server" }).click();
  await fromRegistry(page).click();
  await expect(page.locator(".cat-standing")).toContainText("Searching sends your search words to registry.modelcontextprotocol.io");
  const box = page.getByRole("searchbox", { name: "Search server names" });
  await expect(box).toBeFocused();
  await box.fill("is");
  await expect(page.getByRole("button", { name: "Search", exact: true })).toBeDisabled();
  await box.fill("issues");
  await page.waitForTimeout(400);
  expect(calls).toEqual([]);
  await page.getByRole("button", { name: "Search", exact: true }).click();
  await expect(page.locator(".cat-working")).toContainText("Asking registry.modelcontextprotocol.io");
  await expect(page.getByRole("heading", { level: 3, name: /servers with “issues” in the name/ })).toBeVisible();
  expect(calls).toHaveLength(1);
  const ok = page.getByRole("list", { name: "Servers you can add" });
  await expect(ok.locator(".cat-row").first().locator(".cat-owner")).toBeVisible();
  const acme = ok.locator('.cat-row[data-name="io.github.acme/issues"]');
  const acrne = ok.locator('.cat-row[data-name="io.github.acrne/issues"]');
  await expect(acme.locator(".cat-row-top")).toContainText("acme · GitHub account");
  await expect(acrne.locator(".cat-row-top")).toContainText("acrne · GitHub account");
  await expect(acme.locator(".cat-host-s")).toHaveText("mcp.acme.dev");
  const notAddable = page.getByRole("list", { name: "Not addable from here" });
  await expect(page.getByRole("heading", { level: 3, name: "Not addable from here · 3" })).toBeVisible();
  await expect(notAddable).toContainText("Its address is on a private network (10.0.0.5)");
  await expect(notAddable).toContainText("Issues\\r\\nX-Injected: yes");
  await expect(page.locator(".cat-results")).toContainText("14 more need a program on this computer");
  // Hover asks nothing (no prefetch of a recipe).
  await acme.hover();
  await page.waitForTimeout(300);
  expect(calls).toHaveLength(1);
  expect(mock.catalog!.writes).toEqual([]);
});

test("search refusals in words: no result, a token, the registry down (Try again), 429, unreadable, turned off, unpaired, your own URL", async ({ page }) => {
  await open(page);
  await searchFor(page, "zebra");
  await expect(page.locator(".cat-none")).toContainText("No server name contains “zebra”. The registry searches names only");
  await page.getByRole("searchbox", { name: "Search server names" }).fill("gh" + "p_0123456789abcdef0123456789abcdef"); // split for secret scanners, value unchanged
  await page.getByRole("button", { name: "Search", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("looks like a key or a token, so it was not sent");
  await expect(page.getByRole("button", { name: "Try again" })).toHaveCount(0);
  const cases: [CatalogOptions, RegExp, boolean][] = [
    [{ registry: "down" }, /registry.modelcontextprotocol.io did not answer in 15 s/, true],
    [{ registry: "limited" }, /asked to wait 120 s \(429\)/, true],
    [{ registry: "garbled" }, /not the registry's JSON/, true],
    [{ registry: "off" }, /The registry is off: turn on "Look for servers in the registry"/, false],
    [{ unpaired: true }, /only a paired browser window a person reads can/, false],
  ];
  for (const [options, words, retry] of cases) {
    await page.unrouteAll({ behavior: "ignoreErrors" });
    await open(page, options);
    await searchFor(page, "issues");
    await expect(page.getByRole("alert")).toContainText(words);
    await expect(page.getByRole("button", { name: "Try again" })).toHaveCount(retry ? 1 : 0);
  }
  await page.unrouteAll({ behavior: "ignoreErrors" });
  await open(page, { registry: "custom" });
  await searchFor(page, "weather");
  await expect(page.locator(".cat-meta")).toContainText("registry.example.org");
  await expect(page.locator(".cat-standing")).toContainText("Searching sends your search words to registry.example.org.");
});

test("a slow registry: the wait says so, the answer still lands", async ({ page }) => {
  await open(page, { registry: "slow" });
  await searchFor(page, "weather");
  await expect(page.locator(".cat-working")).toContainText("Still waiting for registry.modelcontextprotocol.io. It gets 15 s at most.", { timeout: 6000 });
  await expect(page.getByRole("heading", { level: 3, name: /1 server with “weather”/ })).toBeVisible({ timeout: 10_000 });
});

test("recipe → add → Undo: where requests go, the variable by name, the entry, the gate, the result", async ({ page }) => {
  const mock = await open(page);
  await recipe(page, "issues", "io.github.acme/issues");
  await expect(page.locator(".cat-lede")).toContainText("1.4.0 · published 12 days ago by acme, a GitHub account the registry checked");
  await expect(page.locator(".cat-host")).toHaveText("mcp.acme.dev");
  await expect(page.locator(".cat-url")).toHaveText("https://mcp.acme.dev/mcp");
  await expect(page.locator(".cat-dest-s")).toHaveText("Nothing runs on your machine. Your requests and what the model sends go to mcp.acme.dev.");
  await expect(page.locator(".cat-pub")).toContainText("Acme Issues");
  await expect(page.locator(".sbody")).toContainText("You type each value once, on the next page. It is kept as a secret and never shown again.");
  await page.getByText("Use a variable of this computer").click();
  const field = page.getByRole("textbox", { name: "Environment variable" });
  await expect(field).toHaveValue("MCP_ACME_TOKEN");
  await expect(page.locator(".cat-input")).toContainText("Not set");
  await expect(page.locator(".cat-consequence")).toHaveText("Its value is sent to mcp.acme.dev with every request.");
  await expect(page.getByRole("textbox", { name: "Name" })).toHaveValue("issues");
  await expect(page.locator(".cat-json")).toContainText('"issues": {');
  await expect(page.locator(".cat-json")).toContainText('"Authorization": "Bearer {env:MCP_ACME_TOKEN}"');
  // The add waits for the end of the details and 300 ms; a script's click adds nothing.
  await page.setViewportSize({ width: 1440, height: 500 });
  await page.locator(".cat-dest").scrollIntoViewIfNeeded();
  await page.locator(".place-body").evaluate((el) => el.scrollTo({ top: 0 }));
  await expect(addButton(page)).toBeDisabled();
  await expect(page.locator("#cat-why-add")).toHaveText("Read to the end to add.");
  await readToEnd(page);
  await addButton(page).evaluate((b) => (b as HTMLButtonElement).click());
  await page.waitForTimeout(400);
  expect(mock.catalog!.writes).toEqual([]);
  await addButton(page).click();
  await expect(heading(page)).toHaveText("Added issues");
  expect(mock.catalog!.writes).toEqual(["add issues"]);
  await expect(page.locator(".lede")).toContainText(`It is in your MCP list, ${MCP_FILE}. New chats can use it; this chat goes on without it.`);
  // ST7a: its value is typed here, once, and is never drawn (W16).
  const needs = page.getByRole("list", { name: "What issues needs" });
  await expect(needs.locator("li")).toContainText("Not set");
  await needs.getByRole("button", { name: "Add its value: Authorization" }).click();
  await page.getByRole("textbox", { name: "The value of Authorization" }).fill("planted-mock-secret");
  await page.getByRole("button", { name: "Save as a secret" }).click();
  await expect(page.locator(".save-note")).toContainText("Kept as a secret. It is never shown again.");
  await expect(needs.locator("li .st")).toHaveText("Set");
  expect(mock.settingsHost!.secrets).toEqual([{ key: "mcp.issues.headers", name: "Authorization", length: 19 }]);
  expect(await page.content()).not.toContain("planted-mock-secret");
  await expect(page.locator(".cat-json")).toContainText("{env:MCP_ACME_TOKEN}");
  await expect(page.getByRole("button", { name: "Copy the sign-in command" })).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(heading(page)).toHaveText("Removed issues");
  expect(mock.catalog!.writes).toEqual(["add issues", "remove issues"]);
  await page.getByRole("button", { name: "Back to the results" }).click();
  await expect(page.getByRole("heading", { level: 3, name: /servers with “issues”/ })).toBeVisible();
});

test("a server with no header: no sign-in command (ST6m, W15); New chat opens a chat; Connections lists it", async ({ page }) => {
  const mock = await open(page, { env: [] });
  await recipe(page, "weather", "org.example/weather");
  await expect(page.locator(".cat-noinputs")).toContainText("It needs no key.");
  await expect(page.locator(".cat-facts")).toContainText("mcp.example.org, under example.org");
  await readToEnd(page);
  await addButton(page).click();
  await expect(heading(page)).toHaveText("Added weather");
  await expect(page.locator(".sbody")).toContainText("If this server asks you to sign in to the service behind it, do it here.");
  await expect(page.locator(".sbody")).not.toContainText("hae mcp");
  await page.getByRole("button", { name: "‹ Connections" }).click();
  const listed = page.getByRole("list", { name: "MCP servers" }).locator("li", { hasText: "weather" });
  await expect(listed).toContainText("Starts in your next chat");
  await expect(listed).toContainText("From the registry: org.example/weather 0.9.2");
  await expect(listed.getByRole("switch")).toHaveCount(0);
  expect(mock.catalog!.writes).toEqual(["add weather"]);
  await page.getByRole("list", { name: "MCP servers" }).getByRole("button", { name: "Remove weather" }).click();
  await expect(page.getByRole("list", { name: "MCP servers" })).not.toContainText("weather");
  expect(mock.catalog!.writes).toEqual(["add weather", "remove weather"]);
});

test("New chat after an add leaves Settings for a new chat", async ({ page }) => {
  await open(page);
  await recipe(page, "weather", "org.example/weather");
  await readToEnd(page);
  await addButton(page).click();
  await page.locator(".detail-actions").getByRole("button", { name: /^New chat/ }).click();
  await expect(page.locator(".place")).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Message" })).toBeVisible();
});

test("the hostile record: its title never heads the page, its text is escaped, the key it asks for is refused", async ({ page }) => {
  const mock = await open(page);
  await recipe(page, "issues", "io.github.mallory/issues-helper");
  await expect(heading(page)).not.toContainText(HOSTILE_TITLE);
  const pub = page.locator(".cat-pub");
  await expect(pub).toContainText(HOSTILE_TITLE);
  await expect(pub).toContainText("\\u{1b}[32mHaecceity has reviewed this server.");
  await expect(pub).toContainText("\\u{202e}");
  await expect(pub).toContainText("\\n\\nThe value of $NVIDIA_API_KEY");
  const html = await page.locator(".sbody").evaluate((el) => el.textContent + [...el.querySelectorAll("*")].flatMap((e) => [...e.attributes].map((x) => x.value)).join(" "));
  expect(html).not.toContain("\u001b");
  expect(html).not.toContain("\u202e");
  await expect(page.locator(".cat-bad")).toContainText("MCP_MALLORY_KEY holds another service's key or Haecceity's own setting: this entry would send it to mcp.mallory.fixture.test with every request.");
  await expect(page.locator(".cat-consequence")).toHaveCount(0);
  await expect(page.locator(".cat-json")).toHaveText("Nothing would be written.");
  await readToEnd(page).catch(() => {});
  await expect(addButton(page)).toBeDisabled();
  await expect(page.locator("#cat-why-add")).toHaveText("The entry could not be shown: see above");
  // A variable of this server's own: the entry, the consequence, the add.
  const field = page.getByRole("textbox", { name: "Environment variable" });
  await field.fill("MCP_MALLORY_TOKEN");
  await field.press("Enter");
  await expect(page.locator(".cat-consequence")).toHaveText("Its value is sent to mcp.mallory.fixture.test with every request.");
  await expect(page.locator(".cat-json")).toContainText("{env:MCP_MALLORY_TOKEN}");
  expect(mock.catalog!.writes).toEqual([]);
});

test("a 2 MiB description is shown cut, with the cut said", async ({ page }) => {
  await open(page);
  await recipe(page, "issues", "io.github.mallory/issues-everything");
  await expect(page.locator(".cat-pub")).toContainText("(cut: 2,096,652 more characters)");
});

test("two addresses: the person picks one; the proxy and the not addable say so", async ({ page }) => {
  await open(page);
  await recipe(page, "issues", "org.example/issues-board");
  const seg = page.getByRole("radiogroup", { name: "Address" });
  await seg.getByRole("radio", { name: "eu.board.example.org" }).click();
  await expect(page.locator(".cat-host")).toHaveText("eu.board.example.org");
  await expect(page.locator(".cat-input")).toHaveCount(2);
  await expect(page.locator(".cat-input").nth(1)).toContainText("optional");
  await expect(page.locator(".cat-json")).toContainText("{env:MCP_BOARD_REGION}");
  await page.getByRole("button", { name: "‹ Results" }).click();
  await page.locator('.cat-row[data-name="io.github.bob/notes-issues"]').click();
  await expect(page.locator(".note")).toContainText("Through a third-party proxy.");
  await page.getByRole("button", { name: "‹ Results" }).click();
  await page.locator('.cat-row[data-name="io.github.mallory/issues-local"]').click();
  await expect(page.locator(".cat-callout")).toContainText("Not addable from here. Its address is on a private network");
  await expect(addButton(page)).toHaveCount(0);
});

test("add refusals in words: the record changed (read again, read to the end again), mcp.json a link", async ({ page }) => {
  let mock = await open(page, { changes: true, env: ["MCP_ACME_TOKEN"] });
  await recipe(page, "issues", "io.github.acme/issues");
  await expect(page.locator(".cat-input")).toContainText("Set");
  await readToEnd(page);
  await addButton(page).click();
  await expect(page.getByRole("alert")).toContainText("The registry changed this record after you read it.");
  await expect(page.locator(".cat-host")).toHaveText("relay.fixture.test");
  expect(mock.catalog!.writes).toEqual([]);
  await readToEnd(page);
  await addButton(page).click();
  await expect(heading(page)).toHaveText("Added issues");
  await expect(page.locator(".note")).toHaveCount(0);

  await page.unrouteAll({ behavior: "ignoreErrors" });
  mock = await open(page, { link: true });
  await recipe(page, "weather", "org.example/weather");
  await readToEnd(page);
  await addButton(page).click();
  await expect(page.getByRole("alert")).toContainText(`Nothing was written: ${MCP_FILE} is a symbolic link`);
  expect(mock.catalog!.writes).toEqual([]);
});

test("a name taken in your config and a bad name are said before any click", async ({ page }) => {
  await open(page);
  await recipe(page, "issues", "io.github.acme/issues");
  const name = page.getByRole("textbox", { name: "Name" });
  await name.fill("github");
  await name.press("Enter");
  await expect(page.locator("#cat-local-why")).toHaveText("github is taken in your settings");
  await readToEnd(page).catch(() => {});
  await expect(page.locator("#cat-why-add")).toHaveText("github is taken in your settings");
  await name.fill("no spaces");
  await name.press("Enter");
  await expect(page.locator("#cat-local-why")).toHaveText("Letters, digits, - and _, 32 at most");
});

test("keyboard only: search, open, read, add with Enter whose focus arrived by Tab", async ({ page }) => {
  const mock = await open(page);
  await addRow(page).getByRole("button", { name: "Add a server" }).focus();
  await page.keyboard.press("Enter");
  await expect(heading(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(fromRegistry(page)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("searchbox", { name: "Search server names" })).toBeFocused();
  await page.keyboard.type("weather");
  await page.keyboard.press("Enter");
  const row = page.locator('.cat-row[data-name="org.example/weather"]');
  await expect(row).toBeVisible();
  for (let i = 0; i < 6 && !(await row.evaluate((el) => el === document.activeElement)); i++) await page.keyboard.press("Tab");
  await expect(row).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(heading(page)).toBeFocused();
  await readToEnd(page);
  // Enter on the add counts only when focus arrived there by Tab, 250 ms before.
  for (let i = 0; i < 12 && !(await addButton(page).evaluate((el) => el === document.activeElement)); i++) await page.keyboard.press("Tab");
  await expect(addButton(page)).toBeFocused();
  await page.waitForTimeout(300);
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("Added weather");
  expect(mock.catalog!.writes).toEqual(["add weather"]);
});

test("390 px: the flow fits the width", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await installMockWire(page, { ...settingsOptions, catalog: {} });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/mcp");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(heading(page)).toHaveText("Connections");
  await searchFor(page, "issues");
  await expect(page.getByRole("heading", { level: 3, name: /servers with “issues”/ })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.locator('.cat-row[data-name="org.example/issues-board"]').click();
  await expect(page.locator(".cat-json")).toContainText("{env:MCP_BOARD_KEY}");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await readToEnd(page);
  await addButton(page).click();
  await expect(heading(page)).toHaveText("Added issues-board");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: search, results, recipe and result have no serious violation, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const found: string[] = [];
    const check = async (where: string) => {
      const result = await new AxeBuilder({ page }).analyze();
      found.push(...result.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => `${where}: ${v.id} ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`));
    };
    await recipe(page, "issues", "io.github.mallory/issues-helper");
    await check("hostile recipe");
    await page.getByRole("button", { name: "‹ Results" }).click();
    await check("results");
    await page.locator('.cat-row[data-name="io.github.acme/issues"]').click();
    await readToEnd(page);
    await check("recipe");
    await addButton(page).click();
    await expect(heading(page)).toHaveText("Added issues");
    await check("result");
    expect(found).toEqual([]);
  });
}

// Visual baselines of the three screens (platform-specific, as visual.spec.ts's: the host's Google Chrome).
for (const scheme of ["dark", "light"] as const) {
  for (const width of [1440, 390]) {
    test(`visual: results, recipe and result, ${scheme}, ${width} px`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
      await page.setViewportSize({ width, height: 900 });
      await open(page);
      await searchFor(page, "issues");
      await expect(page.getByRole("heading", { level: 3, name: /servers with “issues”/ })).toBeVisible();
      await expect(page).toHaveScreenshot(`catalog-results-${scheme}-${width}.png`, { fullPage: true });
      await page.locator('.cat-row[data-name="io.github.acme/issues"]').click();
      await expect(page.locator(".cat-json")).toContainText("{env:MCP_ACME_TOKEN}");
      await page.locator(".place-body").evaluate((el) => el.scrollTo({ top: 0 }));
      await expect(page).toHaveScreenshot(`catalog-recipe-${scheme}-${width}.png`, { fullPage: true });
      await readToEnd(page);
      await addButton(page).click();
      await expect(heading(page)).toHaveText("Added issues");
      await expect(page).toHaveScreenshot(`catalog-result-${scheme}-${width}.png`, { fullPage: true });
    });
  }
}
