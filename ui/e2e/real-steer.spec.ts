// AT5b against the real binary: Steer stops the reply that is streaming and the same turn goes on with the person's
// words; Queue waits for the turn's end.
import { answer, stall } from "./mock-provider";
import { editor, expect, pair, send, test, transcript } from "./real-harness";

test("steer redirects the running turn and queue follows it", async ({ page, provider, serve }) => {
  provider.push(stall("I will rewrite the whole panel"), answer("Only the message, then."), answer("Tests pass."));
  await pair(page, serve);
  await send(page, "Fix the retry message");
  await expect(transcript(page)).toContainText("I will rewrite the whole panel");
  await editor(page).fill("Then run the tests");
  await page.getByRole("button", { name: "Queue" }).click();
  await expect(page.getByRole("list", { name: "Queued prompts" })).toContainText("Then run the tests");
  await editor(page).fill("Leave the buttons alone");
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(transcript(page)).toContainText("Only the message, then.");
  await expect(transcript(page).locator(".att-steer")).toContainText("Leave the buttons alone");
  await expect(transcript(page)).toContainText("Tests pass.");
  expect(JSON.stringify(provider.requests[1])).toContain("Leave the buttons alone");
  expect(JSON.stringify(provider.requests[1])).not.toContain("Then run the tests");
  expect(JSON.stringify(provider.requests[2])).toContain("Then run the tests");
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
});
