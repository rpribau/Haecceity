// map-SETTINGS P1 on the real binary: one model's numbers are saved from the page, read back from the settings file,
// and the next chat sends them; a provider's address asks first, and is not changed while a key is held. The home is a
// temporary one and the provider the scripted mock.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { answer } from "./mock-provider";
import { editor, expect, pair, send, test, transcript } from "./real-harness";

const MODEL = "nvidia/nemotron-3-ultra-550b-a55b";
const fileOf = (home: string) => JSON.parse(readFileSync(join(home, "config/hae/hae.jsonc"), "utf8")) as { models?: Record<string, Record<string, unknown>>; providers?: Record<string, Record<string, unknown>> };

async function section(page: Page, name: string) {
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name, exact: true }).click();
  await expect(page.locator("#set-h")).toHaveText(name);
}

test("P1: one model's window is saved and the next chat uses it; an address asks, and is refused while a key is held", async ({ page, serve, provider }) => {
  await pair(page, serve);
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();

  // One model's settings: choose the model, change two numbers, each saved by itself.
  await section(page, "Models");
  await page.locator(".st-more > summary").click();
  await page.getByRole("button", { name: "Choose a model" }).click();
  await page.getByRole("dialog", { name: "Choose a model to change" }).locator(".st-mpick", { hasText: MODEL }).click();
  const field = (id: string) => page.locator(`[data-row="tune-${id}"]`);
  for (const [id, value] of [
    ["context_window", "64000"],
    ["max_output_tokens", "4321"],
  ]) {
    await field(id!).locator("input").fill(value!);
    await field(id!).locator("input").press("Enter");
    await expect(field(id!).getByRole("status")).toContainText("Saved. New chats use it.");
  }
  expect(fileOf(serve.home).models?.[MODEL]).toEqual({ context_window: 64000, max_output_tokens: 4321 });
  await page.getByRole("button", { name: "‹ Models" }).click();
  await expect(page.locator('[data-row="models"]')).toContainText("How much it can read at once: 64,000 tokens");

  // The default provider's key is held (the harness's settings): its address is a fact, with why.
  await section(page, "Providers and keys");
  await page.getByRole("table", { name: "Providers" }).getByRole("button", { name: "NVIDIA", exact: true }).click();
  const address = page.locator('[data-row="base_url"]');
  await expect(address).toContainText("so its address is not changed from this page");
  await expect(address.getByRole("button", { name: "Change" })).toHaveCount(0);

  // A provider with no key: Change, the host's confirmation, and only then the file.
  await page.getByRole("button", { name: "‹ Providers and keys" }).click();
  await page.getByRole("table", { name: "Providers" }).getByRole("button", { name: "OpenAI", exact: true }).click();
  await address.getByRole("button", { name: "Change" }).click();
  await address.getByRole("textbox").pressSequentially("https://llm.lab.example/v1");
  await address.getByRole("button", { name: "Save" }).click();
  const sheet = page.getByRole("dialog");
  await expect(sheet).toContainText("will be sent to this address");
  expect(fileOf(serve.home).providers).toBeUndefined();
  const yes = sheet.locator(".detail-actions .btn-primary, .detail-actions .btn-danger");
  await expect(yes).toBeEnabled();
  await yes.click();
  await expect(address.getByRole("status")).toContainText("Saved. It applies the next time Haecceity starts.");
  expect(fileOf(serve.home).providers).toEqual({ openai: { base_url: "https://llm.lab.example/v1" } });

  // The next chat sends the model's longest answer.
  provider.push(answer("the next chat answers"));
  const before = page.url();
  await send(page, "/new");
  await expect.poll(() => page.url()).not.toBe(before);
  await send(page, "hi");
  await expect(transcript(page)).toContainText("the next chat answers");
  expect(provider.requests.at(-1)).toMatchObject({ max_tokens: 4321 });
});
