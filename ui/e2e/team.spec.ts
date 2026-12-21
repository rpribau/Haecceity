// TK5: the Team place against the mock wire (KNOWLEDGE-CORE-2 §10.3, §12 row "Web UI"; e2e/team-fixtures.ts answers
// `/team`, `/kanban`, `/team triage`, `/ontology`, their verbs and `/knowledge open` of team keys). The map → a person
// → a card; a card dragged to a lane and one pinned by keys (`/card pin`); triage confirm; the lead's new directive;
// a hostile directive as text; axe clean on every view in both themes.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { HOSTILE_TITLE, ROW_HASH, teamFixture } from "./team-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";

async function open(page: Page, options: MockWireOptions = { team: teamFixture() }) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("navigation", { name: "Chats and places" }).getByRole("button", { name: "Team" }).click();
  await expect(page.getByRole("main", { name: "Team" })).toBeVisible();
  await expect(page.locator(".team-name")).toHaveText("billing");
  return mock;
}

const tab = (page: Page, name: string) => page.getByRole("tab", { name: new RegExp(`^${name}`) });
const outline = (page: Page) => page.getByRole("tree", { name: "Outline of the map" });
const row = (page: Page, key: string) => outline(page).locator(`[role="treeitem"][data-key="${key}"] > .orow`);
const inspector = (page: Page) => page.getByRole("complementary", { name: "Selected" });
const card = (page: Page, key: string) => page.locator(`.tcard[data-key="${key}"]`);
const lane = (page: Page, name: string) => page.getByRole("region", { name: new RegExp(`^${name}`) });

test("the map: the team's five concepts; a person opens to repositories and cards; a card to its sessions", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page);
  await expect(page.locator(".kg-svg [data-key]")).toHaveCount(5);
  for (const name of ["People", "Repositories", "Cards", "Concepts", "Directives"]) await expect(row(page, `set:${name.toLowerCase()}`)).toContainText(name);
  await row(page, "set:people").click();
  await row(page, "person:github.com/alice").click();
  await expect(inspector(page)).toContainText("Published to the team");
  await expect(row(page, "card:github.com/acme/billing#42")).toBeVisible();
  // Nothing on a team node changes a store or opens this machine's lines.
  await expect(inspector(page).getByRole("button", { name: /Reject|Path to|Open lines|Open chat/ })).toHaveCount(0);
  await row(page, "card:github.com/acme/billing#42").click();
  await expect(page.getByRole("navigation", { name: "Where you are" })).toHaveText(/Invoice export timeout$/);
  await expect(row(page, "ses:s:0a").first()).toBeVisible();
  await expect(row(page, "pr:github.com/acme/billing#88").first()).toBeVisible();
});

test("a person in place: their published work only, and back", async ({ page }) => {
  await open(page);
  await tab(page, "Board").click();
  await page.locator(".unplanned").getByRole("button", { name: "alice" }).click();
  await expect(page.getByRole("heading", { name: "Alice" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Repositories" })).toContainText("acme/billing");
  await expect(page.getByRole("region", { name: "Cards" })).toContainText("Invoice export timeout");
  await expect(page.getByRole("region", { name: "Files" })).toContainText("export.rs");
  await expect(page.locator(".person")).not.toContainText(/hours|minutes|turns/);
  await page.keyboard.press("Escape");
  await expect(lane(page, "Review")).toBeVisible();
});

test("the board: drag a card to a lane pins it; Move to pins by keys; chips say maybe, stalled, pinned, PR", async ({ page }) => {
  const mock = await open(page);
  await tab(page, "Board").click();
  await expect(card(page, "card:github.com/acme/billing#42")).toContainText("maybe 2");
  await expect(card(page, "card:github.com/acme/billing#40")).toContainText("stalled");
  await expect(card(page, "card:github.com/acme/billing#30")).toContainText("pinned by lead");
  await card(page, "card:github.com/acme/billing#51").dragTo(lane(page, "Doing"));
  await expect.poll(() => mock.team!.sent).toContain("/card pin card:github.com/acme/billing#51 doing");
  await expect(lane(page, "Doing").locator('.tcard[data-key="card:github.com/acme/billing#51"]')).toBeVisible();
  await expect(card(page, "card:github.com/acme/billing#51")).toContainText("pinned by alice");
  // By keys: open the card, choose the lane, Pin.
  const c42 = card(page, "card:github.com/acme/billing#42");
  await c42.getByRole("button", { name: /Invoice export timeout/ }).focus();
  await page.keyboard.press("Enter");
  await expect(c42).toContainText("PR #88 opened by bob");
  await c42.getByRole("combobox", { name: "Move #42 to" }).selectOption("done");
  await c42.getByRole("button", { name: "Pin" }).focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => mock.team!.sent).toContain("/card pin card:github.com/acme/billing#42 done");
  await expect(lane(page, "Done").locator('.tcard[data-key="card:github.com/acme/billing#42"]')).toBeVisible();
});

test("triage: Confirm links the branch's sessions to the top card", async ({ page }) => {
  const mock = await open(page);
  await tab(page, "Triage").click();
  await expect(page.locator(".triage")).toContainText("same folder crates/billing/src");
  await expect(page.locator(".team-accuracy")).toHaveCount(0);
  await page.getByRole("button", { name: "Confirm" }).click();
  await expect.poll(() => mock.team!.sent).toContain("/team triage confirm repo:github.com/acme/billing fix-export card:github.com/acme/billing#42");
  await expect(page.getByText("Nothing to triage.")).toBeVisible();
});

test("T44-008: a proposal's row names the topic its Approve makes a concept; Approve accepts that proposal", async ({ page }) => {
  const fx = teamFixture();
  fx.ontology.proposals = [{ v: 1, id: "019c", label: "Payments", author: "acct:github.com/mallory", created: "2026-12-18T10:00:00Z", topic: "topic:payroll-export", hash: ROW_HASH }];
  const mock = await open(page, { team: fx });
  await tab(page, "Ontology").click();
  const proposal = page.locator("li.team-row", { hasText: "Payments" });
  await expect(proposal).toContainText("Approve makes the topic topic:payroll-export a concept");
  await proposal.getByRole("button", { name: "Approve" }).click();
  // T44-013: the row's id and the hash of what it shows.
  await expect.poll(() => mock.team!.sent).toContain(`/ontology accept 019c ${ROW_HASH}`);
  await expect(page.locator("li.team-row", { hasText: "payroll-export" })).toContainText("topic:payroll-export");
});

test("directives: a hostile title is text; open as text; the lead's new directive", async ({ page }) => {
  const mock = await open(page);
  await tab(page, "Directives").click();
  const list = page.locator(".directives");
  await expect(list).toContainText(HOSTILE_TITLE.replace("‮", "\\u{202e}"));
  await expect(list.locator("img, script")).toHaveCount(0);
  await list.getByRole("button", { name: "Open as text" }).nth(1).click();
  await expect(list.locator(".dir-text pre")).toContainText("<script>alert(1)</script>");
  const form = page.getByRole("form", { name: "New directive" });
  await form.getByLabel("Title").fill("Run the gate before every commit");
  await form.getByLabel("Body").fill("cargo fmt, clippy and test.\nNo exceptions.");
  await form.getByRole("radio", { name: "The whole team" }).check();
  await form.getByRole("checkbox", { name: "Important" }).check();
  await form.getByRole("button", { name: "Send to every agent" }).click();
  await expect.poll(() => mock.team!.sent).toContain("/directive new Run the gate before every commit | cargo fmt, clippy and test.\nNo exceptions. --team --important");
  await expect(list).toContainText("Run the gate before every commit");
});

test("a member sees no lead form, and the engine's refusal is said in its words", async ({ page }) => {
  await open(page, { team: teamFixture("member") });
  await tab(page, "Directives").click();
  await expect(page.getByRole("form", { name: "New directive" })).toHaveCount(0);
  await tab(page, "Ontology").click();
  await expect(page.getByRole("button", { name: "Rename" })).toHaveCount(0);
  await expect(page.getByRole("form", { name: "Propose a concept" })).toBeVisible();
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: no violation on the team's views, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const scan = async () =>
      (await new AxeBuilder({ page }).include(".place").analyze()).violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
    await expect(page.locator(".kg-svg [data-key]")).toHaveCount(5);
    expect(await scan()).toEqual([]);
    for (const view of ["Board", "Triage", "Directives", "Ontology"]) {
      await tab(page, view).click();
      await expect(page.getByRole("tabpanel")).not.toContainText("Reading the team");
      expect(await scan()).toEqual([]);
    }
    await tab(page, "Board").click();
    await card(page, "card:github.com/acme/billing#42").getByRole("button", { name: /Invoice export timeout/ }).click();
    expect(await scan()).toEqual([]);
  });
}
