// UI7d: the Capabilities pages against the mock wire (which applies the host's trust gates of WIRE §4.2): the trust
// list, detail and decision by pointer and by keyboard, every refusal in plain words, a script's click that does
// nothing; MCP, Skills and Memory.
import { expect, test, type Page } from "@playwright/test";
import type { TrustRefusal } from "../src/gen";
import { capabilities } from "./ask-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";

async function open(page: Page, options: MockWireOptions = capabilities) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  return mock;
}

const capabilitiesPage = (page: Page) => page.locator(".place");
/** A place opened the way a person does it from the chat: the bare command (`/trust` → Review, `/mcp` → Settings ›
 * Connections …). The 0.2 rail and its Capabilities tabs are gone (UI-DESIGN-2 §5). */
async function place(page: Page, command: string) {
  await page.getByRole("combobox", { name: "Message" }).fill(command);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.locator(".place")).toBeVisible();
}

const detail = (page: Page) => page.locator("article.detail");
const queue = (page: Page) => page.getByRole("list", { name: "Waiting to run" });

async function openTrustItem(page: Page, name: RegExp) {
  await place(page, "/trust");
  await expect(capabilitiesPage(page)).toHaveAccessibleName("Review");
  await queue(page).getByRole("button", { name }).click();
  await expect(detail(page)).toBeVisible();
}

test("trust: the detail shows every field as text, starts on Don’t run it, and approves only after the wait", async ({ page }) => {
  await open(page);
  await openTrustItem(page, /^docs/);
  await expect(detail(page).getByRole("button", { name: "Don't run it" })).toBeFocused();
  await expect(detail(page)).toContainText("npx -y @acme/docs-mcp@latest");
  // T44-003, owner's decision 2026-12-19 (was: names only, no literal value): every value, the environment's as {env:NAME}.
  await expect(detail(page)).toContainText("DOCS_TOKEN={env:DOCS_TOKEN}");
  await expect(detail(page)).toContainText("SECRET_LITERAL=s3cr3t-value-never-shown");
  await expect(detail(page)).toContainText("Changes without asking. Not bound to its code");
  const remember = detail(page).getByRole("button", { name: "Approve and remember" });
  await expect(remember).toBeEnabled({ timeout: 3000 });
  // a script's click is never a decision
  await remember.evaluate((b) => (b as HTMLButtonElement).click());
  await page.waitForTimeout(400);
  await expect(queue(page).getByRole("button", { name: /^docs/ })).toContainText("Not run yet");
  await remember.click();
  const list = queue(page);
  await expect(list.getByRole("button", { name: /^docs/ })).toContainText("Approved");
  await expect(detail(page)).toHaveCount(0);
  // rule 11: the next pending row has the focus
  await expect(list.getByRole("button", { name: /^fmt/ })).toBeFocused();
});

test("trust: by keyboard, Enter acts only once focus arrived by Tab and waited", async ({ page }) => {
  await open(page);
  await openTrustItem(page, /^docs/);
  const session = detail(page).getByRole("button", { name: "Run in this session" });
  await expect(session).toBeEnabled({ timeout: 3000 });
  await page.keyboard.press("Tab");
  await expect(session).toBeFocused();
  await page.keyboard.press("Enter"); // too soon after arriving: ignored
  await page.waitForTimeout(150);
  await expect(detail(page)).toBeVisible();
  await page.waitForTimeout(300);
  await page.keyboard.press("Enter");
  await expect(queue(page).getByRole("button", { name: /^docs/ })).toContainText("This session");
});

test("trust: project text is escaped, an approved item offers Keep, Stop trusting it and Don't run it in this session", async ({ page }) => {
  await open(page);
  await openTrustItem(page, /^fmt/);
  await expect(detail(page)).toContainText("fmt\\u{202e}");
  await expect(detail(page)).toContainText("sh fmt.sh <script>");
  await expect(detail(page).locator("script")).toHaveCount(0);
  await queue(page).getByRole("button", { name: /^github/ }).click();
  await expect(detail(page).getByRole("button", { name: "Keep" })).toBeFocused();
  await expect(detail(page).getByRole("button", { name: "Stop trusting it" })).toBeVisible();
  await detail(page).getByRole("button", { name: "Don't run it in this session" }).click();
  await expect(queue(page).getByRole("button", { name: /^github/ })).toContainText("Won't run");
});

const WORDS: Record<TrustRefusal, string> = {
  not_paired: "This browser is not paired",
  no_trust_capability: "This connection cannot decide trust",
  trust_list_required: "The trust list was not loaded in this window",
  too_soon: "That was too soon after the list loaded",
  stale_hash: "This item changed while you were looking",
};

for (const [reason, words] of Object.entries(WORDS)) {
  test(`trust: the host's refusal ${reason} is shown in words and the item stays pending`, async ({ page }) => {
    await open(page, { ...capabilities, trustRefusal: reason as TrustRefusal });
    await openTrustItem(page, /^docs/);
    const remember = detail(page).getByRole("button", { name: "Approve and remember" });
    await expect(remember).toBeEnabled({ timeout: 3000 });
    await remember.click();
    await expect(detail(page).getByRole("alert")).toContainText(words);
    await expect(queue(page).getByRole("button", { name: /^docs/ })).toContainText("Not run yet");
  });
}

test("/trust in the composer opens Review; Esc goes back", async ({ page }) => {
  await open(page);
  await page.getByRole("combobox", { name: "Message" }).fill("/trust");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(capabilitiesPage(page)).toHaveAccessibleName("Review");
  await page.keyboard.press("Escape");
  await expect(capabilitiesPage(page)).toHaveCount(0);
});

test("MCP: status, cause and stderr as text, the sign-in in words with no command (ST6m, W15), the project switch off and on", async ({ page }) => {
  await open(page);
  await place(page, "/mcp");
  const servers = page.getByRole("list", { name: "MCP servers" });
  await expect(servers).toContainText("Connected · 12 tools");
  await expect(servers).toContainText("The server exited");
  await expect(servers).toContainText("Error: <b>boom</b>");
  await expect(servers.locator("b", { hasText: "boom" })).toHaveCount(0);
  await expect(servers.locator("li", { hasText: "linear" })).toContainText("It asks you to sign in.");
  await expect(servers).not.toContainText("hae mcp");
  const github = servers.locator("li", { hasText: "github" });
  const use = github.getByRole("switch", { name: "Use github in this project" });
  await expect(use).toHaveAttribute("aria-checked", "true");
  // a script's click is never a decision
  await use.evaluate((b) => (b as HTMLButtonElement).click());
  await page.waitForTimeout(300);
  await expect(github).toContainText("Connected");
  await use.click();
  await expect(github).toContainText("Not used in this project");
  await expect(use).toHaveAttribute("aria-checked", "false");
  await use.click();
  await expect(github).toContainText("Connected");
  await servers.locator("li", { hasText: "docs" }).getByRole("button", { name: "Review" }).click();
  await expect(capabilitiesPage(page)).toHaveAccessibleName("Review");
  await expect(detail(page)).toContainText("npx -y @acme/docs-mcp@latest");
  // the page's own command replies stay out of the transcript (still mounted behind the place)
  await expect(page.locator('main[aria-label="Transcript"]')).not.toContainText("mcp servers");
});

test("Skills: readiness in Settings; an installed skill waits in Review with the scanner's findings as text", async ({ page }) => {
  await open(page);
  await place(page, "/skills");
  await expect(page.getByRole("list", { name: "Skills", exact: true })).toContainText("deploy <b>it</b>");
  await expect(page.getByRole("list", { name: "Skills", exact: true })).toContainText("needs: bash");
  // SK5: the reload control; the list shows what the engine loaded since.
  await page.getByRole("button", { name: "Reload skills" }).click();
  await expect(page.getByRole("status").filter({ hasText: "skills reloaded" })).toContainText("added: fresh");
  await expect(page.getByRole("list", { name: "Skills", exact: true })).toContainText("fresh");
  const installed = page.getByRole("list", { name: "Installed skills" });
  await installed.getByRole("button", { name: "Review" }).first().click();
  await expect(capabilitiesPage(page)).toHaveAccessibleName("Review");
  const findings = detail(page).getByLabel("Scanner findings");
  await expect(findings).toContainText("run.sh:3 curl | sh <u>pipe</u>");
  await expect(detail(page).locator("u, b")).toHaveCount(0);
});

test("Memory: pending writes wait in Review and are saved or dropped by plain buttons", async ({ page }) => {
  await open(page);
  await place(page, "/memory");
  await expect(capabilitiesPage(page)).toContainText("AGENTS.md");
  const files = page.locator('[data-row="instruction-files"]');
  await expect(files).toContainText("2 memory writes wait for your approval.");
  await files.getByRole("button", { name: "Review" }).click();
  await expect(capabilitiesPage(page)).toHaveAccessibleName("Review");
  await page.getByRole("list", { name: "Memory writes" }).getByRole("button").click();
  const pending = page.getByRole("list", { name: "Pending memory writes" });
  await expect(pending).toContainText("The user prefers cargo nextest <script>x</script>");
  await pending.locator("li", { hasText: "cargo nextest" }).getByRole("button", { name: "Save it", exact: true }).click();
  await expect(capabilitiesPage(page)).toContainText("saved #1");
  await expect(pending.locator("li")).toHaveCount(1);
  await pending.getByRole("button", { name: "Don't save it" }).click();
  await expect(page.getByRole("list", { name: "Memory writes" })).toHaveCount(0);
});
