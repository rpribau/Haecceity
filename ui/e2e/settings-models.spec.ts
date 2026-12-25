// ST6a against the mock wire (SETTINGS-UI.md §9.1, §9.2; the approved mock's model sheet and providers screen): the
// model sheet by pointer and by keyboard (Escape closes it, the focus goes back), a model of a provider's own list
// saved, thinking for new chats, the providers table and a provider's sheet; axe in both themes with the sheet open.
// Every click is a real (trusted) one; the live list is the set-up fixture's (e2e/setup-fixtures.ts), no provider.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { hostFixture, settingsOptions } from "./settings-fixtures";

const options: MockWireOptions = {
  ...settingsOptions,
  setup: { ready: "all" },
  settingsHost: { ...hostFixture, entryKinds: { models: (path) => (path[2] === "enable_thinking" ? { kind: "bool" } : { kind: "int", min: 0, max: 1_000_000, unit: "tokens" }) } },
};

async function open(page: Page, name: string, o: MockWireOptions = options) {
  const mock = await installMockWire(page, o);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name, exact: true }).click();
  return mock;
}
const row = (page: Page, id: string) => page.locator(`[data-row="${id}"]`);
const sheet = (page: Page) => page.getByRole("dialog", { name: "Model for new chats" });

test("the model sheet: ready providers first, the live list, a pick saved with the line for a model not measured", async ({ page }) => {
  const mock = await open(page, "Models");
  const button = row(page, "model").getByRole("button", { name: /nemotron-3-ultra/ });
  await button.click();
  await expect(sheet(page)).toBeVisible();
  await expect(sheet(page).getByRole("searchbox", { name: "Find a model" })).toBeFocused();
  await expect(sheet(page)).toContainText("Measured with Haecceity");
  await expect(sheet(page)).toContainText("Asked integrate.api.nvidia.com for its list just now.");
  await expect(sheet(page)).not.toContainText("NVIDIA_API_KEY");
  await sheet(page).getByRole("searchbox", { name: "Find a model" }).fill("kimi");
  await sheet(page).getByRole("button", { name: /kimi-k2-instruct/ }).first().click();
  await expect(sheet(page)).toBeHidden();
  await expect(row(page, "model").getByRole("status")).toContainText("Haecceity has not measured this model: it uses general settings for it.");
  expect(mock.settingsHost!.writes.at(-1)).toMatchObject({ key: "model", value: "moonshotai/kimi-k2-instruct" });
});

test("the model sheet by keyboard: Enter opens it, Escape closes it and gives the focus back, nothing saved", async ({ page }) => {
  const mock = await open(page, "Models");
  const button = row(page, "model").getByRole("button", { name: /nemotron-3-ultra/ });
  await button.focus();
  await page.keyboard.press("Enter");
  await expect(sheet(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(sheet(page)).toBeHidden();
  await expect(button).toBeFocused();
  expect(mock.settingsHost!.writes).toEqual([]);
});

test("a provider with no key yet: its models wait, and Add a key opens the set-up's key step", async ({ page }) => {
  await open(page, "Models");
  await row(page, "model").getByRole("button", { name: /nemotron-3-ultra/ }).click();
  await sheet(page).getByRole("button", { name: /^Anthropic/ }).click();
  await expect(sheet(page)).toContainText("Anthropic has no key yet.");
  await sheet(page).getByRole("button", { name: "Add a key" }).click();
  await expect(sheet(page)).toBeHidden();
  await expect(page.locator(".place")).toHaveAccessibleName("Set-up");
});

test("thinking for new chats: a level writes both keys at once; a script's click saves nothing", async ({ page }) => {
  const mock = await open(page, "Models");
  const levels = row(page, "thinking").getByRole("radiogroup", { name: "Thinking for new chats" });
  await expect(levels.getByRole("radio")).toHaveText(["Automatic", "Off", "Low", "Medium", "High"]);
  await levels.getByRole("radio", { name: "Medium" }).evaluate((b) => (b as HTMLButtonElement).click());
  await expect(row(page, "thinking").getByRole("status")).toContainText("only a click or a key of yours");
  expect(mock.settingsHost!.writes).toEqual([]);
  await levels.getByRole("radio", { name: "Medium" }).click();
  await expect(row(page, "thinking").getByRole("status")).toContainText("Saved. New chats use it.");
  await expect(levels.getByRole("radio", { name: "Medium" })).toHaveAttribute("aria-checked", "true");
  expect(mock.settingsHost!.writes.map((w) => [w.key, w.value])).toEqual([
    ["models.nvidia/nemotron-3-ultra.enable_thinking", true],
    ["models.nvidia/nemotron-3-ultra.reasoning_budget", 4096],
  ]);
});

test("providers: the key's source in words, a provider's sheet with the variable only under Details", async ({ page }) => {
  await open(page, "Providers and keys");
  const table = page.getByRole("table", { name: "Providers" });
  await expect(table).toContainText("This computer already provides a key for NVIDIA.");
  await expect(table).toContainText("Saved here on 21 Dec.");
  await expect(table).not.toContainText("NVIDIA_API_KEY");
  await table.getByRole("button", { name: "NVIDIA", exact: true }).click();
  await expect(page.getByRole("heading", { name: "NVIDIA", level: 3 })).toBeFocused();
  await expect(page.locator(".st-provsheet")).toContainText("so its address is not changed from this page");
  await expect(page.locator(".st-provsheet")).not.toContainText("NVIDIA_API_KEY");
  await page.locator(".st-provsheet .srow").first().getByRole("button", { name: "Details" }).click();
  await expect(page.locator(".st-provsheet dl")).toContainText("NVIDIA_API_KEY");
  await page.getByRole("button", { name: "‹ Providers and keys" }).click();
  await expect(table).toBeVisible();
});

for (const scheme of ["light", "dark"] as const) {
  test(`axe: Models with the sheet open, and Providers, in the ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, "Models");
    await row(page, "model").getByRole("button", { name: /nemotron-3-ultra/ }).click();
    await expect(sheet(page)).toContainText("Asked integrate.api.nvidia.com");
    const withSheet = await new AxeBuilder({ page }).analyze();
    expect(withSheet.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
    await page.keyboard.press("Escape");
    await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Providers and keys", exact: true }).click();
    await expect(page.getByRole("table", { name: "Providers" })).toBeVisible();
    const providers = await new AxeBuilder({ page }).analyze();
    expect(providers.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
  });
}
