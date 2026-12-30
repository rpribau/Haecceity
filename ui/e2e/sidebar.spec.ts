// SB8 (SIDEBAR.md §8.1): the projects in the sidebar and Go to anything, by real keys and mouse against a pretend window
// and a pretend `hae serve`: the states of the approved mock (ui-mock-3/sidebar.html), at 1440, 1100, 860 and 390 px,
// light and dark, with axe, nothing wider than its box and no policy violation.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { PlacesHost, type PlaceFixture, type PlacesWindow } from "./places-host";
import { few, gone, harbour, ID, loose, notes, openApp, openWeb, tamarind, twelve, web, web2 } from "./sidebar-fixtures";

test.describe.configure({ mode: "parallel" });

const nav = (page: Page) => page.getByRole("navigation", { name: "Chats and places" });
const section = (page: Page, name: string) => nav(page).getByRole("region", { name, exact: true });
const heading = (page: Page, name: string) => section(page, name).getByRole("heading").getByRole("button");
const chat = (page: Page, title: string | RegExp) => nav(page).getByRole("link", { name: title });
const menu = (page: Page) => page.getByRole("menu");
const box = (page: Page) => page.getByRole("combobox", { name: "Message" });
const palette = (page: Page) => page.locator("dialog.palette");
const find = async (page: Page, text: string) => {
  await page.keyboard.press("ControlOrMeta+k");
  await expect(palette(page).getByRole("combobox")).toBeFocused();
  await page.keyboard.type(text);
};
const headings = (page: Page) => nav(page).locator(".sb-name > span:first-child").allTextContents();
const ready = (page: Page) => expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");

async function app(page: Page, fixtures: PlaceFixture[] = few(), search = ""): Promise<{ host: PlacesHost; win: PlacesWindow }> {
  await watch(page);
  const host = new PlacesHost(fixtures);
  const win = await openApp(page, host, search);
  await ready(page);
  await expect(page.locator(".sb-head")).toBeAttached();
  return { host, win };
}
const watch = (page: Page) =>
  page.addInitScript(() => {
    const w = window as unknown as { violations: string[] };
    w.violations = [];
    document.addEventListener("securitypolicyviolation", (e) => w.violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  });

test.describe("the approved states", () => {
  const states: [string, () => PlaceFixture[], ((page: Page, on: { host: PlacesHost; win: PlacesWindow }) => Promise<unknown>)?, string?][] = [
    ["start", few],
    ["first-start", () => [{ id: "-", sessions: [] }]],
    ["one-project", () => [{ id: "-", sessions: [] }, harbour()], (page) => section(page, "harbour-maps").hover().then(() => section(page, "harbour-maps").getByRole("button", { name: "New chat in harbour-maps" }).click())],
    ["many", twelve],
    ["more", twelve, (page) => nav(page).getByRole("button", { name: "195 more" }).click()],
    ["folded", () => twelve().map((f) => ({ ...f, folded: [ID.tamarind, ID.warehouse, ID.harbour, ID.web, ID.web2, ID.notes].includes(f.id) })), async (page, { host }) => {
      for (const [project, title, open] of [["tamarind", "Retry budget", ID.tamarind], ["harbour-maps", "Tide tables", ID.harbour], ["web, in work", "Dark colours", ID.web]] as const) {
        await heading(page, project).click();
        await chat(page, title).click();
        await expect(chat(page, title)).toHaveAttribute("aria-current", "page");
        await heading(page, project).click();
        if (open === ID.tamarind) host.say(open, "t2", "waiting");
        if (open === ID.harbour) host.say(open, "h1", "running");
      }
      await expect(heading(page, "tamarind")).toHaveAccessibleName(/waits for you/);
      await expect(heading(page, "harbour-maps")).toHaveAccessibleName(/running/);
    }],
    ["same-name", () => [loose(), web(), web2(), notes()]],
    ["gone", () => [loose(), tamarind(), gone(), notes()], undefined, `?session=${ID.gone}0`],
    ["project-menu", few, async (page) => {
      await section(page, "harbour-maps").hover();
      await nav(page).getByRole("button", { name: "More about harbour-maps" }).click();
    }],
    ["taken-off", few, async (page) => {
      await nav(page).getByRole("button", { name: "More about harbour-maps" }).focus();
      await page.keyboard.press("Enter");
      await menu(page).getByRole("menuitem", { name: "Take off the list" }).click();
      await expect(page.getByText("harbour-maps is off the list.")).toBeVisible();
    }],
    ["chat-menu", few, async (page) => {
      await chat(page, "Tide tables").hover();
      await nav(page).getByRole("button", { name: "More about “Tide tables for the winter”" }).click();
    }],
    ["rename", few, async (page) => {
      await chat(page, "Tide tables").focus();
      await page.keyboard.press("F2");
    }],
    ["chat-states", few, async (page, { host, win }) => {
      win.word({ elsewhere: ["h2"] });
      await chat(page, "Retry budget").click();
      for (const [id, st] of [["t1", "running"], ["t2", "waiting"], ["t3", "failed"]] as const) host.say(ID.tamarind, id, st);
      await expect(chat(page, /ceiling.*failed/)).toBeVisible();
      await expect(chat(page, /Labels.*open in your other window/)).toBeVisible();
    }],
    ["go-to", twelve, async (page) => {
      await find(page, "web");
    }],
    ["find", twelve, async (page) => {
      await section(page, "warehouse").getByRole("button", { name: "Find a chat of warehouse" }).click();
      await expect(palette(page).getByRole("combobox")).toBeFocused();
      await page.keyboard.type("invoice");
    }],
  ];
  for (const [name, fixtures, act, search] of states)
    test(name, async ({ page }) => {
      await page.setViewportSize({ width: 1100, height: 860 });
      const on = await app(page, fixtures(), search);
      await act?.(page, on);
      for (const width of [1440, 1100, 860, 390]) {
        await page.setViewportSize({ width, height: 860 });
        const over = palette(page);
        if (width <= 860 && !(await over.count()) && !(await page.locator(".sidebar.sheet-open").count())) await page.getByRole("button", { name: "Chats and places" }).click();
        for (const theme of ["dark", "light"]) {
          await page.evaluate((t) => document.documentElement.setAttribute("data-theme", t), theme);
          await page.evaluate(() => Promise.allSettled(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished)));
          const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
          expect(violations.map((v) => `${name} ${theme} ${width} ${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
          const wide = await page.evaluate(() =>
            [document.documentElement, ...document.querySelectorAll(".sidebar, .session-scroll, .sb-loose, .sb-title, .sb-head, .sb-menu, .palette-list")].filter((e) => e.scrollWidth > e.clientWidth).map((e) => e.className || e.tagName),
          );
          expect(wide).toEqual([]);
          await page.screenshot({ path: `test-results/sidebar-${name}-${theme}-${width}.png` });
        }
      }
      expect(await page.evaluate(() => (window as unknown as { violations: string[] }).violations)).toEqual([]);
    });
});

test("the three pluses: with no folder, and in a project; the box takes the focus", async ({ page }) => {
  const { host } = await app(page);
  await nav(page).getByRole("button", { name: "New chat in field-notes" }).click();
  await expect(box(page)).toBeFocused();
  await expect(nav(page).getByRole("button", { name: /^Knowledge/ })).toHaveText("Knowledgefield-notes");
  expect(host.lines.filter((l) => l.line.includes('"session/open"')).map((l) => l.place)).toEqual(["-", ID.notes]);
  await nav(page).getByRole("button", { name: "New chat", exact: true }).click();
  await expect(box(page)).toBeFocused();
  await expect(nav(page).getByRole("button", { name: "Knowledge" })).toBeDisabled();
  await expect(nav(page).getByRole("button", { name: "Team" })).toHaveAccessibleDescription("A project has this. Open a folder, or a chat of a project.");
  await nav(page).getByRole("button", { name: "New chat with no folder" }).click();
  await expect(box(page)).toBeFocused();
});

test("more_shows_twenty, and the lens finds in that project alone", async ({ page }) => {
  await app(page, twelve());
  const rows = section(page, "warehouse").getByRole("listitem");
  await expect(rows).toHaveCount(5);
  await nav(page).getByRole("button", { name: "195 more" }).click();
  await expect(rows).toHaveCount(25);
  await nav(page).getByRole("button", { name: "175 more" }).click();
  await expect(rows).toHaveCount(45);
  // Folding forgets it.
  await heading(page, "warehouse").click();
  await expect(rows).toHaveCount(0);
  await heading(page, "warehouse").click();
  await expect(rows).toHaveCount(5);
  await section(page, "warehouse").getByRole("button", { name: "Find a chat of warehouse" }).click();
  await expect(palette(page).getByRole("combobox")).toHaveAttribute("placeholder", "Find a chat of warehouse");
  await page.keyboard.type("tax 199");
  await expect(palette(page).getByRole("option")).toHaveCount(1);
  await page.keyboard.press("Enter");
  // the_open_chat_is_never_behind_more
  await expect(chat(page, "tax rules 199")).toHaveAttribute("aria-current", "page");
  await expect(rows).toHaveCount(6);
  await expect(nav(page).getByRole("button", { name: "194 more" })).toBeVisible();
});

test("the last of them: the focus stays in the list", async ({ page }) => {
  await app(page);
  // Seven chats: five, and "2 more". A project of six would show all of them.
  await nav(page).getByRole("button", { name: "2 more" }).first().focus();
  await page.keyboard.press("Enter");
  await expect(section(page, "tamarind").getByRole("listitem")).toHaveCount(7);
  await expect(chat(page, "Shorter log lines")).toBeFocused();
});

test("menus: arrows go round, Esc and Tab give the focus back, a press outside closes, up where there is no room", async ({ page }) => {
  await app(page, twelve());
  const more = nav(page).getByRole("button", { name: "More about tamarind" });
  await more.focus();
  await page.keyboard.press("Enter");
  const item = (name: string) => menu(page).getByRole("menuitem", { name });
  await expect(menu(page)).toContainText("~/code/tamarind");
  await expect(item("New chat here")).toBeFocused();
  await expect(item("Move up")).toHaveCount(0); // it is the first
  await page.keyboard.press("ArrowUp");
  await expect(item("Take off the list")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(item("New chat here")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(more).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await expect(menu(page)).toHaveCount(0);
  await expect(more).toBeFocused();
  await more.click();
  await page.locator(".transcript").click();
  await expect(menu(page)).toHaveCount(0);
  // A chat at the foot of the sidebar: the menu stands inside it.
  await page.setViewportSize({ width: 1100, height: 480 });
  await nav(page).getByRole("button", { name: "More about “Sort the invoices by month”" }).click();
  await expect(menu(page)).toBeInViewport({ ratio: 1 });
});

test("a project moves in the list, and its button keeps the focus", async ({ page }) => {
  await app(page);
  const more = nav(page).getByRole("button", { name: "More about tamarind" });
  for (const [word, order] of [["Move down", ["harbour-maps", "tamarind", "field-notes"]], ["Move down", ["harbour-maps", "field-notes", "tamarind"]], ["Move up", ["harbour-maps", "tamarind", "field-notes"]]] as const) {
    await more.focus();
    await page.keyboard.press("Enter");
    await menu(page).getByRole("menuitem", { name: word }).press("Enter");
    await expect.poll(() => headings(page)).toEqual([...order, "No folder"]);
    await expect(more).toBeFocused();
  }
});

test("off the list and back by Undo, with the chat that was open", async ({ page }) => {
  await app(page, few(), "?session=h1");
  await expect(chat(page, "Tide tables")).toHaveAttribute("aria-current", "page");
  await section(page, "harbour-maps").hover();
  await nav(page).getByRole("button", { name: "More about harbour-maps" }).click();
  await menu(page).getByRole("menuitem", { name: "Take off the list" }).click();
  await expect(page.getByText("harbour-maps is off the list. Its folder and its chats are kept.")).toBeVisible();
  expect(await headings(page)).toEqual(["tamarind", "field-notes", "No folder"]);
  await expect(nav(page).getByRole("button", { name: "Knowledge" })).toBeDisabled(); // a new chat with no folder
  await page.getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => headings(page)).toEqual(["tamarind", "harbour-maps", "field-notes", "No folder"]);
  await expect(chat(page, "Tide tables")).toHaveAttribute("aria-current", "page");
});

test("a project where a chat runs is not taken off", async ({ page }) => {
  const { host } = await app(page, few(), "?session=h1");
  host.say(ID.harbour, "h2", "running");
  await expect(chat(page, /Labels overlap.*running/)).toBeVisible();
  await section(page, "harbour-maps").hover();
  await nav(page).getByRole("button", { name: "More about harbour-maps" }).click();
  const off = menu(page).getByRole("menuitem", { name: "Take off the list" });
  await expect(off).toBeDisabled();
  await expect(off).toContainText("Stop its chats first");
});

test("a_folded_project_says_what_waits, and that the open chat is in it", async ({ page }) => {
  const { host } = await app(page, few(), "?session=h1");
  await heading(page, "harbour-maps").click();
  await expect(section(page, "harbour-maps").getByRole("listitem")).toHaveCount(0);
  await expect(heading(page, "harbour-maps")).toHaveAttribute("aria-current", "true");
  host.say(ID.harbour, "h2", "waiting");
  await expect(heading(page, "harbour-maps")).toHaveAccessibleName(/waits for you/);
  await heading(page, "No folder").click();
  await expect(section(page, "No folder").getByRole("listitem")).toHaveCount(0);
});

test("with twelve projects the chats with no folder stay in sight, at both ends of the list", async ({ page }) => {
  await app(page, twelve());
  await expect(chat(page, "Sort the invoices")).toBeInViewport({ ratio: 1 });
  await nav(page).locator(".session-scroll").evaluate((e) => (e.scrollTop = e.scrollHeight));
  await expect(chat(page, "Sort the invoices")).toBeInViewport({ ratio: 1 });
  await expect(section(page, "photos\\u{202e}gnp.exe").getByRole("link")).toBeInViewport();
});

test("Go to anything: a chat and a project of anywhere, and a gone one asks where it is", async ({ page }) => {
  const { win } = await app(page, twelve());
  await page.keyboard.press("ControlOrMeta+k");
  await expect(palette(page).getByRole("group", { name: "Projects" }).getByRole("option")).toHaveCount(4);
  await expect(palette(page).getByRole("option", { name: "New chat with no folder" })).toBeVisible();
  await expect(palette(page).getByRole("option", { name: "Open a folder… it becomes a project" })).toBeVisible();
  await page.keyboard.type("spring garden");
  await expect(palette(page).getByRole("option")).toHaveText(["Dates of the spring walksweb in garden-club"]);
  await page.keyboard.press("Enter");
  await expect(chat(page, "Dates of the spring walks")).toHaveAttribute("aria-current", "page");
  await find(page, "choir");
  await palette(page).getByRole("group", { name: "Projects" }).getByRole("option").click();
  await expect(box(page)).toBeFocused();
  await expect(nav(page).getByRole("button", { name: /^Knowledge/ })).toHaveText("Knowledgechoir-schedule");
  await find(page, "almanac");
  await palette(page).getByRole("group", { name: "Projects" }).getByRole("option").click();
  await expect.poll(() => win.verbs.includes(`pf${ID.gone}`)).toBe(true);
});

test("in the app the folder icon asks the window, and what comes back is a project with a new chat", async ({ page }) => {
  const { host, win } = await app(page);
  await nav(page).getByRole("button", { name: "Open a folder…" }).click();
  await expect.poll(() => win.verbs.filter((v) => v[0] === "p")).toEqual(["p"]);
  host.fixtures.splice(1, 0, { id: "0000000a", name: "new-thing", path: "~/code/new-thing", sessions: [] });
  win.word({ picked: { id: "0000000a", name: "new-thing", path: "~/code/new-thing" }, for: "open" });
  await expect(section(page, "new-thing")).toContainText("No chat yet");
  await expect(box(page)).toBeFocused();
  expect((await headings(page))[0]).toBe("new-thing");
});

test("in a browser: from nothing, by the page's own chooser; Esc gives the focus back", async ({ page }) => {
  await watch(page);
  await openWeb(page, new PlacesHost([{ id: "-", sessions: [] }]));
  await ready(page);
  await expect(nav(page)).toContainText("A folder you open is a project, and its chats stay together here.");
  await expect(nav(page).getByRole("region", { name: "No folder" })).toHaveCount(0);
  const icon = nav(page).getByRole("button", { name: "Open a folder…" }).first();
  await icon.click();
  const sheet = page.getByRole("dialog", { name: "Open a folder" });
  await expect(sheet.getByRole("combobox")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(icon).toBeFocused();
  // From Go to anything, whose own focus is gone by then.
  await find(page, "open a folder");
  await page.keyboard.press("Enter");
  await expect(sheet.getByRole("combobox")).toBeFocused();
  await page.keyboard.type("code");
  await page.keyboard.press("Enter");
  await page.keyboard.type("new");
  await page.keyboard.press("Enter");
  await expect(page.locator("#sb-says")).toHaveText("Opens ~/code/new-thing as a project.");
  await page.keyboard.press("Enter");
  await expect(section(page, "new-thing")).toContainText("No chat yet");
  await expect(box(page)).toBeFocused();
});

test("a project whose engine died says so, and the others open all the same", async ({ page }) => {
  const { win } = await app(page, few(), "?session=h1");
  await expect(chat(page, "Tide tables")).toHaveAttribute("aria-current", "page");
  win.end(ID.harbour);
  await expect(section(page, "harbour-maps, stopped")).toBeVisible();
  await chat(page, "Put the bird counts").click();
  await ready(page);
  await expect(chat(page, "Put the bird counts")).toHaveAttribute("aria-current", "page");
});

test("at 390 px the sheet has it all under a finger, and a tap closes it", async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 390, height: 760 }, hasTouch: true, isMobile: true, baseURL: "http://127.0.0.1:4173" });
  const page = await context.newPage();
  await app(page);
  await page.getByRole("button", { name: "Chats and places" }).tap();
  for (const name of ["New chat in tamarind", "More about tamarind", "More about “Tide tables for the winter”", "Open a folder…"]) {
    const { width, height } = (await nav(page).getByRole("button", { name, exact: true }).boundingBox())!;
    expect(Math.min(width, height), name).toBeGreaterThanOrEqual(32);
  }
  await chat(page, "Tide tables").tap();
  await expect(page.locator(".sidebar.sheet-open")).toHaveCount(0);
  await expect(page.locator("header.band")).toContainText("Tide tables for the winter");
  await context.close();
});
