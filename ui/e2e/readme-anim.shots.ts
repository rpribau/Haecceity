// The frames of docs/assets/web-turn.png (an animated PNG): one scripted turn of the web UI on the mock wire, a
// screenshot every FRAME_MS. Frames go to $HAE_FRAMES_DIR; docs/assets/tools/frames_to_apng.py joins them.
// Not part of the suite (`*.shots.ts`); commands in docs/assets/README.md.
import { expect, test } from "@playwright/test";
import { mkdirSync } from "node:fs";
import type { AgentEvent, Message } from "../src/gen";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

const DIR = process.env.HAE_FRAMES_DIR ?? "";
const FRAME_MS = 700;
const diff =
  "--- a/crates/billing/src/export.rs\n+++ b/crates/billing/src/export.rs\n@@ -61,7 +61,11 @@ pub fn export_csv(account: &Account) -> Result<Csv> {\n" +
  "-    let invoices = store.all_invoices(account.id)?;\n-    write_all(&invoices)\n" +
  "+    let mut csv = Csv::new();\n+    for page in store.invoice_pages(account.id, PAGE_SIZE) {\n+        csv.append(&page?)?;\n+    }\n+    Ok(csv)\n }\n";
const asked: Message[] = [{ role: "user", content: "The invoice export times out for accounts with more than 50,000 invoices. Find out why and fix it." }];
const call = (id: string, name: string, args: object): AgentEvent => ({ type: "tool_call_started", call: { id, name, arguments: JSON.stringify(args) } });
const done = (id: string, title: string, output: string, metadata?: { diff: string }): AgentEvent => ({
  type: "tool_call_finished", call_id: id, title, output, is_error: false, ...(metadata ? { metadata } : {}),
});
const script: AgentEvent[] = [
  { type: "turn_started" },
  { type: "text_delta", text: "`export_csv` reads all of an account's invoices into memory before it writes a row, so a large account runs out of time before the first row is out. I'll confirm in the code.\n" },
  call("r1", "read", { filePath: "crates/billing/src/export.rs" }),
  done("r1", "crates/billing/src/export.rs", "1 use crate::store::Store;"),
  call("g1", "grep", { pattern: "all_invoices" }),
  done("g1", "all_invoices", "4 matches"),
  call("e1", "edit", { filePath: "crates/billing/src/export.rs" }),
  done("e1", "crates/billing/src/export.rs", "edited", { diff }),
  call("b1", "bash", { command: "cargo test -p billing" }),
  { type: "text_delta", text: "\n\nThe export now writes the CSV one page of invoices at a time, so memory and time grow with the page, not the account. " },
  done("b1", "cargo test -p billing", "test result: ok. 58 passed"),
  { type: "text_delta", text: "The existing tests pass, including `export_matches_the_report`.\n" },
  {
    type: "turn_verdict",
    verdict: {
      evidence: "checked", flags: [], gaps: [],
      last_change: { seq: 9, step: 3, path: "crates/billing/src/export.rs", program: null, exit: null },
      last_run: { seq: 11, step: 4, path: null, program: "cargo test -p billing", exit: { code: 0 } },
      check: null, changed_files: 1, flagged_paths: [], backoff_ms: 0, tool_timeout_ms: 0, wall_ms: 52000,
      summary: "edited 1 file; cargo test -p billing passed after the last edit",
    },
  },
  { type: "turn_finished", reason: { type: "completed" } },
];

test("one turn, frame by frame", async ({ page }) => {
  test.skip(!DIR, "set HAE_FRAMES_DIR");
  mkdirSync(DIR, { recursive: true });
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1100, height: 680 });
  await installMockWire(page, { project: { root: "/work/billing", name: "billing" }, snapshot: { history: asked }, script, pace: FRAME_MS * 0.9 });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  const main = page.getByRole("main", { name: "Transcript" });
  for (let i = 0; i < script.length + 1; i++) {
    await page.mouse.move(0, 0);
    await page.screenshot({ path: `${DIR}/${String(i).padStart(2, "0")}.png`, animations: "disabled", caret: "hide" });
    await page.waitForTimeout(FRAME_MS);
  }
  await expect(main.locator(".verdict")).toBeVisible();
});

// The guided first run, from the empty page to a first answer: one picture per step, joined with a longer delay
// (docs/assets/README.md). The set-up's host is the pretend one of e2e/setup-fixtures.ts; the key is not a key.
const answer: AgentEvent[] = [
  call("r1", "read", { filePath: "crates/billing/src/export.rs" }),
  done("r1", "crates/billing/src/export.rs", "1 use crate::store::Store;"),
  { type: "text_delta", text: "`export_csv` writes an account's invoices as CSV, one page of them at a time, " },
  { type: "text_delta", text: "so a large account does not have to fit in memory." },
  { type: "turn_finished", reason: { type: "completed" } },
];

test("the first run, step by step", async ({ page }) => {
  test.skip(!DIR, "set HAE_FRAMES_DIR");
  const out = `${DIR}/first-run`;
  mkdirSync(out, { recursive: true });
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1100, height: 720 });
  // The mock's own reply to a prompt is an echo; with this pace it never arrives, and the answer above is emitted instead.
  const mock = await installMockWire(page, { project: { root: "/work/billing", name: "billing" }, setup: { ready: "none", check: "ok", reading: "done" }, pace: 3_600_000 });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  let n = 0;
  const frame = async () => {
    await page.mouse.move(0, 0);
    await page.waitForTimeout(400); // past the buttons' colour transition
    await page.screenshot({ path: `${out}/${String(n++).padStart(2, "0")}.png`, animations: "disabled", caret: "hide" });
  };
  const h2 = page.locator(".setup h2");
  await expect(page.locator(".setup-row").first()).toBeVisible();
  await frame();
  await page.locator(".setup-row", { hasText: "NVIDIA" }).click();
  await expect(h2).toHaveText("A key for NVIDIA");
  await page.locator("#setup-key").fill("not-a-real-key-000000");
  await frame();
  await page.keyboard.press("Enter");
  await expect(h2).toHaveText(/^Check this key with /);
  await frame();
  await page.getByRole("button", { name: /^Check/ }).click();
  await expect(h2).toHaveText("Choose a model · NVIDIA");
  await page.getByRole("radio", { name: "nvidia/nemotron-3-ultra-550b-a55b" }).click();
  await frame();
  await page.getByRole("searchbox", { name: /Filter the models/ }).press("Enter");
  await expect(h2).toHaveText("Ready");
  await frame();
  await page.getByRole("button", { name: /Start the first chat/ }).click();
  const box = page.getByRole("combobox", { name: "Message" });
  await box.fill("What does export_csv do?");
  await frame();
  await box.press("Enter");
  await expect(page.getByRole("main", { name: "Transcript" }).locator("article")).toBeVisible();
  const slot = [...mock.slots.keys()].at(-1)!;
  for (const event of answer) {
    mock.emit(slot, event);
    await frame();
  }
  await expect(page.getByRole("main", { name: "Transcript" })).toContainText("fit in memory.");
});
