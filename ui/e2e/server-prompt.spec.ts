// 0.3.2 MP1 (V0.3.2-PART-B.md §5.2) in a real browser: choose a server's prompt in the `/` list, read what the server
// wrote, cancel it and get the line back, then send it and open the text that went.
import { AxeBuilder } from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { attachOptions, serverOffers, serverPromptAsk } from "./attach-fixtures";
import { installMockWire, MOCK_DEFAULTS } from "./mock-wire";

test("choose, cancel, send and open a server's prompt", async ({ page }) => {
  const mock = await installMockWire(page, { ...attachOptions({}), serverPrompt: serverPromptAsk(80), pace: 5 });
  await page.goto(`/#pair=${MOCK_DEFAULTS.secret}`);
  await expect(page.locator(".shell")).toHaveAttribute("data-connection", "ready");
  const editor = page.getByRole("combobox", { name: "Message" });
  const card = page.locator("section.ask");
  serverOffers.forEach((e) => mock.emit("s1", e));
  await editor.fill("/lin");
  const row = page.getByRole("option", { name: /linear:triage/ });
  await expect(row).toContainText("<issue> [note]");
  await expect(row.locator(".chip")).toHaveText("linear");
  await row.click();
  await expect(editor).toHaveValue("/linear:triage ");
  await editor.fill("/linear:triage ABC-12");
  await page.keyboard.press("Enter");
  const send = card.getByRole("button", { name: "Send" });
  await expect(send).toBeDisabled(); // its end was not on screen
  await expect(card).toContainText("82 lines, more below: scroll to the end to send it.");
  expect((await new AxeBuilder({ page }).include("section.ask").analyze()).violations).toEqual([]);
  await card.getByRole("button", { name: "Cancel" }).click();
  await expect(card).toHaveCount(0);
  await expect(page.locator(".request")).toHaveCount(0);
  await expect(page.getByText("Nothing was sent.")).toBeVisible();
  await expect(editor).toHaveValue("/linear:triage ABC-12");
  await editor.press("Enter");
  await card.locator("pre").evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await send.click();
  await expect(card).toHaveCount(0);
  await expect(page.locator(".request .plain")).toHaveText("/linear:triage ABC-12");
  const from = page.locator("details.from-server");
  await expect(from.locator("pre")).toBeHidden();
  await from.getByText('from the server "linear" · 82 lines').click();
  await expect(from.locator("pre")).toContainText("Step 80: read issue ABC-12.");
});
