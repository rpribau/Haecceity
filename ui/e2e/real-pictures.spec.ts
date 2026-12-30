// AT5c against the real binary: a picture the agent read and one the person named, drawn from `blob/get`, and drawn
// again after the page is loaded anew. The provider is the scripted one under the id `anthropic`, the only id whose
// models are given pictures.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { answer, calls } from "./mock-provider";
import { png } from "./picture-fixtures";
import { connected, expect, pair, send, Serve, test, transcript, watch } from "./real-harness";

test("pictures of a read and of a message show, from the page's own origin, and again after a reload", async ({ page, provider }) => {
  const serve = new Serve(provider, { config: { model: "anthropic/claude-haiku-4-5" } });
  try {
    const providers = { anthropic: { dialect: "openai_chat", base_url: provider.url, api_key: "test-key" } };
    writeFileSync(join(serve.home, "config/hae/hae.jsonc"), JSON.stringify({ provider: { base_url: provider.url }, providers }));
    mkdirSync(join(serve.project, "shots"));
    writeFileSync(join(serve.project, "shots/phone.png"), png(390, 844));
    writeFileSync(join(serve.project, "shots/wide.png"), png(1280, 720, [232, 238, 244]));
    await serve.start();
    provider.push(calls(["r1", "read", { filePath: "shots/phone.png" }]), answer("The title is clear."));
    const seen = await watch(page, serve.url);
    await pair(page, serve);
    await send(page, "Compare it with @shots/wide.png");
    await expect(transcript(page)).toContainText("The title is clear.");
    const shapes = () =>
      transcript(page)
        .locator(".att-pic img")
        .evaluateAll((all) => (all as HTMLImageElement[]).map((i) => [i.alt, i.naturalWidth, i.naturalHeight, i.src.slice(0, 22)]));
    const both = [
      ["wide.png", 1280, 720, "data:image/png;base64,"],
      ["phone.png", 390, 844, "data:image/png;base64,"],
    ];
    await expect.poll(shapes).toEqual(both);
    await page.reload();
    await connected(page);
    await expect.poll(shapes).toEqual(both);
    await expect(transcript(page).getByRole("heading", { name: /^You: Compare it with @shots\/wide\.png/ })).toBeVisible();
    await transcript(page).locator(".att-pic").nth(1).click();
    await expect(page.getByRole("dialog", { name: "Picture phone.png" }).locator("img")).toBeVisible();
    expect(seen.remote).toEqual([]);
    expect(await seen.violations()).toEqual([]);
  } finally {
    await serve.stop();
    serve.remove();
  }
});
