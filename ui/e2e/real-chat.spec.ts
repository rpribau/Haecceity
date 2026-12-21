// The real binary in a browser (UI11; UI.md §11 rows 1, 3, 4, 13, 14, 15, 18 and the tool row of 5 in a mode that
// does not ask, 9's mode cycle, 29, 30's prompt echo, 36's themes). Every answer comes from the scripted provider.
import { answer, calls, stall } from "./mock-provider";
import { editor, expect, pair, send, setMode, connected, test, transcript, watch } from "./real-harness";

test("first run pairs and shows the empty chat; the terminal says a browser paired", async ({ page, serve }) => {
  const seen = await watch(page, serve.url);
  await page.goto(serve.link);
  await expect(page.getByRole("heading", { name: "project", level: 2 })).toBeVisible();
  await connected(page);
  expect(page.url()).not.toContain("pair=");
  await serve.printed("paired a browser");
  expect(seen.remote).toEqual([]);
  expect(await seen.violations()).toEqual([]);
});

test("a streamed answer with markdown, a table and code; Copy copies exactly; the session is listed", async ({
  page,
  context,
  serve,
  provider,
}) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: serve.url });
  const code = 'fn main() {\n    println!("hi <b>");\n}';
  provider.push(
    answer(
      "Here is **the plan**:\n\n",
      "| step | what |\n|---|---|\n| 1 | build |\n| 2 | test |\n\n",
      "```rust\n",
      `${code}\n`,
      "```\n",
    ),
  );
  const seen = await watch(page, serve.url);
  await pair(page, serve);
  await send(page, "show me a table and some rust");
  await expect(transcript(page).locator("strong")).toHaveText("the plan");
  await expect(transcript(page).locator("table td")).toHaveText(["1", "build", "2", "test"]);
  const block = transcript(page).locator(".code-block");
  await expect(block.locator(".lang")).toHaveText("rust");
  await block.getByRole("button", { name: "Copy rust" }).click();
  await expect(block.getByRole("button", { name: "Copy rust" })).toContainText("Copied");
  // the block's text as the model wrote it: the code and its last newline
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(`${code}\n`);
  await expect(page.getByRole("navigation", { name: "Chats and places" })).toContainText("show me a table and some rust");
  expect(seen.remote).toEqual([]);
  expect(await seen.violations()).toEqual([]);
});

test("a tool call with a diff (accept-edits mode), then the answer", async ({ page, serve, provider }) => {
  provider.push(calls(["w1", "write", { filePath: "notes.md", content: "first line\nsecond line\n" }]), answer("Wrote it."));
  await pair(page, serve);
  await setMode(page, "accept edits");
  await expect(page.getByRole("button", { name: /Mode: accept edits/i })).toBeVisible();
  await send(page, "write notes.md");
  await expect(transcript(page)).toContainText("Wrote it.");
  // the work line in words; the turn's last edit opens with its diff, and closes on a click
  const row = transcript(page).locator(".tool-row").first();
  await expect(row.locator(".act")).toContainText("Wrotenotes.md");
  await expect(row.locator(".tool-counts")).toHaveText("+2 −0");
  await expect(row.locator(".diff-add").first()).toBeVisible();
  await expect(row.locator(".diff-add").first()).toContainText("first line");
  await row.locator("summary").click();
  await expect(row.locator(".diff-add").first()).toBeHidden();
  await expect(transcript(page).getByRole("heading", { name: "You: write notes.md" })).toBeVisible();
});

test("queue while busy, Stop interrupts, the queued prompt runs next", async ({ page, serve, provider }) => {
  provider.push(stall("working on it"), answer("second done"));
  await pair(page, serve);
  await send(page, "first");
  await expect(transcript(page)).toContainText("working on it");
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  await send(page, "second");
  await expect(page.getByRole("list", { name: "Queued prompts" })).toContainText("second");
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(transcript(page)).toContainText("interrupted");
  await expect(transcript(page)).toContainText("second done");
  await expect(page.getByRole("list", { name: "Queued prompts" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
});

test("the slash popup lists the commands; a built-in runs and renders inline", async ({ page, serve }) => {
  await pair(page, serve);
  await editor(page).fill("/");
  const popup = page.getByRole("listbox", { name: "Commands" });
  for (const name of ["status", "config", "help", "model"]) {
    await expect(popup.getByRole("option", { name: new RegExp(`^/${name}\\b`) })).toBeVisible();
  }
  await editor(page).fill("/stat");
  await expect(editor(page)).toHaveAttribute("aria-activedescendant", "slash-status");
  await editor(page).press("Enter");
  await expect(transcript(page)).toContainText("mode: manual");
  await send(page, "/version");
  await expect(transcript(page)).toContainText("event protocol");
});

test("model and thinking picker: the next request uses them", async ({ page, serve, provider }) => {
  provider.push(answer("ok"));
  await pair(page, serve);
  await page.getByRole("button", { name: /Model and thinking:/ }).click();
  const picker = page.getByRole("dialog", { name: "Model and thinking" });
  // A model the mock serves: a row of the configured provider's group (`nvidia/…`, base_url = the mock), named by
  // the model; its id is the row's title. Never a `claude-subscription/…` row, which would start Claude Code (the
  // harness also sets HAE_NO_REAL_CLAUDE).
  const row = picker.locator('.pick-model[title^="nvidia/nemotron-3.5-super"]').first();
  const model = (await row.getAttribute("title")) ?? "";
  const name = (await row.locator(".picker-name").textContent()) ?? "";
  expect(name).not.toContain("/");
  await row.click();
  await page.getByRole("button", { name: /Model and thinking:/ }).click();
  await picker.getByRole("group", { name: `Thinking for ${name}` }).getByRole("button", { name: "low" }).click();
  await expect(page.getByRole("button", { name: /^Model and thinking:/ })).toHaveAccessibleName(`Model and thinking: ${name} · low`);
  await page.keyboard.press("Escape");
  await send(page, "hello");
  await expect(transcript(page)).toContainText("ok");
  const body = provider.requests.at(-1)!;
  expect(model).toMatch(/^nvidia\//);
  expect(body.model).toBe(model);
});

test("Shift+Tab cycles manual → accept edits → auto → plan (the TUI's order), no yolo", async ({ page, serve }) => {
  await pair(page, serve);
  await editor(page).focus();
  for (const word of ["accept edits", "auto", "plan mode", "manual"]) {
    await editor(page).press("Shift+Tab");
    await expect(page.getByRole("button", { name: `Mode: ${word}` })).toBeVisible();
  }
  await page.getByRole("button", { name: /Mode:/ }).click();
  await expect(page.getByRole("dialog", { name: "Mode" })).not.toContainText("YOLO");
});

test("a second tab attaches mid-turn and sees the prompt and the stream", async ({ page, context, serve, provider }) => {
  provider.push(stall("partial answer"));
  await pair(page, serve);
  await send(page, "a long task");
  await expect(transcript(page)).toContainText("partial answer");
  await expect(page).toHaveURL(/session=ses_/);
  const second = await context.newPage();
  await second.goto(page.url());
  await connected(second);
  await expect(transcript(second)).toContainText("a long task");
  await expect(transcript(second)).toContainText("partial answer");
  provider.release();
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  await expect(second.getByRole("button", { name: "Send" })).toBeVisible();
});

test("the connection drops mid-turn: reconnects and replays, nothing lost or doubled", async ({ page, serve, provider }) => {
  // Chrome's offline mode leaves loopback sockets open, so the drop is made in the middle: every socket goes through
  // a pass-through route that the test can cut.
  const routes: { close: () => Promise<void> }[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    ws.connectToServer();
    routes.push(ws);
  });
  provider.push(stall("before the drop "));
  await pair(page, serve);
  await send(page, "go");
  await expect(transcript(page)).toContainText("before the drop");
  for (const ws of routes.splice(0)) await ws.close();
  await expect(page.getByRole("status").filter({ hasText: "Reconnecting" })).toBeVisible();
  provider.release();
  await expect(page.getByRole("status").filter({ hasText: "Reconnecting" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  await expect(transcript(page).getByText("before the drop")).toHaveCount(1);
});

test("theme: system light and dark, then Light and Dark from the palette", async ({ page, serve }) => {
  const theme = () => page.evaluate(() => document.documentElement.getAttribute("data-theme"));
  await page.emulateMedia({ colorScheme: "light" });
  await pair(page, serve);
  expect(await theme()).toBe("light");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(theme).toBe("dark");
  const choose = async (words: string) => {
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByRole("dialog", { name: "Go to anything" }).getByRole("combobox").fill(words);
    await page.keyboard.press("Enter");
  };
  await choose("light theme");
  await expect.poll(theme).toBe("light");
  await choose("dark theme");
  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(theme).toBe("dark");
  await page.reload();
  await expect.poll(theme).toBe("dark");
});

test("the outcome of a turn, with its evidence in place (no drawer)", async ({ page, serve, provider }) => {
  provider.push(calls(["w1", "write", { filePath: "e.txt", content: "e\n" }]), answer("changed a file"));
  await pair(page, serve);
  await setMode(page, "auto");
  await send(page, "change something");
  await expect(transcript(page)).toContainText("changed a file");
  const outcome = transcript(page).locator(".outcome");
  await expect(outcome.locator(".verdict")).toHaveText(/^Unchecked/);
  const evidence = transcript(page).locator(".outcome-evidence");
  await evidence.locator("summary").focus();
  await page.keyboard.press("Enter");
  await expect(evidence.locator("dl")).toContainText("e.txt");
  await expect(page.locator("aside.drawer")).toHaveCount(0);
});
