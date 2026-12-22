// `hae serve` as a process (UI11; UI.md §11 rows 31, 39, 41, 51, 52): no key, yolo refused outside a git
// repository, a port in use, Ctrl+C saving sessions, the version line and `/licenses.txt`.
import { readFileSync } from "node:fs";
import { createServer } from "node:net";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { answer } from "./mock-provider";
import { expect, pair, runBinary, send, Serve, test, transcript } from "./real-harness";

const web = resolve(dirname(fileURLToPath(import.meta.url)), "../../crates/hae-serve/web");

// 0.3.1 FR4 (Q7): `hae serve` with no key now serves and opens the page on the set-up (real-setup.spec.ts); `--stdio`,
// which no person reads as a page, keeps failing as 0.3.0's `hae serve` did.
test("no config and no API key: --stdio says the variable on stderr, exit 1, no port", async ({ provider }) => {
  const serve = new Serve(provider);
  try {
    const env = { ...serve.env() };
    delete (env as Record<string, string | undefined>).HAE_CONFIG_CONTENT;
    const run = await runBinary(["serve", "--stdio"], { cwd: serve.project, env });
    expect(run.code).toBe(1);
    expect(run.stderr).toContain("NVIDIA_API_KEY");
    expect(run.stderr).not.toContain("Serving on");
    expect(run.stdout).toBe("");
  } finally {
    serve.remove();
  }
});

test("--yolo outside a git repository: exit 2 with the TUI's message", async ({ provider }) => {
  const serve = new Serve(provider, { noGit: true });
  try {
    const run = await runBinary(["serve", "--yolo"], { cwd: serve.project, env: serve.env() });
    expect(run.code).toBe(2);
    expect(run.stderr).toMatch(/^hae: .*git/m);
  } finally {
    serve.remove();
  }
});

test("--port N with N in use: exit 2 with the reason", async ({ provider }) => {
  const busy = createServer();
  await new Promise<void>((done) => busy.listen(0, "127.0.0.1", done));
  const port = (busy.address() as import("node:net").AddressInfo).port;
  const serve = new Serve(provider);
  try {
    const run = await runBinary(["serve", "--port", String(port)], { cwd: serve.project, env: serve.env() });
    expect(run.code).toBe(2);
    expect(run.stderr).toContain(`cannot listen on 127.0.0.1:${port}`);
  } finally {
    busy.close();
    serve.remove();
  }
});

test("--version names the web bundle; /licenses.txt has a notice for every bundled package", async ({ page, serve }) => {
  const build = JSON.parse(readFileSync(`${web}/BUILD.json`, "utf8")) as { sources_sha256: string };
  const version = await runBinary(["--version"], { cwd: serve.project, env: serve.env() });
  expect(version.stdout).toContain(`web UI ${build.sources_sha256.slice(0, 12)} (alpha), wire 1`);
  const list = JSON.parse(readFileSync(`${web}/THIRD-PARTY.json`, "utf8")) as { name: string; version: string }[];
  const response = await page.request.get(`${serve.url}/licenses.txt`);
  expect(response.status()).toBe(200);
  expect(response.headers()["content-type"]).toBe("text/plain; charset=utf-8");
  const text = await response.text();
  for (const entry of list) expect(text).toContain(`${entry.name} ${entry.version} (`);
});

test("Ctrl+C saves the session: the page loses the server; after a restart the session reopens", async ({
  page,
  serve,
  provider,
}) => {
  provider.push(answer("saved on stop"));
  await pair(page, serve);
  await send(page, "save this");
  await expect(transcript(page)).toContainText("saved on stop");
  expect(await serve.stop()).toBe(0);
  await expect(page.getByRole("status").filter({ hasText: "Reconnecting" })).toBeVisible();
  await serve.start();
  await pair(page, serve);
  await page.getByRole("navigation", { name: "Chats and places" }).getByRole("link", { name: /save this/ }).click();
  await expect(transcript(page)).toContainText("saved on stop");
});
