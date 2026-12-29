// PG1 against the real binary: a waiting message is changed in one window and removed in another, and the model gets
// only what is left, in its place.
import { answer, stall } from "./mock-provider";
import { connected, editor, expect, pair, send, test, transcript } from "./real-harness";

test("a queued message is edited and another removed, in every window, and the model gets what is left", async ({ page, context, provider, serve }) => {
  provider.push(stall("working on it"), answer("docs done"), answer("bob knows"));
  await pair(page, serve);
  await send(page, "first");
  await expect(transcript(page)).toContainText("working on it");
  for (const text of ["update the docs", "tell bob", "tell bob"]) await send(page, text);
  const queue = page.getByRole("list", { name: "Queued prompts" });
  await expect(queue.getByRole("listitem")).toHaveCount(3);
  await expect(page).toHaveURL(/session=ses_/);
  const second = await context.newPage();
  await second.goto(page.url());
  await connected(second);
  const there = second.getByRole("list", { name: "Queued prompts" });
  await expect(there.getByRole("listitem")).toHaveCount(3);

  await queue.getByRole("button", { name: "Edit “update the docs”" }).click();
  const field = page.getByRole("textbox", { name: "Your waiting message" });
  await expect(field).toBeFocused();
  await field.fill("update the docs, and the changelog");
  await field.press("Enter");
  await expect(there.getByRole("listitem").first()).toContainText("update the docs, and the changelog");
  await there.getByRole("button", { name: "Remove “tell bob” from the queue" }).last().click();
  for (const list of [queue, there]) await expect(list.getByRole("listitem")).toHaveText([/update the docs, and the changelog/, /tell bob/]);

  // Esc in the field stops nothing.
  await queue.getByRole("button", { name: "Edit “tell bob”" }).click();
  await field.press("Escape");
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(transcript(page)).toContainText("bob knows");
  await expect(queue).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  await expect(editor(page)).toHaveValue("");
  const said = provider.requests.map((r) => JSON.stringify(r));
  expect(said).toHaveLength(3);
  expect(said[1]).toContain("update the docs, and the changelog");
  expect(said[1]).not.toContain("tell bob");
  expect(said[2]!.split("tell bob")).toHaveLength(2);
});
