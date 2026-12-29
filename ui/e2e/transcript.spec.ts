// The transcript against the mock wire in a real browser: streaming, diff, reasoning, subagent, 5,000 messages, and
// hostile text under the server's CSP (no request leaves for a remote resource, no policy violation).
import { expect, test, type Page } from "@playwright/test";
import type { AgentEvent, Message, Verdict } from "../src/gen";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";
import { batchAsking, batchHistory, BRIEFS } from "./batch-fixtures";
import { AGENTS, finished, history, HOSTILE, personRunning, taskAsking } from "./subagent-fixtures";

async function open(page: Page, options: MockWireOptions) {
  await page.addInitScript(() => {
    (window as unknown as { violations: string[] }).violations = [];
    document.addEventListener("securitypolicyviolation", (e) =>
      (window as unknown as { violations: string[] }).violations.push(`${e.violatedDirective} ${e.blockedURI}`),
    );
  });
  const remote: string[] = [];
  page.on("request", (r) => {
    if (!r.url().startsWith("http://127.0.0.1:4173")) remote.push(r.url());
  });
  await installMockWire(page, options);
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  return remote;
}

async function violations(page: Page) {
  return page.evaluate(() => (window as unknown as { violations: string[] }).violations);
}

const main = (page: Page) => page.getByRole("main", { name: "Transcript" });

test("streamed text grows and ends as markdown", async ({ page }) => {
  const words = "Here is **the plan**: run `cargo test` and read the output.".split(" ");
  const script: AgentEvent[] = [
    { type: "turn_started" },
    ...words.map((w, i): AgentEvent => ({ type: "text_delta", text: (i ? " " : "") + w })),
    { type: "turn_finished", reason: { type: "completed" } },
  ];
  await open(page, { script, pace: 60 });
  await expect(main(page)).toContainText("Here is");
  await expect(main(page).locator("strong")).toHaveText("the plan");
  await expect(main(page).locator("code")).toHaveText("cargo test");
  await expect(main(page)).toContainText("read the output.");
  expect(await violations(page)).toEqual([]);
});

// WebKit makes the drawing surface of the last tile anew when the height of what scrolls changes: at every streamed line
// that was over 100 a second and 500 MB (docs/design/notes/perf-STREAM.md).
test("what scrolls grows in whole tiles while the page follows an answer, and ends at its text", async ({ page }) => {
  const script: AgentEvent[] = [
    { type: "turn_started" },
    ...Array.from({ length: 150 }, (_, i): AgentEvent => ({ type: "text_delta", text: `Paragraph ${i} of the answer.\n\n` })),
    { type: "turn_finished", reason: { type: "completed" } },
  ];
  await page.addInitScript(() => {
    const seen: { height: number; off: number; text: number; auto: boolean }[] = [];
    (window as unknown as { seen: typeof seen }).seen = seen;
    const look = () => {
      const open = document.querySelector(".msg-assistant.streaming")?.closest(".block");
      const main = document.querySelector<HTMLElement>("main.transcript");
      const column = main?.firstElementChild as HTMLElement | null | undefined;
      if (open && main && column && column.offsetHeight > main.clientHeight)
        seen.push({ height: main.scrollHeight, off: column.offsetHeight - main.clientHeight - main.scrollTop, text: column.offsetHeight, auto: getComputedStyle(open).contentVisibility === "auto" });
      setTimeout(look, 20);
    };
    look();
  });
  await open(page, { script, pace: 20 });
  await expect(main(page)).toContainText("Paragraph 149");
  await expect(main(page).locator(".streaming")).toHaveCount(0);
  const seen = await page.evaluate(() => (window as unknown as { seen: { height: number; off: number; text: number; auto: boolean }[] }).seen);
  expect(new Set(seen.map((s) => s.text)).size).toBeGreaterThan(20);
  expect(seen.filter((s) => s.height % 512)).toEqual([]);
  expect(seen.filter((s) => Math.abs(s.off) > 1)).toEqual([]);
  expect(seen.filter((s) => s.auto)).toEqual([]);
  // The end: nothing empty under the text, and the answer is a block like the others.
  const rest = () => main(page).evaluate((el) => el.scrollHeight - (el.firstElementChild as HTMLElement).offsetHeight);
  await expect.poll(rest).toBe(0);
  await expect(main(page).locator(".block-open")).toHaveCount(0);
});

test("a reader who leaves the end of a streamed answer stays there, with nothing empty below", async ({ page }) => {
  const script: AgentEvent[] = [
    { type: "turn_started" },
    ...Array.from({ length: 300 }, (_, i): AgentEvent => ({ type: "text_delta", text: `Paragraph ${i} of the answer.\n\n` })),
  ];
  await open(page, { script, pace: 20 });
  await expect(main(page)).toContainText("Paragraph 60");
  await main(page).hover();
  await page.mouse.wheel(0, -600);
  await expect(page.getByRole("button", { name: "Jump to latest" })).toBeVisible();
  const at = await main(page).evaluate((el) => el.scrollTop);
  await expect(main(page)).toContainText("Paragraph 120");
  expect(await main(page).evaluate((el) => el.scrollTop)).toBe(at);
  // Below the text stands the button's own line, as before, and nothing else.
  const below = await main(page).evaluate((el) => [el.scrollHeight - (el.firstElementChild as HTMLElement).offsetHeight, el.querySelector<HTMLElement>(".jump-latest")!.offsetHeight]);
  expect(below[0]).toBe(below[1]);
  await page.getByRole("button", { name: "Jump to latest" }).click();
  await expect.poll(() => main(page).evaluate((el) => (el.firstElementChild as HTMLElement).offsetHeight - el.clientHeight - el.scrollTop)).toBeLessThanOrEqual(1);
});

test("the motion stops while the window is hidden and goes on after", async ({ page }) => {
  const script: AgentEvent[] = [{ type: "turn_started" }, { type: "reasoning_delta", text: "check" }];
  await open(page, { script });
  const words = main(page).locator(".shimmer-host .verb");
  await expect(words).toHaveCSS("animation-play-state", "running");
  const show = (hidden: boolean) =>
    page.evaluate((hidden) => {
      Object.defineProperty(document, "hidden", { configurable: true, value: hidden });
      document.dispatchEvent(new Event("visibilitychange"));
    }, hidden);
  await show(true);
  await expect(words).toHaveCSS("animation-play-state", "paused");
  await show(false);
  await expect(words).toHaveCSS("animation-play-state", "running");
});

test("a diff, reasoning and a subagent's rows", async ({ page }) => {
  const diff = "--- a/lib.rs\n+++ b/lib.rs\n@@ -1 +1 @@\n-old line\n+new line\n";
  const script: AgentEvent[] = [
    { type: "turn_started" },
    { type: "reasoning_delta", text: "check the file\nthen edit" },
    { type: "tool_call_started", call: { id: "e1", name: "edit", arguments: '{"filePath":"lib.rs"}' } },
    { type: "tool_call_finished", call_id: "e1", title: "lib.rs", output: "ok", is_error: false, metadata: { diff } },
    { type: "tool_call_started", call: { id: "t1", name: "task", arguments: '{"description":"explore"}' } },
    { type: "subagent", parent_call_id: "t1", session_id: "ses_c", agent: "explore", event: { type: "tool_call_started", call: { id: "g1", name: "grep", arguments: '{"pattern":"old"}' } } },
    { type: "subagent", parent_call_id: "t1", session_id: "ses_c", agent: "explore", event: { type: "tool_call_finished", call_id: "g1", title: "old", output: "lib.rs:1", is_error: false } },
    { type: "tool_call_finished", call_id: "t1", title: "explore", output: "found it", is_error: false },
    { type: "turn_finished", reason: { type: "completed" } },
  ];
  await open(page, { script, pace: 20 });
  const thinking = main(page).locator("details.reasoning");
  await expect(thinking.locator("summary")).toHaveText("Thinking (2 lines)");
  await expect(thinking.locator("pre")).toBeHidden();
  await thinking.locator("summary").click();
  await expect(thinking.locator("pre")).toContainText("then edit");

  // the last edit opens with its diff
  const edit = main(page).locator(".tool-row").first();
  await expect(edit.locator(".verb").first()).toHaveText("Edited");
  await expect(edit.locator(".tool-counts")).toHaveText("+1 −1");
  await expect(edit.locator(".diff-add")).toBeVisible();
  await expect(edit.locator(".diff-add")).toContainText("new line");
  await expect(edit.locator(".diff-del")).toContainText("old line");
  await edit.locator("summary").first().click();
  await expect(edit.locator(".diff-add")).toBeHidden();

  const sub = main(page).locator("details.subagent");
  // SA7c: the task row is the hand-off; the child's line under it, its call list behind it
  await expect(main(page).locator(".tool-row:has(> .subagent) > details:not(.subagent) > summary")).toHaveText("Handed offexploredone");
  await expect(sub.locator(":scope > summary")).toHaveText("explore1 call");
  await sub.locator(":scope > summary").click();
  await expect(sub.locator(".tool-row .act").first()).toHaveText("Searchedold");
  expect(await violations(page)).toEqual([]);
});

test("child rows survive a reload after the turn", async ({ page, context }) => {
  await open(page, { script: finished(), pace: 10 });
  await expect(main(page)).toContainText("The wait is decided in next_delay.");
  const line = "explore12 calls · read 4 files · changed nothing7 steps · 41 s · 18.4k tokens";
  await expect(main(page).locator("details.subagent > summary")).toHaveText(line);
  // What came back: the report's body, then the record's facts
  const task = main(page).locator(".tool-row:has(> .subagent) > details:not(.subagent)");
  await task.locator("summary").click();
  await expect(task.locator(".sa-caption")).toHaveText("What came back. The model read this and answered from it.");
  await expect(task.locator(".tool-body pre")).toHaveText("src/retry.rs:40 next_delay computes the wait.\nsrc/client.rs:118 send_with_retry, the only caller.");
  await expect(task.locator(".outcome-fact").nth(2)).toHaveText("Cost7 steps · 12 calls · 41 s · 18.4k tokens (17.0k in, 1.4k out)");
  expect(await violations(page)).toEqual([]);
  // A reload after the turn: the server's snapshot holds the session file, where a child has only its record.
  const again = await context.newPage();
  await open(again, { snapshot: { history: history() } });
  await expect(main(again).locator("details.subagent > summary")).toHaveText(line);
  await main(again).locator("details.subagent > summary").click();
  await expect(main(again).locator(".sub-call")).toHaveText(["Searchedsrc/**/*.rs", 'Searched"fn next_delay"', "Readsrc/retry.rs", "Readsrc/client.rs"]);
  await expect(main(again).locator(".sa-kept")).toHaveText("Kept after the turn: what it called, not what each call returned.");
  expect(await violations(again)).toEqual([]);
});

test("a batch: a row per item, the rate limit as a status, one ask at its own item, then each item's result", async ({ page }) => {
  await open(page, { snapshot: { busy: true }, script: [...batchAsking(), { type: "error", message: "The provider limited requests: subagents now run one at a time in this chat." }], pace: 5 });
  const rows = main(page).locator(".work > .block > .tool-row > details:not(.subagent) > summary");
  await expect(rows.locator(".obj")).toHaveText(BRIEFS.map((b) => b.slice(0, 40)));
  await expect(rows.locator(".tool-state")).toHaveText(["done", "waits for you", "waits for you"]);
  await expect(page.locator(".status-line.state-warn")).toHaveText("The provider limited requests: subagents now run one at a time in this chat.");
  // the child's ask is under the second row and names it; the call's own waits, under the third
  const second = main(page).locator(".work > .block").nth(1);
  await expect(second.locator(".ask-from")).toHaveText(`From subagent explore“${BRIEFS[1].slice(0, 40)}”`);
  await expect(main(page).locator(".ask-permission")).toHaveCount(1);
  await expect(main(page).locator(".work > .block").nth(2).locator(".ask-queued")).toBeVisible();
  expect(await violations(page)).toEqual([]);
});

test("a finished batch after a reload: each item opens to its own report or error", async ({ page }) => {
  await open(page, { snapshot: { history: batchHistory() } });
  const tasks = main(page).locator(".work > .block > .tool-row > details:not(.subagent)");
  await expect(tasks.locator("summary .tool-state")).toHaveText(["done", "failed", "failed"]);
  for (const i of [0, 1, 2]) await tasks.nth(i).locator("summary").click();
  await expect(tasks.nth(0).locator("pre")).toContainText("src/retry.rs:40 next_delay computes the wait.");
  await expect(tasks.nth(1).locator("pre")).toHaveText("Subagent explore failed: the provider answered 502 Bad Gateway");
  await expect(tasks.nth(2).locator("pre")).toHaveText("task: 8 subagents already ran in this turn (the limit). Do the rest yourself.");
  await expect(main(page)).not.toContainText("<task ");
  expect(await violations(page)).toEqual([]);
});

test("a 5,000-message session opens fast and shows the newest", async ({ page }) => {
  const history: Message[] = Array.from({ length: 5000 }, (_, i) =>
    i % 2 ? { role: "assistant", content: `answer **${i}** with \`code\`` } : { role: "user", content: `question ${i}` },
  );
  const started = Date.now();
  await open(page, { snapshot: { history } });
  await expect(main(page)).toContainText("answer 4999 with");
  expect(Date.now() - started).toBeLessThan(10_000);
  await expect(main(page).locator(".block")).toHaveCount(200);
  await main(page).getByRole("button", { name: /Show 200 earlier/ }).click();
  await expect(main(page).locator(".block")).toHaveCount(400);
});

test("hostile text loads nothing and runs nothing under the CSP", async ({ page }) => {
  const text = [
    '<img src="https://evil.example/x.png" onerror="window.pwned=1"><script>window.pwned=1</script>',
    "![t](https://evil.example/t.gif) [x](javascript:window.pwned=1) [ok](https://example.com/)",
    "bidi ‮gnp.exe",
  ].join("\n\n");
  const remote = await open(page, {
    script: [
      { type: "text_delta", text },
      { type: "tool_call_started", call: { id: "c", name: "bash", arguments: '{"command":"echo"}' } },
      { type: "tool_call_finished", call_id: "c", title: "echo", output: '<img src=https://evil.example/o.png>\u001b[31m', is_error: false },
    ],
  });
  await expect(main(page)).toContainText("(link not opened: javascript:window.pwned=1)");
  await expect(main(page)).toContainText("\\u{202e}gnp.exe");
  await expect(main(page).locator("img, script, iframe")).toHaveCount(0);
  const link = main(page).getByRole("link", { name: "ok" });
  await expect(link).toHaveAttribute("rel", "noopener noreferrer");
  await expect(link).toHaveAttribute("target", "_blank");
  expect(await page.evaluate(() => (window as { pwned?: number }).pwned)).toBeUndefined();
  expect(remote).toEqual([]);
  expect(await violations(page)).toEqual([]);
});

const verdict: Verdict = {
  evidence: "checked",
  flags: ["outside_effect"],
  gaps: [],
  last_change: { seq: 4, step: 3, path: "crates/parser/src/lib.rs", program: null, exit: null },
  last_run: { seq: 6, step: 4, path: null, program: "cargo test -p parser", exit: { code: 0 } },
  check: null,
  changed_files: 1,
  flagged_paths: [],
  backoff_ms: 0,
  tool_timeout_ms: 0,
  wall_ms: 41000,
  summary: "edited 1 file; cargo test -p parser passed after it",
};

test("a turn reads Request → Work → Outcome, a failed read stays its own line, the evidence opens in place", async ({ page }) => {
  const script: AgentEvent[] = [
    { type: "turn_started" },
    { type: "tool_call_started", call: { id: "r1", name: "read", arguments: '{"filePath":"a.rs"}' } },
    { type: "tool_call_finished", call_id: "r1", title: "a.rs", output: "1 fn a()", is_error: false },
    { type: "tool_call_started", call: { id: "r2", name: "read", arguments: '{"filePath":"gone.rs"}' } },
    { type: "tool_call_finished", call_id: "r2", title: "gone.rs", output: "no such file", is_error: true },
    { type: "tool_call_started", call: { id: "g1", name: "grep", arguments: '{"pattern":"fn"}' } },
    { type: "tool_call_finished", call_id: "g1", title: "fn", output: "a.rs:1", is_error: false },
    { type: "tool_call_started", call: { id: "g2", name: "grep", arguments: '{"pattern":"reset"}' } },
    { type: "tool_call_finished", call_id: "g2", title: "reset", output: "", is_error: false },
    { type: "text_delta", text: "Done." },
    { type: "turn_verdict", verdict },
    { type: "turn_finished", reason: { type: "completed" } },
  ];
  await open(page, { snapshot: { history: [{ role: "user", content: "Find the reset" }] }, script, pace: 10 });
  await expect(main(page).getByRole("heading", { name: "You: Find the reset" })).toBeVisible();
  const work = main(page).locator(".work");
  await expect(work.locator(":scope > .block > .tool-row .act")).toHaveText(["Reada.rs", "Readgone.rsfailed"]);
  await expect(work.locator(".tool-failed")).toBeVisible();
  const group = work.locator("details.work-group > summary");
  await expect(group).toHaveText("Searched twice");
  await group.focus();
  await page.keyboard.press("Enter");
  await expect(work.locator("details.work-group .sub .verb")).toHaveText(["Searched", "Searched"]);

  await expect(main(page).locator(".outcome")).toContainText("Checked");
  await expect(main(page).locator(".outcome")).toContainText("edited 1 file; cargo test -p parser passed after it");
  const evidence = main(page).locator(".outcome-evidence");
  await expect(evidence.locator("dl")).toBeHidden();
  await evidence.locator("summary").focus();
  await page.keyboard.press("Enter");
  await expect(evidence.locator("dl")).toContainText("cargo test -p parser · exit 0");
  await expect(evidence.locator("dl")).toContainText("outside effect");
  await expect(page.locator("aside.drawer")).toHaveCount(0);
  expect(await violations(page)).toEqual([]);
});

test("the @ list completes a subagent's name; the typed line goes as the person's own message", async ({ page }) => {
  const sent: string[] = [];
  const hostile = { ...AGENTS[0]!, name: "zz", description: HOSTILE };
  await open(page, { subagents: [...AGENTS, hostile], onPrompt: (text) => (sent.push(text), personRunning()), pace: 10 });
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  const box = page.getByRole("combobox", { name: "Message" });
  const list = page.getByRole("listbox", { name: "Subagents and files" });
  await box.fill("@");
  await expect(list.locator(".menu-label")).toHaveText("Subagents: runs your message there");
  await expect(list.getByRole("option")).toHaveCount(3);
  await expect(list.getByRole("option").nth(0)).toContainText("configured, on small");
  await expect(list.getByRole("option").nth(1)).toContainText("built in");
  // a project file's text is text
  await expect(list.locator("b")).toHaveCount(0);
  await expect(list.getByRole("option").nth(2)).toContainText("<b>bold</b>");
  await box.press("ArrowDown");
  await expect(box).toHaveAttribute("aria-activedescendant", (await list.getByRole("option").nth(1).getAttribute("id"))!);
  // Enter completes and sends nothing: the person writes what to find
  await box.press("Enter");
  await expect(box).toHaveValue("@explore ");
  await expect(list).toHaveCount(0);
  expect(sent).toEqual([]);
  await box.pressSequentially("where is it parsed?");
  await box.press("Enter");
  await expect(main(page).locator("h2.request")).toContainText("@explore where is it parsed?");
  await expect(main(page).locator(".tool-state").first()).toHaveText("running · by you");
  expect(sent).toEqual(["@explore where is it parsed?"]);
  expect(await violations(page)).toEqual([]);
});

test("@name where a file has that name: the list says so and takes no key", async ({ page }) => {
  const sent: string[] = [];
  await open(page, { subagents: [{ ...AGENTS[1]!, file: true }], onPrompt: (text) => (sent.push(text), null), pace: 10 });
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  const box = page.getByRole("combobox", { name: "Message" });
  await box.fill("@explore which tests?");
  const note = "explore is a file here, so @explore points at it. To run the subagent: /task @explore …";
  await expect(page.locator(".sa-note")).toHaveText(note);
  await expect(box).toHaveAccessibleDescription(note);
  await page.getByRole("option").click();
  await expect(box).toHaveValue("@explore which tests?");
  await box.press("Escape");
  await expect(page.locator(".sa-note")).toHaveCount(0);
  await box.pressSequentially(" now");
  await expect(page.locator(".sa-note")).toHaveCount(0);
  await box.fill("");
  await box.pressSequentially("@explore x");
  await box.press("Enter");
  await expect.poll(() => sent).toEqual(["@explore x"]);
});

test("a `task` ask quotes the brief as text, says what is cut, and is answered (T70-003)", async ({ page }) => {
  await open(page, { snapshot: { history: [{ role: "user", content: "look at the README" }], busy: true }, script: taskAsking("Task"), pace: 5 });
  const ask = main(page).locator("section.ask");
  await expect(ask.locator(".ask-brief")).toContainText("\\n<b>Then</b> **stop**, \\u{202e}and");
  await expect(ask.locator(".ask-brief *")).toHaveCount(0);
  await expect(ask.locator(".ask-cut")).toHaveText("cut here: 180 more characters not shown");
  await ask.getByRole("button", { name: "Allow once" }).click();
  await expect(ask).toHaveCount(0);
});
