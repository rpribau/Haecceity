// AT7w against the real binary: the agent proposes a prompt snippet and the person saves it; the file it becomes; the
// same snippet chosen from the + and typed as /name; one made in the page, and what the engine refuses there.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { answer, calls } from "./mock-provider";
import { editor, expect, pair, send, test, transcript } from "./real-harness";

const TEXT = "Review the staged changes. Bugs first.\nPay attention to: $ARGUMENTS";

test("proposed by the agent, saved by the person, sent as /name; made and refused in the page", async ({ page, serve, provider }) => {
  const file = (name: string) => join(serve.home, "config/hae/snippets", `${name}.md`);
  const proposal = { name: "review-staged", description: "Review the staged changes", text: TEXT };
  provider.push(calls(["s1", "snippet", proposal]), answer("Not saved, then."), calls(["s2", "snippet", proposal]), answer("Saved it."), answer("Reviewed."));
  await pair(page, serve);
  const card = transcript(page).locator("section.ask");
  await send(page, "Save my review prompt");
  await expect(card.locator("pre")).toHaveText(TEXT);
  await expect(card).toContainText("The agent wrote this. When you send it with /review-staged");
  await card.getByRole("button", { name: "Don't save" }).click();
  await expect(transcript(page)).toContainText("Not saved, then.");
  expect(existsSync(file("review-staged"))).toBe(false);
  expect(JSON.stringify(provider.requests.at(-1))).toContain("The person did not save it.");
  await send(page, "Now save it");
  await card.getByRole("button", { name: "Save snippet" }).click();
  await expect(transcript(page)).toContainText("Saved it.");
  await expect(transcript(page).locator(".tool-row").last()).toContainText("saved by you");
  expect(readFileSync(file("review-staged"), "utf8")).toMatch(/made_by: model[\s\S]*Pay attention to: \$ARGUMENTS/);

  await page.getByRole("button", { name: "Attach or use a snippet" }).click();
  await page.getByRole("menuitem", { name: /^\/review-staged/ }).click();
  await expect(editor(page)).toHaveValue("Review the staged changes. Bugs first.\nPay attention to: ");
  expect(provider.requests).toHaveLength(4); // choosing it sent nothing
  await editor(page).fill("");
  await send(page, "/review-staged the parser");
  await expect(transcript(page)).toContainText("Reviewed.");
  expect(JSON.stringify(provider.requests.at(-1))).toContain(String.raw`Bugs first.\nPay attention to: the parser`);

  await send(page, "/snippet");
  await page.getByRole("dialog", { name: "Prompt snippets" }).getByRole("button", { name: "New snippet" }).click();
  const sheet = page.getByRole("dialog", { name: "New snippet" });
  const [name, description, text] = ["Name", "Description", "Text"].map((n) => sheet.getByRole("textbox", { name: n }));
  const alert = sheet.getByRole("alert");
  const save = async (words: [string, string]) => {
    await name!.fill(words[0]);
    await text!.fill(words[1]);
    await sheet.getByRole("button", { name: "Save snippet" }).click();
  };
  await save(["help", "Say what you can do."]);
  await expect(alert).toHaveText("/help is already a command. Choose another name.");
  await expect(name!).toBeFocused();
  await save(["polish", "Fix what sounds\u202e wrong"]);
  await expect(alert).toContainText("invisible character (U+202E)");
  await expect(text!).toBeFocused();
  await save(["polish", "Call it with nvapi-EXAMPLE0not0a0key"]);
  await expect(alert).toContainText("looks like a key");
  await save(["review-staged", "Mine now."]);
  await expect(alert).toContainText("You already have /review-staged.");
  await description!.fill('Say "it" -- plainly');
  await save(["polish", "--replace is a word here.\n\nFix what sounds wrong."]);
  await expect(sheet).toHaveCount(0);
  const kept = readFileSync(file("polish"), "utf8");
  expect(kept).toContain("made_by: person");
  expect(kept).toContain("--replace is a word here.\n\nFix what sounds wrong.");
  const list = page.getByRole("dialog", { name: "Prompt snippets" });
  await expect(list.getByRole("listitem")).toContainText(['/polishSay "it" -- plainlymade by you', "made by the agent"]);
  await list.getByRole("button", { name: "Delete /polish" }).click();
  await list.getByRole("button", { name: "Delete /polish" }).click();
  await expect(list.getByRole("listitem")).toHaveCount(1);
  expect(readdirSync(join(serve.home, "config/hae/snippets")).filter((f) => f.endsWith(".md"))).toEqual(["review-staged.md"]);
});
