// AT5b against the real binary: a file of the project found by the engine, a picture pasted in the page and a folder's
// card, all in one message; what the model was sent; and a refusal in the engine's own words. The provider is the
// scripted one under the id `anthropic`, the only id whose models are given pictures.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { give, shot } from "./attach-fixtures";
import { answer } from "./mock-provider";
import { editor, expect, pair, Serve, test, transcript, watch } from "./real-harness";

test("a found file, a pasted picture and a folder reach the model; a file of secrets does not", async ({ page, provider }) => {
  const serve = new Serve(provider, { config: { model: "anthropic/claude-haiku-4-5" } });
  try {
    const providers = { anthropic: { dialect: "openai_chat", base_url: provider.url, api_key: "test-key" } };
    writeFileSync(join(serve.home, "config/hae/hae.jsonc"), JSON.stringify({ provider: { base_url: provider.url }, providers }));
    mkdirSync(join(serve.project, "panel"));
    writeFileSync(join(serve.project, "panel/row.ts"), "export const ROW_HEIGHT = 41;\n");
    writeFileSync(join(serve.project, "panel/wait.ts"), 'import { ROW_HEIGHT } from "./row";\n');
    await serve.start();
    provider.push(answer("Seen."));
    const seen = await watch(page, serve.url);
    await pair(page, serve);
    const plus = page.getByRole("button", { name: "Attach or use a snippet" });
    await plus.click();
    await page.getByRole("menuitem", { name: /^Files/ }).click();
    await page.getByRole("combobox", { name: /^Find a file/ }).fill("row.ts");
    await page.getByRole("option", { name: /panel\/row\.ts/ }).click();
    await page.keyboard.press("Escape");
    await plus.click();
    await page.getByRole("menuitem", { name: /^Folder/ }).click();
    await page.getByRole("option", { name: /^panel\// }).click();
    await expect(page.locator(".att-card")).toContainText("row.ts");
    await give(page, "paste", [shot("phone.png", 390, 844), { name: ".env", data: Buffer.from("TOKEN=not-a-real-one"), type: "" }]);
    const chips = page.locator(".att-chip .att-open");
    await expect(chips).toHaveCount(3);
    await expect(chips.nth(2)).toHaveText("phone.png 390 × 844");
    await expect(page.locator(".att-note")).toContainText(/^\.env was not attached: by its name it holds secrets/);
    await editor(page).fill("Why is the row cut off?");
    await editor(page).press("Enter");
    await expect(transcript(page)).toContainText("Seen.");
    await expect(chips).toHaveCount(0);
    await expect(transcript(page).locator(".att-pic img")).toHaveCount(1);
    await expect(transcript(page).getByRole("list", { name: "Attached" })).toContainText("panel/row.ts");
    const body = JSON.stringify(provider.requests[0]);
    expect(body).toContain("ROW_HEIGHT = 41");
    // The scripted provider speaks the OpenAI dialect, which carries no picture bytes: its numbered line is what goes.
    // The bytes on the Anthropic wire: crates/hae/tests/serve_e2e.rs.
    expect(body).toContain(String.raw`[picture 1: \"phone.png\", 390x844, image/png]`);
    expect(body).not.toContain("not-a-real-one");
    expect(seen.remote).toEqual([]);
    expect(await seen.violations()).toEqual([]);
  } finally {
    await serve.stop();
    serve.remove();
  }
});
