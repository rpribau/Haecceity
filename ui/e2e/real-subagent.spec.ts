// SA7c (SUBAGENTS.md §8.4): one `explore` child end to end on the real binary and the scripted provider: the model
// hands a search off, the child searches once and reports, the model answers; then a reload, where the child's rows
// come back from the session's `metadata.children` record. `explore` is not offered on the default Nemotron profile
// ([Q2]): the person's own config (a user layer) turns it on.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { answer, calls } from "./mock-provider";
import { expect, pair, send, test, transcript } from "./real-harness";

test.use({ serveOptions: { config: { subagents: { explore: "on" } } } });

test("an explore child end to end: its line, what came back, and its rows after a reload", async ({ page, serve, provider }) => {
  writeFileSync(join(serve.project, "notes.txt"), "hello\n");
  provider.push(
    calls(["t1", "task", { description: "find hello", prompt: "Find the word hello in this project and report where." }]),
    calls(["g1", "grep", { pattern: "hello" }]),
    answer("notes.txt:1 hello"),
    answer("It says hello."),
  );
  await pair(page, serve);
  await send(page, "where does it say hello?");
  await expect(transcript(page)).toContainText("It says hello.");
  // The child's request had the built-in read-only list and none of the parent's history.
  const child = provider.requests[1] as { tools?: { function: { name: string } }[]; messages: { role: string; content: string }[] };
  expect((child.tools ?? []).map((t) => t.function.name).sort()).toEqual(["glob", "grep", "list", "read"]);
  expect(JSON.stringify(child.messages)).not.toContain("where does it say hello?");

  const task = transcript(page).locator(".tool-row:has(> .subagent)");
  const head = task.locator(":scope > details:not(.subagent) > summary");
  const line = task.locator(":scope > details.subagent > summary");
  await expect(head).toHaveText("Handed offfind hellodone");
  await expect(line).toHaveText(/^explore1 call · read nothing · changed nothing2 steps · \d+ s · 0 tokens$/);
  await head.click();
  await expect(task.locator(".sa-caption")).toHaveText("What came back. The model read this and answered from it.");
  await expect(task.locator(".tool-body pre").first()).toHaveText("notes.txt:1 hello");
  await expect(task.locator(".outcome-fact")).toHaveText(["Readnothing", "Changednothing", /^Cost2 steps · 1 call · \d+ s · 0 tokens \(0 in, 0 out\)$/]);
  await line.click();
  await expect(task.locator(".subagent-rows .tool-row .act")).toHaveText([/^Searchedhello/]);

  // A reload after the turn: the history comes from the session file, where the child has only its record.
  await page.reload();
  await expect(transcript(page)).toContainText("It says hello.");
  await expect(line).toHaveText(/^explore1 call · read nothing · changed nothing2 steps · \d+ s · 0 tokens$/);
  await line.click();
  await expect(task.locator(".sub-call")).toHaveText(['Searched"hello"']);
  await expect(task.locator(".sa-kept")).toHaveText("Kept after the turn: what it called, not what each call returned.");
});

test("/task typed in the page: the child runs with no model decision, and the row says by you", async ({ page, serve, provider }) => {
  writeFileSync(join(serve.project, "notes.txt"), "hello\n");
  provider.push(calls(["g1", "grep", { pattern: "hello" }]), answer("notes.txt:1 hello"), answer("It is in the notes."));
  await pair(page, serve);
  // The page knows the subagents: `@` lists the built-in one.
  const box = page.getByRole("combobox", { name: "Message" });
  await box.fill("@");
  await expect(page.getByRole("listbox", { name: "Subagents and files" }).getByRole("option")).toHaveText([/^@explore .*built in$/]);
  await send(page, "/task where does it say hello?");
  await expect(transcript(page)).toContainText("It is in the notes.");
  // The first request is already the child's: its read-only list, and the brief the person typed.
  const child = provider.requests[0] as { tools?: { function: { name: string } }[]; messages: { role: string; content: string }[] };
  expect((child.tools ?? []).map((t) => t.function.name).sort()).toEqual(["glob", "grep", "list", "read"]);
  expect(JSON.stringify(child.messages)).toContain("where does it say hello?");

  const state = transcript(page).locator(".tool-row:has(> .subagent) > details:not(.subagent) > summary .tool-state");
  const heading = transcript(page).locator("h2.request .plain");
  await expect(state).toHaveText("done · by you");
  await expect(heading).toHaveText("/task where does it say hello?");

  // From the session file: what the person typed, never the engine's sentence for the model.
  await page.reload();
  await expect(transcript(page)).toContainText("It is in the notes.");
  // The same line as before the reload: a stored message keeps what was typed (`Message.typed`), no `@explore` added.
  await expect(heading).toHaveText("/task where does it say hello?");
  await expect(state).toHaveText("done · by you");
  await expect(transcript(page)).not.toContainText("answer from its report");
  await expect(page.locator(".band-title")).toHaveText("where does it say hello?");
});
