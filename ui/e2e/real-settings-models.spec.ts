// ST6a on the real binary (SETTINGS-UI.md §9.1): thinking for new chats writes its two keys in one change, and the
// model sheet lists a model from the provider's own list (the scripted mock provider's `GET /models`, no real
// provider) and saves it as the model for new chats. The person's settings file is read back after each.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { editor, expect, pair, test } from "./real-harness";

const fileOf = (home: string) => JSON.parse(readFileSync(join(home, "config/hae/hae.jsonc"), "utf8")) as Record<string, unknown>;
const DEFAULT = "nvidia/nemotron-3-ultra-550b-a55b";

async function models(page: Page) {
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "At a glance" })).toBeVisible();
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Models", exact: true }).click();
}

test("thinking for new chats, then a model from the provider's own list, each written to your settings file", async ({ page, serve, provider }) => {
  provider.models.push("acme/live-chat-1");
  await pair(page, serve);
  await models(page);

  // A level: both keys of the model for new chats, in one change.
  const thinking = page.locator('[data-row="thinking"]');
  await thinking.getByRole("radio", { name: "Low" }).click();
  await expect(thinking.getByRole("status")).toContainText("Saved. New chats use it.");
  expect((fileOf(serve.home).models as Record<string, unknown>)[DEFAULT]).toEqual({ enable_thinking: true, reasoning_budget: 1024 });
  await expect(thinking.getByRole("radio", { name: "Low" })).toHaveAttribute("aria-checked", "true");
  // Automatic removes both keys again.
  await thinking.getByRole("radio", { name: "Automatic" }).click();
  await expect(thinking.getByRole("radio", { name: "Automatic" })).toHaveAttribute("aria-checked", "true");
  const left = (fileOf(serve.home).models as Record<string, Record<string, unknown>> | undefined)?.[DEFAULT] ?? {};
  expect(left.enable_thinking).toBeUndefined();
  expect(left.reasoning_budget).toBeUndefined();

  // The model sheet: the provider's live list, a model Haecceity has not measured, saved by its id.
  await page.locator('[data-row="model"]').getByRole("button", { name: /nemotron/ }).click();
  const sheet = page.getByRole("dialog", { name: "Model for new chats" });
  await expect(sheet).toContainText(/Asked .* for its list just now\./);
  await sheet.getByRole("button", { name: /live-chat-1/ }).first().click();
  await expect(sheet).toBeHidden();
  await expect(page.locator('[data-row="model"]').getByRole("status")).toContainText("Haecceity has not measured this model");
  const file = fileOf(serve.home);
  expect(file.model).toBe("acme/live-chat-1");
  expect(JSON.stringify(file)).toContain(provider.url); // what the file held is kept
});
