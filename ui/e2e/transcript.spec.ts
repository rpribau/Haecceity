// The transcript against the mock wire in a real browser: streaming, diff, reasoning, subagent, 5,000 messages, and
// hostile text under the server's CSP (no request leaves for a remote resource, no policy violation).
import { expect, test, type Page } from "@playwright/test";
import type { AgentEvent, Message, Verdict } from "../src/gen";
import { installMockWire, MOCK_DEFAULTS, type MockWireOptions } from "./mock-wire";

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
  await expect(sub.locator(":scope > summary")).toHaveText("Subagent explore: 1 call, done");
  await sub.locator(":scope > summary").click();
  await expect(sub.locator(".tool-row .act").first()).toHaveText("Searchedold");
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
