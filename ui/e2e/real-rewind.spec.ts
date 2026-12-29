// RW6 against the real binary: Edit puts a file back on the disk before the new words go; Try again takes the answer.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { answer, calls } from "./mock-provider";
import { editor, expect, pair, send, setMode, test, transcript } from "./real-harness";

const word = (page: Page, name: string, i = -1) => transcript(page).getByRole("button", { name, exact: true }).nth(i);

test("edit_and_resend_puts_a_file_back_on_disk", async ({ page, provider, serve }) => {
  const notes = join(serve.project, "notes.md");
  writeFileSync(notes, "as it was\n");
  provider.push(
    calls(["r1", "read", { filePath: "notes.md" }]),
    calls(["w1", "write", { filePath: "notes.md", content: "changed by the agent\n" }]),
    answer("Rewrote it."),
    answer("Left it alone."),
  );
  await pair(page, serve);
  await setMode(page, "accept edits");
  await send(page, "rewrite notes.md");
  await expect(transcript(page)).toContainText("Rewrote it.");
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  expect(readFileSync(notes, "utf8")).toBe("changed by the agent\n");

  await word(page, "Edit").click();
  await expect(editor(page)).toHaveValue("rewrite notes.md");
  await expect(page.locator(".rw-band")).toContainText("this message and its answer leave the chat, and 1 file goes back.");
  expect(readFileSync(notes, "utf8")).toBe("changed by the agent\n");
  await editor(page).fill("only read notes.md");
  await page.keyboard.press("Enter");

  await expect(transcript(page)).toContainText("Left it alone.");
  expect(readFileSync(notes, "utf8")).toBe("as it was\n");
  await expect(transcript(page)).not.toContainText("Rewrote it.");
  await expect(transcript(page).locator(".request-wrap")).toHaveCount(1);
  const last = JSON.stringify(provider.requests.at(-1));
  expect(last).toContain("only read notes.md");
  expect(last).not.toContain("Rewrote it.");
});

test("try_again_replaces_the_answer", async ({ page, provider, serve }) => {
  provider.push(answer("The first answer."), answer("The second answer."));
  await pair(page, serve);
  await send(page, "say something");
  await expect(transcript(page)).toContainText("The first answer.");
  await word(page, "Try again").click();
  await expect(transcript(page)).toContainText("The second answer.");
  await expect(transcript(page)).not.toContainText("The first answer.");
  await expect(transcript(page)).toContainText("Asked again. The first answer was replaced.");
  await expect(transcript(page).locator(".request-wrap")).toHaveCount(1);
  expect(JSON.stringify(provider.requests.at(-1))).not.toContain("The first answer.");
});

test("go back, redo, and branch keep to the engine's own count", async ({ page, provider, serve }) => {
  provider.push(answer("One."), answer("Two."));
  await pair(page, serve);
  await send(page, "first");
  await expect(transcript(page)).toContainText("One.");
  await send(page, "/status");
  await send(page, "second");
  await expect(transcript(page)).toContainText("Two.");
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  await word(page, "Go back").click();
  await expect(page.getByRole("dialog")).toContainText("Go back to before “second”");
  await page.getByRole("dialog").getByRole("button", { name: "Go back", exact: true }).click();
  await expect(transcript(page).locator(".rw-line")).toContainText("1 message and its answer is out of the chat.");
  await expect(transcript(page)).not.toContainText("Two.");
  await expect(editor(page)).toHaveValue("second");
  await transcript(page).getByRole("button", { name: "Redo" }).click();
  await expect(transcript(page)).toContainText("Two.");
  await expect(editor(page)).toHaveValue("");
  await word(page, "Branch from here", 0).click();
  await expect(transcript(page)).toContainText("up to here. Your files are as they are now, not as they were then.");
  await expect(transcript(page)).not.toContainText("Two.");
  await transcript(page).getByRole("button", { name: "Open that chat" }).click();
  await expect(transcript(page)).toContainText("Two.");
});

test.describe("with the rule edit: ask", () => {
  test.use({ serveOptions: { config: { permission: { edit: "ask" } } } });
  test("no file is put back, each is named with the reason, and nothing offers to force it", async ({ page, provider, serve }) => {
    const notes = join(serve.project, "notes.md");
    writeFileSync(notes, "as it was\n");
    provider.push(calls(["r1", "read", { filePath: "notes.md" }]), calls(["w1", "write", { filePath: "notes.md", content: "changed\n" }]), answer("Rewrote it."));
    await pair(page, serve);
    await send(page, "rewrite notes.md");
    await page.getByRole("button", { name: /^(Edit|Write) once$/ }).click();
    await expect(transcript(page)).toContainText("Rewrote it.");
    await word(page, "Go back").click();
    const sheet = page.getByRole("dialog");
    await expect(sheet).toContainText("Not put back (1)");
    await expect(sheet).toContainText("notes.md");
    await expect(sheet).toContainText("your own rules hold the agent back from this file");
    await expect(sheet.getByRole("checkbox")).toHaveCount(0);
    await sheet.getByRole("button", { name: "Go back", exact: true }).click();
    await expect(transcript(page).locator(".rw-line")).toContainText("0 files put back, 1 not.");
    expect(readFileSync(notes, "utf8")).toBe("changed\n");
  });
});
