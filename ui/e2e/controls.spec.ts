// Chat controls against the mock host in Chrome: the sidebar's chats, the slash popup, pickers and the mode, queue
// and stop, reconnect and replay, resync, keys, the palette and toasts.
import { expect, test, type Page } from "@playwright/test";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";

const DAY = 86_400_000;

async function open(page: Page, options: MockWireOptions = {}) {
  const mock = await installMockWire(page, { pace: 40, ...options });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  return mock;
}

const editor = (page: Page) => page.getByRole("combobox", { name: "Message" });
const main = (page: Page) => page.getByRole("main", { name: "Transcript" });

test("chats: list by day, find in the palette, open, a new tab by link, new chat, rename", async ({ page }) => {
  await open(page, {
    sessions: [
      { id: "ses_today", title: "Fix the <b>flaky</b> test", updated_ms: Date.now() - 1000, history: [{ role: "user", content: "the parser test fails" }, { role: "assistant", content: "Fixed." }] },
      { id: "ses_old", title: "Release notes", updated_ms: Date.now() - 9 * DAY, history: [] },
    ],
  });
  const nav = page.getByRole("navigation", { name: "Chats and places" });
  await expect(nav.getByRole("region", { name: "Today" })).toContainText("Fix the <b>flaky</b> test");
  await expect(nav.getByRole("region", { name: "Earlier" })).toContainText("Release notes");
  await expect(nav.locator("b")).toHaveCount(0);
  // no search box in the sidebar: the palette finds chats (the server searches)
  await expect(nav.getByRole("searchbox")).toHaveCount(0);
  await nav.getByRole("button", { name: /Go to anything/ }).click();
  const palette = page.getByRole("dialog", { name: "Go to anything" });
  await palette.getByRole("combobox").fill("release");
  await expect(palette.getByRole("group", { name: "Chats" }).getByRole("option")).toHaveText(["Release notes"]);
  await page.keyboard.press("Escape");
  await expect(palette).toHaveCount(0);
  await expect(nav.getByRole("button", { name: /Go to anything/ })).toBeFocused();
  // a row is a link: a plain click opens the chat here, a middle click or ⌘-click a new tab
  await expect(nav.getByRole("link", { name: /Fix the/ })).toHaveAttribute("href", "?session=ses_today");
  await nav.getByRole("link", { name: /Fix the/ }).click();
  await expect(main(page)).toContainText("the parser test fails");
  await expect(page).toHaveURL(/session=ses_today/);
  await expect(nav.getByRole("link", { name: /Fix the/ })).toHaveAttribute("aria-current", "page");

  await page.locator("header .title-button").click();
  await page.getByRole("textbox", { name: "Chat title" }).fill("Parser fix");
  await page.keyboard.press("Enter");
  await expect(nav).toContainText("Parser fix");

  await nav.getByRole("button", { name: "New chat" }) /* the + is now the `square-pen` icon */.click();
  await expect(main(page)).not.toContainText("the parser test fails");
  await expect(page).toHaveURL(/session=ses_new/);
});

test("the slash popup: catalog rows, escaped summaries, a project command needs a second Enter", async ({ page }) => {
  await open(page);
  await editor(page).fill("/");
  const popup = page.getByRole("listbox", { name: "Commands" });
  await expect(popup).toBeVisible();
  await expect(popup.getByRole("option", { name: /\/deploy/ })).toContainText("deploy the app <b>now</b>");
  await expect(popup.getByRole("option", { name: /\/deploy/ })).toContainText("project");
  await expect(popup.locator("b")).toHaveCount(0);
  await editor(page).fill("/de");
  await expect(popup.getByRole("option")).toHaveCount(1);
  await editor(page).press("Enter");
  await expect(editor(page)).toHaveValue("/deploy ");
  await expect(popup).toBeHidden();
  await expect(main(page)).not.toContainText("/deploy");
  await editor(page).press("Enter");
  await expect(main(page)).toContainText("echo: /deploy");

  await editor(page).fill("/sta");
  await expect(editor(page)).toHaveAttribute("aria-activedescendant", "slash-status");
  await editor(page).press("Enter");
  await expect(main(page)).toContainText("ran /status");
  await editor(page).fill("/");
  await editor(page).press("Escape");
  await expect(popup).toBeHidden();
});

test("model and thinking, agent and mode, Shift+Tab, yolo only when allowed", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: /Model and thinking:/ }).click();
  const picker = page.getByRole("dialog", { name: "Model and thinking" });
  // UIB1: one thinking control for the model in use, applied when pressed; the row of the model in use closes it.
  await picker.getByRole("group", { name: "Thinking for nemotron-3-ultra" }).getByRole("button", { name: "low" }).click();
  await expect(page.getByRole("button", { name: /^Model and thinking:/ })).toHaveAccessibleName("Model and thinking: nemotron-3-ultra · low");
  await picker.getByRole("button", { name: /^nemotron-3-ultra/ }).click();
  await expect(picker).toBeHidden();
  await page.getByRole("button", { name: /Model and thinking:/ }).click();
  await page.keyboard.press("Escape");
  await expect(picker).toBeHidden();
  await expect(page.getByRole("button", { name: /Model and thinking:/ })).toBeFocused();

  await page.getByRole("button", { name: /Agent:/ }).click();
  await page.getByRole("dialog", { name: "Agent" }).getByRole("button", { name: /plan/ }).click();
  await expect(page.getByRole("button", { name: /^Agent:/ })).toHaveAccessibleName("Agent: plan");

  await page.getByRole("button", { name: /Mode:/ }).click();
  const menu = page.getByRole("dialog", { name: "Mode" });
  await expect(menu).not.toContainText("YOLO");
  await menu.getByRole("button", { name: /^Auto/ }).click();
  await expect(page.getByRole("button", { name: /^Mode:/ })).toHaveAccessibleName("Mode: auto");
  await editor(page).focus();
  await editor(page).press("Shift+Tab");
  await expect(page.getByRole("button", { name: "Mode: plan mode" })).toBeVisible();
  await editor(page).fill("x");
  await editor(page).press("Shift+Tab");
  await expect(page.getByRole("button", { name: "Mode: plan mode" })).toBeVisible();
});

test("yolo appears when the host allows it", async ({ page }) => {
  await open(page, { yoloAllowed: true });
  await page.getByRole("button", { name: /Mode:/ }).click();
  await page.getByRole("dialog", { name: "Mode" }).getByRole("button", { name: /YOLO/ }).click();
  await expect(page.getByRole("button", { name: "Mode: YOLO" })).toBeVisible();
});

test("queue while busy, then stop", async ({ page }) => {
  await open(page, { pace: 400 });
  await editor(page).fill("first");
  await editor(page).press("Enter");
  await expect(page.getByRole("button", { name: "Stop" }) /* the ■ is now the round Stop button */).toBeVisible();
  await editor(page).fill("second");
  await editor(page).press("Enter");
  await expect(page.getByRole("list", { name: "Queued prompts" })).toContainText("second");
  await page.getByRole("button", { name: "Stop" }) /* the ■ is now the round Stop button */.click();
  await expect(main(page)).toContainText("interrupted");
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
});

test("reconnect and replay, and a resync", async ({ page }) => {
  const mock = await open(page);
  await editor(page).fill("hello");
  await editor(page).press("Enter");
  await expect(main(page)).toContainText("echo: hello");
  mock.drop();
  await expect(page.getByRole("status").filter({ hasText: "Reconnecting" })).toBeVisible();
  mock.emit("s1", { type: "text_delta", text: "said while you were away" });
  mock.emit("s1", { type: "turn_finished", reason: { type: "completed" } });
  await expect(main(page)).toContainText("said while you were away");
  await expect(page.getByRole("status").filter({ hasText: "Reconnecting" })).toHaveCount(0);
  await expect(main(page).getByText("said while you were away")).toHaveCount(1);

  mock.emitHidden("s1", { type: "text_delta", text: "a frame that was dropped" });
  mock.resync("s1");
  await expect(main(page)).toContainText("a frame that was dropped");
});

test("keys between regions, the palette by key, the keys shown under the composer, toasts", async ({ page }) => {
  await open(page);
  await editor(page).focus();
  await page.keyboard.press("F6");
  await expect(page.getByRole("navigation", { name: "Chats and places" })).toBeFocused();
  await page.keyboard.press("F6");
  await expect(main(page)).toBeFocused();
  await page.keyboard.press("Shift+F6");
  await expect(page.getByRole("navigation", { name: "Chats and places" })).toBeFocused();
  await page.keyboard.press("Shift+F6");
  await expect(editor(page)).toBeFocused();
  await expect(page.locator(".key-hints")).toContainText("⇧⇥ next mode");

  // ⌘K / Ctrl+K from the editor; the catalog's commands are under "Do", a project's never
  await page.keyboard.press("ControlOrMeta+k");
  const palette = page.getByRole("dialog", { name: "Go to anything" });
  await expect(palette.getByRole("combobox")).toBeFocused();
  await palette.getByRole("combobox").fill("status");
  await expect(palette.getByRole("option", { name: /session status/ })).toContainText("/status");
  await palette.getByRole("combobox").fill("deploy");
  await expect(palette.getByRole("option")).toHaveCount(0);
  await palette.getByRole("combobox").fill("status");
  await page.keyboard.press("Enter");
  await expect(palette).toHaveCount(0);
  await expect(main(page)).toContainText("ran /status");
  await expect(editor(page)).toBeFocused();

  await editor(page).fill("/exit");
  await editor(page).press("Enter");
  await expect(page.getByRole("status", { name: "Notifications" })).toContainText("Close the tab to leave");
  await editor(page).fill("/model nvidia/small");
  await editor(page).press("Enter");
  // typed by its id, shown by its name
  await expect(page.getByRole("button", { name: /^Model and thinking:/ })).toHaveAccessibleName("Model and thinking: small");
});

test("a prompt sent from another tab appears at once, and its queue too", async ({ page }) => {
  const mock = await open(page, { pace: 300 });
  // a second client on the same slot (another tab)
  const other = mock.connection(() => {}, () => {});
  const send = (id: number, method: string, params: unknown) => other(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
  send(1, "initialize", { wire: 1, token: MOCK_DEFAULTS.token, client: { name: "tab2", version: "0" }, capabilities: {} });
  send(2, "session/attach", { slot: "s1" });
  send(3, "session/op", { slot: "s1", op: { type: "user_input", text: "from the <i>other</i> tab" } });
  await expect(main(page)).toContainText("from the <i>other</i> tab");
  await expect(main(page).locator("i")).toHaveCount(0);
  send(4, "session/op", { slot: "s1", op: { type: "user_input", text: "and a second one" } });
  await expect(page.getByRole("list", { name: "Queued prompts" })).toContainText("and a second one");
  await expect(main(page)).toContainText("echo: and a second one");
  await expect(page.getByRole("list", { name: "Queued prompts" })).toHaveCount(0);
});

test("the composer: the mode written out, the context use only above a quarter", async ({ page }) => {
  const usage = (total_tokens: number) => ({ type: "usage_updated" as const, usage: { prompt_tokens: total_tokens, completion_tokens: 0, reasoning_tokens: 0, total_tokens }, context_window: 128000 });
  const mock = await open(page, { script: [usage(20000)], pace: 10 });
  const mode = page.getByRole("button", { name: "Mode: manual" });
  await expect(mode).toContainText("Manual");
  await expect(mode.locator(".long")).toHaveAttribute("data-line", "asks before edits and commands");
  await expect(mode).toHaveAttribute("title", /^Manual: asks before edits and commands/);
  await expect(page.locator(".composer .ctx")).toHaveCount(0);
  mock.emit("s1", usage(41900));
  await expect(page.locator(".composer .ctx")).toHaveText("42k of 128k");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator(".composer .ctx")).toBeHidden();
  await expect(mode).toContainText("Manual");
});
