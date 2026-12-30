// UID-W6: the knowledge explorer against the mock wire (UI-DESIGN-2 §9; the store of e2e/knowledge-fixtures.ts
// answers `/knowledge`, open, more, show, find, path, reject). The five concepts; a package opened in place with its
// neighbours named and the rest faint; landing on a search hit in its place; the keys of §9.5 on the canvas and the
// outline's tree pattern; open lines; Path…; Reject with Undo (a script's click does nothing; the store is told after
// the 6 s window); the provenance filters on the map and the outline; narrow list-first with Filter; hostile labels and
// lines as text; the engine's error in words; axe clean in both themes.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { HOSTILE_LINE, K } from "./knowledge-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";

async function open(page: Page, options: MockWireOptions = { knowledge: true }) {
  const mock = await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await page.getByRole("combobox", { name: "Message" }).fill("/knowledge");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main", { name: "Knowledge" })).toBeVisible();
  return mock;
}

const canvas = (page: Page) => page.getByRole("application", { name: /^Knowledge map/ });
const node = (page: Page, key: string) => page.locator(`.kg-svg [data-key="${key}"]`);
const crumbs = (page: Page) => page.getByRole("navigation", { name: "Where you are" });
const inspector = (page: Page) => page.getByRole("complementary", { name: "Selected" });
const outline = (page: Page) => page.getByRole("tree", { name: "Outline of the map" });
const item = (page: Page, key: string) => outline(page).locator(`[role="treeitem"][data-key="${key}"]`);
/** The provenance filters: on the canvas, or behind the Filter button when the canvas is small (and on narrow). */
async function filters(page: Page) {
  const button = page.getByRole("button", { name: /^Filter/ });
  if ((await button.isVisible()) && (await button.getAttribute("aria-expanded")) !== "true") await button.click();
  return page.getByRole("group", { name: "Show what came from" });
}

/** Clicks a node once it stops moving (nodes and the camera ease for 260-300 ms). */
async function click(page: Page, key: string) {
  const hit = node(page, key).locator(".hit");
  const seen: string[] = [];
  await expect
    .poll(async () => {
      const b = await hit.boundingBox();
      seen.push(b ? `${Math.round(b.x)},${Math.round(b.y)}` : "");
      const last = seen.slice(-4);
      return last.length === 4 && last[0] !== "" && last.every((x) => x === last[0]);
    }, { intervals: [120] })
    .toBe(true);
  await hit.click({ force: true });
}

test("the map: five concepts with their sizes and the links between them; the outline beside", async ({ page }) => {
  await open(page);
  await expect(page.locator(".kg-svg [data-key]")).toHaveCount(5);
  await expect(page.locator(".kg-status")).toHaveText("5 drawn of 18,800 in the store");
  await expect(page.locator(".kg-labels")).toContainText("3 · touched");
  for (const name of ["Code", "Documents", "Conversations", "History", "Fixtures and examples"]) {
    await expect(outline(page).getByRole("treeitem", { name: new RegExp(`^${name}`) }).first()).toBeVisible();
  }
  await expect(inspector(page)).toContainText("18,800 things and 89,757 connections");
  await expect(crumbs(page)).toHaveText("Map");
});

test("a package opens in place: its parts, its neighbours named, the rest faint; Back and the breadcrumb", async ({ page }) => {
  await open(page);
  await click(page, "concept:code");
  await expect(crumbs(page)).toHaveText(/Map›Code$/);
  await click(page, K.core);
  await expect(crumbs(page)).toHaveText(/Map›Code›hae-core$/);
  await expect(node(page, K.src)).toBeVisible();
  await expect(node(page, K.tui)).toHaveClass(/neighbour/);
  await expect(node(page, K.evil)).toHaveClass(/faint/);
  await expect(inspector(page)).toContainText("3 modules, 2 dependencies");
  await expect(inspector(page).getByRole("region", { name: "Used by 2" })).toContainText("hae-tui");
  await page.getByRole("button", { name: "Back (Alt+Left)" }).click();
  await expect(crumbs(page)).toHaveText(/Map›Code$/);
  await page.getByRole("button", { name: "Forward (Alt+Right)" }).click();
  await expect(crumbs(page)).toHaveText(/Map›Code›hae-core$/);
  // a click on the open package closes it, the selection stays
  await click(page, K.core);
  await expect(node(page, K.src)).toHaveCount(0);
  await expect(crumbs(page)).toHaveText(/hae-core$/);
});

test("keys on the canvas: Enter, arrows, Esc; Alt+Left; slash finds; the live region says what was selected", async ({ page }) => {
  await open(page);
  await canvas(page).focus();
  await page.keyboard.press("Enter");
  await expect(crumbs(page)).toHaveText(/Map›Code$/);
  await page.keyboard.press("ArrowDown");
  await expect(crumbs(page)).toHaveText(/Code›hae-core$/);
  await expect(page.locator("#kg-live")).toHaveText("hae-core, Package, 4 inside");
  await page.keyboard.press("ArrowRight");
  await expect(crumbs(page)).toHaveText(/Code›hae-tui$/);
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Enter");
  await expect(node(page, K.src)).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await expect(crumbs(page)).toHaveText(/hae-core›src$/);
  await page.keyboard.press("ArrowUp");
  await expect(crumbs(page)).toHaveText(/Code›hae-core$/);
  await page.keyboard.press("Escape");
  await expect(node(page, K.src)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(crumbs(page)).toHaveText(/Map›Code$/);
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(crumbs(page)).toHaveText(/hae-core$/);
  await page.keyboard.press("/");
  await expect(page.getByRole("combobox", { name: "Find in the map" })).toBeFocused();
});

test("the outline is a tree: arrows move, Right opens and loads, Enter selects on the canvas too", async ({ page }) => {
  await open(page);
  await item(page, "concept:code").focus();
  await page.keyboard.press("ArrowDown");
  await expect(item(page, K.core)).toBeFocused();
  await expect(item(page, K.core)).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("ArrowRight");
  await expect(item(page, K.core)).toHaveAttribute("aria-expanded", "true");
  await expect(item(page, K.src)).toHaveAttribute("aria-level", "3");
  await page.keyboard.press("ArrowDown");
  await expect(item(page, K.src)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(crumbs(page)).toHaveText(/hae-core›src$/);
  await expect(item(page, K.src)).toHaveAttribute("aria-selected", "true");
  await expect(node(page, K.perm)).toBeVisible();
  await page.keyboard.press("ArrowLeft");
  await expect(item(page, K.src)).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("ArrowLeft");
  await expect(item(page, K.core)).toBeFocused();
  await page.keyboard.press("Home");
  await expect(item(page, "concept:code")).toBeFocused();
});

test("search lands on the thing in its place; O opens its lines over the canvas; Esc closes them", async ({ page }) => {
  await open(page);
  const find = page.getByRole("combobox", { name: "Find in the map" });
  await find.fill("mode rules");
  const results = page.getByRole("listbox", { name: "Results" });
  await expect(results.getByRole("option").first()).toContainText("mode_rules");
  await expect(results.getByRole("option").first()).toContainText("crates/hae-core/src/permission.rs:323–357");
  await find.press("Enter");
  await expect(crumbs(page)).toHaveText("Map›Code›hae-core›src›permission.rs›mode_rules");
  await expect(canvas(page)).toBeFocused();
  await expect(item(page, K.modeRules)).toHaveAttribute("aria-selected", "true");
  await expect(node(page, K.perm)).toHaveClass(/open/);
  // the ring: 32 drawn, the rest behind one "+N more"
  await expect(page.locator(`.kg-svg [data-key^="sym:crates/hae-core/src/permission.rs::"]`)).toHaveCount(32);
  await expect(node(page, `more:${K.perm}`)).toBeVisible();
  await page.keyboard.press("o");
  const lines = page.getByRole("dialog", { name: /^Source lines, crates\/hae-core\/src\/permission\.rs:323–357/ });
  await expect(lines).toContainText("pub fn mode_rules");
  await expect(lines.getByRole("button", { name: /Close/ })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(lines).toHaveCount(0);
  await expect(canvas(page)).toBeFocused();
  await expect(crumbs(page)).toHaveText(/mode_rules$/);
});

test("Path…: P, then the second thing: the path reads top to bottom with each relation; Esc leaves it", async ({ page }) => {
  await open(page);
  const find = page.getByRole("combobox", { name: "Find in the map" });
  await find.fill("CallGate");
  await find.press("Enter");
  await expect(crumbs(page)).toHaveText(/CallGate::ask$/);
  await page.keyboard.press("p");
  await expect(page.getByRole("combobox", { name: "Path from CallGate::ask to…" })).toBeFocused();
  await page.keyboard.type("every mode");
  await expect(page.getByRole("listbox", { name: "Results" })).toContainText("Ask for knowledge files");
  await page.keyboard.press("Enter");
  await expect(crumbs(page)).toHaveText("Map›Path");
  await expect(inspector(page)).toContainText("CallGate::ask → Ask for knowledge files in every mode");
  await expect(inspector(page).locator(".via")).toHaveText(["calls", "talked about in"]);
  await expect(page.locator(".kg-svg [data-key]")).toHaveCount(3);
  await page.keyboard.press("Escape");
  await expect(crumbs(page)).not.toHaveText(/Path/);
});

test("Reject: a script's click does nothing; a person's click hides it with Undo; the store is told after 6 s", async ({ page }) => {
  const mock = await open(page);
  await outline(page).getByRole("treeitem", { name: /^Conversations/ }).locator(".tw").click();
  await item(page, K.topic).locator(".orow").click();
  await expect(crumbs(page)).toHaveText(/Permission modes$/);
  await item(page, K.decision).locator(".orow").click();
  await expect(inspector(page)).toContainText("Proposed by the model");
  await expect(inspector(page)).toContainText("not an instruction to it");
  const reject = inspector(page).getByRole("button", { name: "Reject", exact: true });
  await reject.evaluate((b) => (b as HTMLButtonElement).click());
  await page.waitForTimeout(200);
  await expect(page.locator(".kg-undo")).toHaveCount(0);
  await reject.click();
  const undo = page.getByRole("status").filter({ hasText: "Rejected “Ask for knowledge files in every mode”" });
  await expect(undo).toBeVisible();
  await expect(undo.getByRole("button", { name: "Undo" })).toBeFocused();
  await expect(item(page, K.decision)).toHaveCount(0);
  await undo.getByRole("button", { name: "Undo" }).click();
  await expect(crumbs(page)).toHaveText(/Ask for knowledge files in every mode$/);
  expect(mock.knowledge.rejected.size).toBe(0);
  await inspector(page).getByRole("button", { name: "Reject", exact: true }).click();
  await expect(page.locator(".kg-undo")).toBeVisible();
  await page.waitForTimeout(6500);
  await expect(page.locator(".kg-undo")).toHaveCount(0);
  expect([...mock.knowledge.rejected]).toEqual([K.decision]);
  await page.getByRole("combobox", { name: "Find in the map" }).fill("every mode");
  await expect(page.getByRole("listbox", { name: "Results" })).toContainText("Nothing in the map matches");
});

test("provenance filters fade on the map and leave the outline; Only from sessions", async ({ page }) => {
  await open(page);
  await outline(page).getByRole("treeitem", { name: /^Conversations/ }).locator(".tw").click();
  await expect(item(page, K.topic)).toBeVisible();
  await click(page, "conv:.");
  await expect(node(page, K.topic)).not.toHaveClass(/\boff\b/);
  await (await filters(page)).getByRole("button", { name: "The model" }).click();
  await expect(node(page, K.topic)).toHaveClass(/\boff\b/);
  await expect(item(page, K.topic)).toHaveCount(0);
  await expect(item(page, K.ses)).toBeVisible();
  await (await filters(page)).getByRole("button", { name: "The model" }).click();
  await (await filters(page)).getByRole("button", { name: "Only from sessions" }).click();
  await expect(item(page, "concept:code")).toBeVisible();
  await expect(item(page, K.core)).toHaveCount(0);
  await expect(item(page, K.topic)).toBeVisible();
});

test("narrow: list first; Filter opens the filters and they filter the outline; the map one tap away", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page);
  await expect(outline(page)).toBeVisible();
  await expect(canvas(page)).toBeHidden();
  await outline(page).getByRole("treeitem", { name: /^Conversations/ }).locator(".tw").click();
  await expect(item(page, K.topic)).toBeVisible();
  const filter = page.getByRole("button", { name: "Filter", exact: true });
  await filter.click();
  await expect(filter).toHaveAttribute("aria-expanded", "true");
  await page.locator("#kg-fsheet").getByRole("button", { name: "The model" }).click();
  await expect(page.getByRole("button", { name: "Filter · 1" })).toBeVisible();
  await expect(item(page, K.topic)).toHaveCount(0);
  await page.getByRole("button", { name: "Show the map" }).click();
  await expect(canvas(page)).toBeVisible();
  await expect(outline(page)).toBeHidden();
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(390);
});

test("labels, texts and cited lines are text: no markup, no link", async ({ page }) => {
  await open(page);
  await expect(outline(page)).toContainText("evil <script>x</script> \\u{202e}gnp.exe");
  const find = page.getByRole("combobox", { name: "Find in the map" });
  await find.fill("trap");
  await find.press("Enter");
  await expect(inspector(page)).toContainText(HOSTILE_LINE);
  await inspector(page).getByRole("button", { name: /Open lines/ }).click();
  await expect(page.getByRole("dialog", { name: /^Source lines/ })).toContainText(HOSTILE_LINE);
  await expect(page.locator(".kg script, .kg img, .kg a, .kg iframe")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await click(page, "concept:code");
  await click(page, K.evil);
  await expect(inspector(page)).toContainText("<img src=x onerror=alert(1)>");
  await expect(page.locator(".kg script, .kg img, .kg a")).toHaveCount(0);
});

test("Ask about it returns to the chat with a reference to the node in the composer", async ({ page }) => {
  await open(page);
  await click(page, "concept:code");
  await click(page, K.core);
  await inspector(page).getByRole("button", { name: "Ask about it" }).click();
  await expect(page.getByRole("main", { name: "Knowledge" })).toHaveCount(0);
  const box = page.getByRole("combobox", { name: "Message" });
  await expect(box).toHaveValue(new RegExp(`\\[${K.core}\\]: $`));
  await expect(box).toBeFocused();
});

test("an engine error is shown in words", async ({ page }) => {
  await open(page, { knowledge: { error: "the knowledge core is off (the web page turns it on: Settings › Knowledge and chats)" } });
  await expect(page.getByRole("alert")).toContainText("the knowledge core is off");
  await expect(page.getByRole("main", { name: "Knowledge" })).toContainText("No knowledge map for this project yet.");
});

test("what a session adds shows under From your sessions", async ({ page }) => {
  const mock = await open(page);
  mock.emit("s1", {
    type: "knowledge_updated",
    nodes: 18801,
    edges: 89760,
    model_nodes: 4,
    building: false,
    rejected_items: 0,
    added: [{ key: "fact:ses_1:2:readme", kind: "fact", label: "The README names the crate", origin: "model", session: "ses_1" }],
  });
  await expect(inspector(page).getByRole("region", { name: "From your sessions" })).toContainText("The README names the crate");
});

for (const scheme of ["dark", "light"] as const) {
  test(`axe: no violation on the map, a package, a file and its lines, ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);
    const scan = async () =>
      (await new AxeBuilder({ page }).include(".place").analyze()).violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
    expect(await scan()).toEqual([]);
    await click(page, "concept:code");
    await click(page, K.core);
    await expect(node(page, K.src)).toBeVisible();
    expect(await scan()).toEqual([]);
    const find = page.getByRole("combobox", { name: "Find in the map" });
    await find.fill("permission");
    await expect(page.getByRole("listbox", { name: "Results" })).toBeVisible();
    expect(await scan()).toEqual([]);
    await find.press("Enter");
    await expect(crumbs(page)).toHaveText(/permission\.rs$/);
    await inspector(page).getByRole("button", { name: /Open file/ }).click();
    await expect(page.getByRole("dialog", { name: /^Source lines/ })).toBeVisible();
    expect(await scan()).toEqual([]);
  });
}

test("no name on the map lies under the key hints, the legend or the zoom (T137-003)", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page);
  await item(page, "pkg:crates/hae-core").locator("> .orow").click();
  await expect(node(page, "mod:crates/hae-core/src")).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const rect = (e: Element) => e.getBoundingClientRect();
        const covers = [...document.querySelectorAll(".kg-status, .kg-keys, .kg-mini, .kg-overlay > *")].map(rect).filter((b) => b.width);
        const names = [...document.querySelectorAll(".kg-labels text")].filter((t) => getComputedStyle(t).visibility === "visible" && getComputedStyle(t).display !== "none" && rect(t).width);
        return names.filter((t) => covers.some((c) => rect(t).left < c.right && c.left < rect(t).right && rect(t).top < c.bottom && c.top < rect(t).bottom)).map((t) => t.textContent);
      }),
    )
    .toEqual([]);
});
