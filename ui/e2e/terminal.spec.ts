// TM4: the terminals under the chat on the mock wire (TERMINAL-PANE.md §17's states that are the page's, the approved
// mock ui-mock-3/terminal.html), with the real emulator in its own document. The real host is in real-terminal.spec.ts.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test, type FrameLocator, type Page } from "@playwright/test";
import { attachOptions, snippetFixture } from "./attach-fixtures";
import { installMockWire, MOCK_DEFAULTS, type MockWire, type MockWireOptions } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";
import { ANSWER, proposed, SERVE } from "./proposed-fixtures";
import { PROMPT, type TerminalFixture } from "./terminal-fixtures";

const dock = (page: Page) => page.getByRole("region", { name: "Terminal", exact: true });
const tab = (page: Page, name: string) => dock(page).getByRole("tab", { name });
const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
const foot = (page: Page) => dock(page).locator(".tm-foot");
/** What the terminal in front shows. */
const screen = (page: Page): FrameLocator => page.frameLocator("iframe.tm-frame:not(.tm-behind)");
const rows = (page: Page) => screen(page).locator(".xterm-rows");
const typing = (page: Page) => screen(page).getByRole("textbox");
const toggle = (page: Page) => page.keyboard.press("Control+`");

async function open(page: Page, terminal: TerminalFixture = {}, { first = false, ...more }: MockWireOptions & { first?: boolean } = {}): Promise<MockWire> {
  const mock = await installMockWire(page, { terminal, project: { root: "/work/tamarind", name: "tamarind" }, ...more });
  await page.addInitScript((seen) => {
    if (seen) localStorage.setItem("hae.terminal.seen", "1");
    const w = window as unknown as { violations: string[] };
    w.violations = [];
    document.addEventListener("securitypolicyviolation", (e) => w.violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  }, !first);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  return mock;
}
/** With one terminal at its prompt, the focus in it. */
async function opened(page: Page, options: MockWireOptions = {}): Promise<MockWire> {
  const mock = await open(page, {}, options);
  await toggle(page);
  await expect(rows(page)).toContainText(PROMPT.trim());
  await expect(typing(page)).toBeFocused();
  return mock;
}
const three = { open: [{ text: `${PROMPT}git status\r\n`, cut: true }, { name: "server" }, {}] };
/** `but`: left out of axe, not of the rest. */
async function fine(page: Page, but: string[] = []) {
  const { violations } = await but.reduce((axe, one) => axe.exclude(one), new AxeBuilder({ page })).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
  for (const f of page.frames()) expect(await f.evaluate(() => (window as unknown as { violations?: string[] }).violations ?? [])).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
}

test("nothing of it is seen before; Go to anything has it, and “term” is enough (§17.1)", async ({ page }) => {
  await open(page);
  await expect(dock(page)).toHaveCount(0);
  await expect(page.locator("iframe")).toHaveCount(0);
  await page.keyboard.press("ControlOrMeta+k");
  await expect(page.getByRole("option", { name: "Terminal ⌃`" })).toBeVisible();
  await expect(page.getByRole("option", { name: "New terminal" })).toBeVisible();
  await page.keyboard.type("term");
  await expect(page.getByRole("option", { selected: true })).toContainText("Terminal⌃`");
  await page.keyboard.press("Enter");
  await expect(typing(page)).toBeFocused();
  await page.keyboard.type("echo hello\n");
  await expect(rows(page)).toContainText("hello");
});

test("the first time in this browser it says what it is; Not now opens nothing (§17.2)", async ({ page }) => {
  const mock = await open(page, {}, { first: true });
  await toggle(page);
  const ask = page.getByRole("dialog", { name: "Open a terminal on this computer?" });
  await expect(ask).toContainText("starting in ~/work/tamarind");
  await fine(page);
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  await expect(editor(page)).toBeFocused();
  expect(mock.terminals!.calls.map((c) => c.method)).toEqual(["terminal/list"]);
  await toggle(page);
  await ask.getByRole("button", { name: "Open terminal" }).click();
  await expect(rows(page)).toContainText(PROMPT.trim());
  await page.reload();
  await expect(dock(page)).toBeVisible();
});

test("a project whose git settings start a program asks where to start (§17.2)", async ({ page }) => {
  const mock = await open(page, { gitNames: ["core.fsmonitor"] });
  await toggle(page);
  const ask = page.getByRole("dialog", { name: "This project's git settings or hooks start a program (core.fsmonitor)." });
  await expect(ask).toContainText("Your prompt may run it as soon as the terminal opens.");
  await expect(dock(page)).toBeHidden();
  await fine(page);
  await ask.getByRole("button", { name: "Start in my home folder" }).click();
  await expect(rows(page)).toContainText("~ $");
  expect(mock.terminals!.calls.filter((c) => c.method === "terminal/open").map((c) => c.params.folder)).toEqual([undefined, "home"]);
});

test("the dock: under the chat, which stays readable; Ctrl+` hides it and brings it back (§17.3)", async ({ page }) => {
  await opened(page);
  await expect(page.getByRole("main", { name: "Transcript" })).toBeVisible();
  await expect(editor(page)).toBeVisible();
  const [chat, box, stage] = [await page.locator(".tm-chat").boundingBox(), await dock(page).boundingBox(), await page.locator(".stage").boundingBox()];
  expect(Math.round(chat!.y + chat!.height)).toBe(Math.round(box!.y));
  expect(box!.height / stage!.height).toBeCloseTo(0.4, 2);
  await fine(page);
  await page.keyboard.type("echo one");
  await toggle(page);
  await expect(dock(page)).toBeHidden();
  await expect(editor(page)).toBeFocused();
  await toggle(page);
  await expect(typing(page)).toBeFocused();
  await expect(rows(page)).toContainText("echo one");
  // also by the key's place, where ` is a dead accent
  await page.evaluate(() => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Dead", code: "Backquote", ctrlKey: true, bubbles: true })));
  await expect(dock(page)).toBeHidden();
});

test("tabs: a dot for output, the shell's name, a name of one's own, the keys (§17.5, §17.6)", async ({ page }) => {
  const mock = await open(page, three);
  await expect(tab(page, "Terminal 1")).toHaveAttribute("aria-selected", "true");
  await expect(tab(page, "server")).toHaveAttribute("title", "zsh");
  await expect(dock(page).getByText("Earlier output is not kept.")).toBeVisible();
  await page.waitForTimeout(1100); // the redraw after an attach is no news
  mock.terminals!.output("t2", "listening\r\n");
  await expect(tab(page, "new output: server")).toBeVisible();
  await fine(page);
  await tab(page, "server").click();
  await expect(rows(page)).toContainText("listening");
  await expect(dock(page).locator(".tm-dot")).toHaveCount(0);
  await expect(dock(page).getByText("Earlier output is not kept.")).toHaveCount(0);

  await tab(page, "server").focus();
  await page.keyboard.press("ArrowRight");
  await expect(tab(page, "Terminal 2")).toBeFocused();
  await page.keyboard.press("F2");
  const field = dock(page).getByRole("textbox", { name: "Name of this terminal" });
  await expect(field).toBeFocused();
  const [over, under] = [await field.boundingBox(), await dock(page).locator(".tm-renaming").boundingBox()];
  expect(Math.abs(over!.x - under!.x)).toBeLessThan(2);
  await fine(page);
  await field.fill("nope");
  await page.keyboard.press("Escape");
  await expect(tab(page, "Terminal 2")).toBeFocused();
  await page.keyboard.press("F2");
  await field.fill("tests ‮x");
  await page.keyboard.press("Enter");
  await expect(tab(page, "tests \\u{202e}x")).toBeFocused();
  await page.keyboard.press("Delete");
  await expect(dock(page).getByRole("tab")).toHaveCount(2);
  await tab(page, "server").dblclick();
  await expect(field).toBeFocused();
});

test("the edge: dragged between its limits, by key, 40% on a double click, kept (§17.7)", async ({ page }) => {
  await opened(page);
  const edge = dock(page).getByRole("separator", { name: "Height of the terminal" });
  const height = async () => Math.round((await dock(page).boundingBox())!.height);
  const stage = Math.round((await page.locator(".stage").boundingBox())!.height);
  const start = await height();
  const drag = async (to: number) => {
    const b = (await edge.boundingBox())!;
    await page.mouse.move(b.x + 200, b.y + 4);
    await page.mouse.down();
    await page.mouse.move(b.x + 200, b.y + 40, { steps: 3 });
    await page.mouse.move(b.x + 200, to, { steps: 5 });
    await page.mouse.up();
  };
  await drag(5);
  await expect.poll(height).toBe(stage - 160);
  await expect(page.locator(".key-hints")).toBeHidden();
  await expect(editor(page)).toBeVisible();
  await expect(edge).toHaveAttribute("aria-valuenow", String(stage - 160));
  await drag(stage - 2);
  await expect.poll(height).toBe(120);
  await edge.focus();
  await page.keyboard.press("ArrowUp");
  await expect.poll(height).toBe(135);
  await page.reload();
  await expect.poll(height).toBe(135);
  await edge.dblclick();
  await expect.poll(height).toBe(start);
});

test("the program is told the size of the pane, also behind another tab", async ({ page }) => {
  const mock = await open(page, three);
  await expect.poll(() => mock.terminals!.all.get("t1")!.row.cols).toBeGreaterThan(90);
  await expect.poll(() => mock.terminals!.all.get("t3")!.row.cols).toBe(mock.terminals!.all.get("t1")!.row.cols);
  const before = mock.terminals!.all.get("t1")!.row.cols;
  await page.setViewportSize({ width: 1000, height: 700 });
  await expect.poll(() => mock.terminals!.all.get("t1")!.row.cols).toBeLessThan(before);
});

test("selected text can be copied from its bar (§17.9)", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const mock = await opened(page);
  mock.terminals!.output("t1", "\r\nthe slow test failed\r\n");
  const line = screen(page).locator(".xterm-rows > div", { hasText: "the slow test failed" });
  await line.dblclick({ position: { x: 40, y: 7 }, force: true }); // the emulator lays its own layer over the rows
  const bar = dock(page).getByRole("toolbar", { name: "Selected text" });
  await expect(bar).toBeVisible();
  const [b, l] = [(await bar.boundingBox())!, (await line.boundingBox())!];
  expect(b.y >= l.y + l.height - 1 || b.y + b.height <= l.y + 1).toBe(true);
  await fine(page);
  await bar.getByRole("button", { name: "Copy" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe("slow");
  await expect(typing(page)).toBeFocused();
  await page.keyboard.type("x");
  await expect(bar).toHaveCount(0);
});

test("a paste loses its control characters before the shell sees it", async ({ page }) => {
  const mock = await opened(page);
  await typing(page).evaluate((el) => {
    const data = new DataTransfer();
    data.setData("text/plain", "echo a\u001b[201~\u0003b");
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await expect.poll(() => mock.terminals!.written()).toBe("echo a[201~b");
});

test("a link opens only with the key held, after its real address was shown (§17.11)", async ({ page }) => {
  const mock = await opened(page);
  mock.terminals!.output("t1", "\r\n\u001b]8;;https://real.example/x\u0007https://bank.example\u001b]8;;\u0007\r\n\u001b]8;;file:///etc/passwd\u0007secrets here\u001b]8;;\u0007\r\n");
  const line = screen(page).locator(".xterm-rows > div", { hasText: "bank.example" });
  const at = { position: { x: 60, y: 7 }, force: true };
  await line.hover(at);
  await line.click(at);
  const ask = page.getByRole("dialog", { name: "Open this link?" });
  await page.waitForTimeout(200);
  await expect(ask).toHaveCount(0);
  await line.click({ ...at, modifiers: ["ControlOrMeta"] });
  await expect(ask).toContainText("https://real.example/x");
  await fine(page);
  await ask.getByRole("button", { name: "Cancel" }).click();
  await expect(typing(page)).toBeFocused();
  await screen(page).locator(".xterm-rows > div", { hasText: "secrets here" }).click({ ...at, modifiers: ["ControlOrMeta"] });
  await page.waitForTimeout(200);
  await expect(ask).toHaveCount(0);
  await line.click({ ...at, modifiers: ["ControlOrMeta"] });
  // the call and not the page it opens: a test asks nobody outside
  await page.evaluate(() => (window.open = (...a) => (document.title = JSON.stringify(a), null)));
  await ask.getByRole("button", { name: "Open" }).click();
  await expect(page).toHaveTitle('["https://real.example/x","_blank","noopener,noreferrer"]');
});

test("ended: the text stays, the words stand under it, and a new one takes its place (§17.12)", async ({ page }) => {
  const mock = await opened(page);
  await page.keyboard.type("exit 1\n");
  await expect(foot(page)).toContainText("This terminal ended (exit 1).");
  await expect(foot(page).getByRole("button", { name: "Start a new one here" })).toBeFocused();
  await expect(rows(page)).toContainText("exit 1");
  await fine(page);
  await page.keyboard.press("Enter");
  await expect(foot(page)).toBeHidden();
  await expect(typing(page)).toBeFocused();
  await expect(dock(page).getByRole("tab")).toHaveCount(1);
  mock.terminals!.exit("t2", { reason: "exited", signal: "SIGKILL" });
  await expect(foot(page)).toContainText("This terminal ended (signal SIGKILL).");
  await foot(page).getByRole("button", { name: "Close" }).click();
  await expect(dock(page)).toBeHidden();
  await expect(editor(page)).toBeFocused();
});

test("closed after 15 minutes, and hae serve stopped (§17.12)", async ({ page }) => {
  const mock = await open(page, { open: [{ exit: { reason: "expired" } }, {}] });
  await expect(foot(page)).toContainText("This terminal was closed after 15 minutes with no page showing it.");
  await tab(page, "Terminal 2").click();
  await expect(foot(page)).toBeHidden();
  mock.terminals!.exit("t2", { reason: "stopping" });
  await expect(foot(page)).toHaveText("hae serve stopped, and its terminals stopped with it.");
  // one quiet ink, still read
  const ink = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--ink-3").trim());
  expect(await rows(page).evaluate((el) => (el.ownerDocument.body.style.getPropertyValue("--quiet")))).toBe(ink);
  await expect(screen(page).locator("body.over")).toHaveCount(1);
  await fine(page);
});

test("after a reload the tabs and the last output are back (§17.13)", async ({ page }) => {
  await opened(page);
  await page.keyboard.type("echo kept\n");
  await expect(rows(page)).toContainText("kept");
  await page.reload();
  await expect(rows(page)).toContainText("echo kept");
  await tab(page, "Terminal 1").click();
  await expect(typing(page)).toBeFocused();
  await page.keyboard.type("echo again\n");
  await expect(rows(page)).toContainText("again");
});

test("another page takes it, and this one says so and can take it back (§17.14)", async ({ page }) => {
  const mock = await opened(page);
  mock.terminals!.take("t1");
  await expect(dock(page).getByText("This terminal is showing in another tab.")).toBeVisible();
  await expect(page.locator("iframe.tm-frame")).toHaveCount(0);
  await fine(page);
  await dock(page).getByRole("button", { name: "Show it here" }).click();
  await expect(rows(page)).toContainText(PROMPT.trim());
  await expect(typing(page)).toBeFocused();
});

test("eight are the most, closing one that runs a program asks (§17.15, §17.16)", async ({ page }) => {
  const mock = await open(page, { open: Array.from({ length: 8 }, () => ({})) });
  await expect(dock(page).getByRole("tab")).toHaveCount(8);
  await dock(page).getByRole("button", { name: "8 terminals are open. Close one to open another." }).click({ force: true });
  const toast = page.locator(".toast");
  await expect(toast).toHaveText(/8 terminals are open\. Close one to open another\./);
  // over the chat, never over the prompt
  const [t, d] = [(await toast.boundingBox())!, (await dock(page).boundingBox())!];
  expect(t.y + t.height).toBeLessThanOrEqual(d.y);
  mock.terminals!.all.get("t1")!.row.busy = true;
  await tab(page, "Terminal 1").locator(".tm-x").click();
  const ask = page.getByRole("dialog", { name: "Close this terminal?" });
  await expect(ask).toContainText("A program is still running in it.");
  await fine(page);
  await ask.getByRole("button", { name: "Keep it" }).click();
  await expect(dock(page).getByRole("tab")).toHaveCount(8);
  await tab(page, "Terminal 1").locator(".tm-x").click();
  await ask.getByRole("button", { name: "Close terminal" }).click();
  await expect(dock(page).getByRole("tab")).toHaveCount(7);
  await dock(page).getByRole("button", { name: "New terminal" }).click();
  await expect(tab(page, "Terminal 1")).toHaveAttribute("aria-selected", "true");
});

test("a shell that did not start says why (§17.17)", async ({ page }) => {
  await open(page, { failed: "the system has no free terminal" });
  await toggle(page);
  await expect(foot(page)).toContainText("The terminal did not start: the system has no free terminal.");
  await fine(page);
});

test("where none can be offered, /terminal is one line and nothing else (§17.18)", async ({ page }) => {
  const mock = await installMockWire(page, {});
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await toggle(page);
  await editor(page).fill("/terminal");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main", { name: "Transcript" })).toContainText("Terminals are off: this version of hae cannot keep the agent's commands away from them on this system.");
  await expect(dock(page)).toHaveCount(0);
  expect(mock.slots.size).toBe(1);
  await page.keyboard.press("ControlOrMeta+k");
  await page.keyboard.type("terminal");
  await expect(page.getByRole("option", { name: "New terminal" })).toHaveCount(0);
});

test("/terminal shows and hides it", async ({ page }) => {
  await open(page);
  await editor(page).fill("/term");
  await expect(page.getByRole("option", { name: /\/terminal/ })).toBeVisible();
  await editor(page).fill("/terminal");
  await page.keyboard.press("Enter");
  await expect(typing(page)).toBeFocused();
});

test("the button in the lower right corner opens and closes it, and covers nothing (UX1)", async ({ page }) => {
  const mock = await open(page, {}, attachOptions({ snippets: snippetFixture }));
  const corner = page.getByRole("button", { name: "Terminal", exact: true });
  await expect(corner).toHaveAttribute("aria-expanded", "false");
  // By Tab: the next stop after the composer.
  await editor(page).fill("x");
  await page.locator("form.composer button:enabled").last().focus();
  await page.keyboard.press("Tab");
  await expect(corner).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(typing(page)).toBeFocused();
  await expect(corner).toHaveAttribute("aria-expanded", "true");
  await corner.click();
  await expect(dock(page)).toBeHidden();
  await expect(editor(page)).toBeFocused();
  await expect(corner).toHaveAttribute("aria-expanded", "false");

  /** What of the page the button lies over. */
  const covered = () =>
    page.evaluate(() => {
      const b = document.querySelector(".tm-corner")!.getBoundingClientRect();
      const all = [...document.querySelectorAll(".dock-inner > *, .composer, .composer button, .key-hints > *, .popover, .tm-dock:not([hidden])")];
      const over = all.filter((el) => {
        // The row of the hints is as wide as the composer; its words are what counts.
        if (el.matches(".key-hints")) return false;
        const r = el.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && r.left < b.right && b.left < r.right && r.top < b.bottom && b.top < r.bottom;
      });
      return over.map((el) => el.className);
    });
  const settled = () => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const corners = async (chat: string) => {
    for (const [width, height] of [[1440, 900], [1100, 760], [1064, 700], [861, 700], [860, 760], [800, 700], [390, 844], [390, 480]] as const) {
      await page.setViewportSize({ width, height });
      await settled();
      const at = `${chat}, ${width}x${height}`;
      expect(await covered(), at).toEqual([]);
      const [b, stage] = [(await corner.boundingBox())!, (await page.locator(".stage").boundingBox())!];
      expect([stage.x + stage.width - b.x - b.width, stage.y + stage.height - b.y - b.height < 12], at).toEqual([8, true]);
    }
  };
  await corners("an empty chat");
  await editor(page).fill("hello");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main", { name: "Transcript" })).toContainText("echo: hello");
  await corners("a chat");
  for (const colorScheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme });
    await fine(page);
  }
  // A turn that runs, with a waiting message, Queue, Steer and Stop, and the menus over the composer.
  mock.options.attach!.hold = true;
  await editor(page).fill("wait");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  await editor(page).fill("Then run the tests");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("list", { name: "Queued prompts" })).toBeVisible();
  await editor(page).fill("Now this");
  await expect(page.getByRole("button", { name: "Steer" })).toBeVisible();
  await corners("a turn that runs");
  await page.getByRole("button", { name: "Attach or use a snippet" }).click();
  await expect(page.getByRole("menuitem", { name: /^All snippets/ })).toBeVisible();
  await corners("the attach menu");
  await page.getByRole("menuitem", { name: /^All snippets/ }).click();
  await corners("the snippets");
  await page.keyboard.press("Escape");
  // At 390 px the sheet covers it, and the sheet has its own way out.
  await corner.click();
  await expect(page.locator(".tm-chat")).toHaveAttribute("inert", "");
  await dock(page).getByRole("button", { name: "Hide the terminal" }).click();

  // Over the open dock, never on it.
  for (const width of [1440, 1100, 861]) {
    await page.setViewportSize({ width, height: 800 });
    await corner.click();
    await expect(dock(page)).toBeVisible();
    expect(await covered(), `open, ${width}`).toEqual([]);
    await fine(page);
    await corner.click();
  }
  // The dock at its tallest leaves the chat no line for it at 861 px, where the × under it is the way out.
  await corner.click();
  const tall = (px: string) => page.evaluate((h) => document.querySelector<HTMLElement>(".tm-dock")!.style.setProperty("--tm-h", h), px);
  await tall("2000px");
  await expect(corner).toBeHidden();
  await page.setViewportSize({ width: 1440, height: 800 });
  await expect(corner).toBeVisible();
  expect(await covered(), "the tallest dock, 1440").toEqual([]);
});

test("the setting stands in Isolation, and switching it takes effect at once (§17.19)", async ({ page }) => {
  await opened(page, settingsOptions);
  await page.keyboard.press("ControlOrMeta+k");
  // The key goes from the terminal's document to the page: letters typed in the same instant are still the terminal's.
  await expect(page.getByRole("combobox", { name: "Go to anything" })).toBeFocused();
  await page.keyboard.type("Terminals in the page");
  await page.getByRole("option", { name: "Terminals in the page Isolation" }).click();
  const row = page.locator('[data-row="terminal.enabled"]');
  await expect(row).toContainText("Lets this page open a shell of your account on this computer.");
  await row.getByRole("switch").click();
  await expect(row.getByRole("switch")).toHaveAttribute("aria-checked", "false");
  await expect(page.locator(".tm-dock")).toHaveCount(0);
  await expect(page.locator(".toast")).toHaveCount(0);
  await row.getByRole("switch").click();
  await expect(page.getByText("Anyone who can use this page will be able to run commands as you.")).toBeVisible();
});

test("the folders of this computer stand beside it, ask before they come back, and the page connects again (SIDEBAR.md §7.4)", async ({ page }) => {
  await open(page, {}, settingsOptions);
  await page.evaluate(() => {
    const w = window as unknown as { opened: number; WebSocket: typeof WebSocket };
    w.opened = 0;
    w.WebSocket = class extends w.WebSocket {
      constructor(url: string | URL, protocols?: string | string[]) {
        super(url, protocols);
        w.opened++;
      }
    };
  });
  const opened = () => page.evaluate(() => (window as unknown as { opened: number }).opened);
  await page.keyboard.press("ControlOrMeta+k");
  await expect(page.getByRole("combobox", { name: "Go to anything" })).toBeFocused();
  await page.keyboard.type("Folders in the page");
  await page.getByRole("option", { name: "Folders in the page Isolation" }).click();
  const row = page.locator('[data-row="folders.browse"]');
  await expect(row).toContainText("show the names of your folders and open any of them as a project");
  await row.getByRole("switch").click();
  await expect(row.getByRole("switch")).toHaveAttribute("aria-checked", "false");
  await expect.poll(opened).toBe(1);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  await row.getByRole("switch").click();
  await expect(page.getByText("Anyone who can use this page will be able to see the names of your folders and open any of them as a project.")).toBeVisible();
  expect(await opened()).toBe(1);
});

test("390 px: a sheet over the chat, one menu for the tabs (§17.20)", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const mock = await open(page, three);
  const [box, stage] = [(await dock(page).boundingBox())!, (await page.locator(".stage").boundingBox())!];
  expect(box).toEqual(stage);
  await expect(page.locator(".tm-chat")).toHaveAttribute("inert", "");
  await expect(dock(page).getByRole("tab")).toHaveCount(0);
  await page.waitForTimeout(1100);
  mock.terminals!.output("t2", "x");
  const menu = dock(page).getByRole("button", { name: "Terminal 1 new output:" });
  await expect(menu).toBeVisible();
  await fine(page);
  await menu.click();
  await expect(dock(page).getByRole("menuitemradio", { name: "Terminal 1" })).toBeFocused();
  await fine(page);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(dock(page).locator(".tm-menu")).toHaveText("server");
  await dock(page).locator(".tm-menu").click();
  await dock(page).getByRole("menuitem", { name: "New terminal" }).click();
  await expect(dock(page).locator(".tm-menu")).toHaveText("Terminal 3");
  await dock(page).locator(".tm-menu").click();
  await dock(page).getByRole("menuitem", { name: "Close terminal" }).click();
  await expect(dock(page).getByRole("menuitemradio")).toHaveCount(0);
  expect(mock.terminals!.all.size).toBe(3);
  await dock(page).getByRole("button", { name: "Hide the terminal" }).click();
  await expect(dock(page)).toBeHidden();
  await expect(editor(page)).toBeFocused();
});

test("by keyboard: F6 goes round with the terminal, the ring shows until one types, ⌘K is the page's (§17.21)", async ({ page }) => {
  await opened(page);
  await expect(screen(page).getByRole("textbox", { name: "Terminal 1, terminal" })).toBeFocused();
  await expect(page.locator('iframe[title="Terminal 1, terminal"]')).toHaveCount(1);
  const ring = dock(page).locator(".tm-ring");
  await expect(ring).toHaveCount(0);
  await page.keyboard.press("Shift+F6");
  await expect(editor(page)).toBeFocused();
  await page.keyboard.press("F6");
  await expect(typing(page)).toBeFocused();
  await expect(ring).toHaveCount(1);
  await page.keyboard.type("a");
  await expect(ring).toHaveCount(0);
  await page.keyboard.press("F6");
  await expect(page.getByRole("navigation", { name: "Chats and places" })).toBeFocused();
  await page.keyboard.press("Shift+F6");
  await expect(typing(page)).toBeFocused();
  await page.keyboard.press("Meta+k");
  await expect(page.getByRole("dialog", { name: "Go to anything" })).toBeVisible();
  // over an open question the dock stays as it is
  await toggle(page);
  await page.keyboard.press("Escape");
  await expect(dock(page)).toBeVisible();
  await expect(typing(page)).toBeFocused();
});

for (const theme of ["light", "dark"] as const)
  test(`the emulator has the page's colours and follows the theme (${theme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: theme });
    await opened(page);
    const ground = await page.evaluate(() => getComputedStyle(document.querySelector(".tm-dock")!).backgroundColor);
    const inside = () => screen(page).locator("body").evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(await inside()).toBe(ground);
    await fine(page);
    await page.emulateMedia({ colorScheme: theme === "light" ? "dark" : "light" });
    await expect.poll(inside).not.toBe(ground);
    expect(await inside()).toBe(await page.evaluate(() => getComputedStyle(document.querySelector(".tm-dock")!).backgroundColor));
  });

// ── TM5: the two bridges (§7) ──

test("Send to chat: the lines are shown, then they are a chip of the message (§17.9)", async ({ page }) => {
  const mock = await opened(page, { attach: {} });
  mock.terminals!.output("t1", "\r\nrunning 1 test\r\nthe slow test failed\r\n");
  await expect(rows(page)).toContainText("the slow test failed");
  await screen(page).locator(".xterm-rows > div", { hasText: "the slow test failed" }).click({ clickCount: 3, position: { x: 40, y: 7 }, force: true });
  const bar = dock(page).getByRole("toolbar", { name: "Selected text" });
  await bar.getByRole("button", { name: "Send to chat" }).click();
  const ask = page.getByRole("dialog", { name: "Send this to the chat?" });
  await expect(ask.locator("pre")).toHaveText("the slow test failed");
  await fine(page);
  await page.keyboard.press("Tab");
  await expect(ask.locator("pre")).toBeFocused(); // a long one is scrolled by keys
  await page.keyboard.press("Escape");
  await expect(typing(page)).toBeFocused();
  expect(mock.uploads.size).toBe(0);
  await bar.getByRole("button", { name: "Send to chat" }).click();
  await ask.getByRole("button", { name: "Attach" }).click();
  await expect(page.locator(".att-chip")).toContainText("terminal-1.txt");
  await expect(editor(page)).toBeFocused();
  // nothing stays selected: more output does not bring the bar back
  mock.terminals!.output("t1", "more\r\n".repeat(40));
  await expect(rows(page)).toContainText("more");
  await expect(bar).toHaveCount(0);
  await fine(page);
  await page.keyboard.type("Why?");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("list", { name: "Attached" })).toContainText("terminal-1.txt");
  expect(mock.uploads.size).toBe(1);
});

test("Put in terminal: at the prompt, not run until Enter; greyed in its place when it cannot (§17.10)", async ({ page }) => {
  const mock = await opened(page, { onPrompt: () => proposed(ANSWER) });
  await editor(page).fill("How?");
  await editor(page).press("Enter");
  const chat = page.getByRole("main", { name: "Transcript" });
  const puts = chat.locator(".code-block").getByRole("button", { name: "Put in terminal" });
  await expect(puts).toHaveCount(3);
  await expect(puts.nth(1)).toHaveAttribute("aria-disabled", "true");
  await expect(puts.nth(2)).toHaveAttribute("title", "More than one line, or characters that cannot be shown. Copy it yourself if you trust it.");
  await chat.locator(".tool-row summary").nth(1).click();
  await expect(chat.locator(".tm-row-acts").nth(1)).toContainText("make check");
  await fine(page);
  await toggle(page);
  await expect(dock(page)).toBeHidden();
  await puts.first().click();
  await expect(dock(page)).toBeVisible();
  await expect(typing(page)).toBeFocused();
  await expect(rows(page)).toContainText(`$ ${SERVE}`);
  expect(mock.terminals!.written()).toBe(SERVE);
  const at = await puts.first().boundingBox();
  mock.terminals!.all.get("t1")!.row.busy = true;
  await page.keyboard.press("Enter");
  await expect(puts.first()).toHaveAttribute("title", /^Your terminal is running a program/);
  expect(await puts.first().boundingBox()).toEqual(at);
  await fine(page);
});

test("at 390 px both bridges bring the person to where the text went (§17.20)", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const mock = await opened(page, { attach: {}, onPrompt: () => proposed(ANSWER) });
  mock.terminals!.output("t1", "\r\nthe slow test failed\r\n");
  await expect(rows(page)).toContainText("the slow test failed");
  await screen(page).locator(".xterm-rows > div", { hasText: "the slow test failed" }).click({ clickCount: 3, position: { x: 40, y: 7 }, force: true });
  await dock(page).getByRole("button", { name: "Send to chat" }).click();
  await fine(page);
  await page.getByRole("button", { name: "Attach", exact: true }).click();
  await expect(dock(page)).toBeHidden();
  await expect(page.locator(".att-chip")).toContainText("terminal-1.txt");
  await expect(editor(page)).toBeFocused();
  await editor(page).fill("Why?");
  await editor(page).press("Enter");
  const put = page.locator(".code-block").getByRole("button", { name: "Put in terminal" }).first();
  await put.scrollIntoViewIfNeeded();
  // A code block wider than a phone takes no key to scroll it, with or without a terminal (TM0.md, known limits).
  await fine(page, [".code-block > pre"]);
  await put.click();
  await expect(typing(page)).toBeFocused();
  expect(mock.terminals!.written()).toBe(SERVE);
});
