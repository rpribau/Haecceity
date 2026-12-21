// The browser rows of UI.md §9.2 against the real binary (UI11), and §11 rows 42 and 49: hostile model text under
// the real CSP (nothing runs, nothing is fetched, no violation), no request leaves the origin, another origin's page
// cannot open the socket, pair or frame the app (and no credential exists to leak), `localhost` is refused with the
// canonical address, and planted secrets never reach a frame or a body.
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { request } from "node:http";
import { answer, calls } from "./mock-provider";
import { expect, pair, send, setMode, test, transcript, watch } from "./real-harness";

test("hostile model text loads nothing and runs nothing under the server's CSP", async ({ page, serve, provider }) => {
  const hostile = [
    '<img src="https://evil.example/x.png" onerror="window.pwned=1"><script>window.pwned=1</script>',
    "![t](https://evil.example/t.gif) [x](javascript:window.pwned=1) [ok](https://example.com/)",
    "bidi ‮gnp.exe",
  ].join("\n\n");
  provider.push(
    calls(["b1", "bash", { command: "printf '<img src=https://evil.example/o.png>'" }]),
    answer(hostile),
  );
  const seen = await watch(page, serve.url);
  await pair(page, serve);
  await setMode(page, "auto");
  await send(page, "be hostile");
  // auto mode still asks about this command (hae's guard): a person allows it
  const ask = transcript(page).locator("section.ask").getByRole("button", { name: "Run once" });
  await ask.click();
  await expect(transcript(page)).toContainText("(link not opened: javascript:window.pwned=1)");
  await expect(transcript(page)).toContainText("\\u{202e}gnp.exe");
  await expect(transcript(page).locator("img, script, iframe")).toHaveCount(0);
  expect(await page.evaluate(() => (window as { pwned?: number }).pwned)).toBeUndefined();
  expect(seen.remote).toEqual([]);
  expect(await seen.violations()).toEqual([]);
});

test("another origin's page cannot open the socket, pair or frame the app; no cookie exists", async ({
  page,
  context,
  serve,
}) => {
  const target = serve.url;
  const heard: string[] = [];
  const evil = createServer((req, res) => {
    heard.push(`${req.url} cookie=${req.headers.cookie ?? ""}`);
    if (req.url === "/report") {
      let body = "";
      req.on("data", (c) => (body += c));
      req.on("end", () => res.end());
      return;
    }
    res.writeHead(200, { "content-type": "text/html" });
    res.end(`<!doctype html><title>evil</title><body>
<iframe id="f" src="${target}/"></iframe>
<script>
const out = {};
const ws = new WebSocket("${target.replace("http:", "ws:")}/ws");
ws.onopen = () => { out.ws = "open"; };
ws.onerror = () => { out.ws = out.ws || "error"; };
ws.onclose = () => { out.ws = out.ws || "closed"; };
fetch("${target}/pair", { method: "POST", headers: { "content-type": "application/json" }, body: '{"secret":"x"}', credentials: "include" })
  .then((r) => { out.pair = "status " + r.status; }, () => { out.pair = "refused"; });
window.out = out;
</script></body>`);
  });
  await new Promise<void>((resolve) => evil.listen(0, "127.0.0.1", resolve));
  const evilUrl = `http://127.0.0.1:${(evil.address() as AddressInfo).port}`;
  try {
    await pair(page, serve); // the browser holds a pairing: the attack has something to try to ride on
    const attacker = await context.newPage();
    await attacker.goto(`${evilUrl}/evil.html`);
    await expect.poll(() => attacker.evaluate(() => (window as unknown as { out: { ws?: string } }).out.ws)).toBeTruthy();
    const out = await attacker.evaluate(() => (window as unknown as { out: Record<string, string> }).out);
    expect(out.ws).not.toBe("open");
    await expect.poll(() => attacker.evaluate(() => (window as unknown as { out: { pair?: string } }).out.pair)).toBe("refused");
    // The frame never shows the app (frame-ancestors 'none'; X-Frame-Options DENY).
    const framed = attacker.frames().find((f) => f !== attacker.mainFrame());
    expect(framed).toBeTruthy();
    expect(await framed!.locator("form[aria-label='Composer']").count()).toBe(0);
    expect(await context.cookies(serve.url)).toEqual([]);
    expect(heard.every((line) => line.endsWith("cookie="))).toBe(true);
  } finally {
    evil.closeAllConnections();
    await new Promise<void>((resolve) => evil.close(() => resolve()));
  }
});

test("http://localhost:PORT is refused with the canonical address; the printed link works", async ({ page, serve }) => {
  const status = await new Promise<{ code: number; body: string }>((resolve, reject) => {
    const req = request({ host: "127.0.0.1", port: serve.port, path: "/", headers: { host: `localhost:${serve.port}` } }, (res) => {
      let body = "";
      res.on("data", (c) => (body += c));
      res.on("end", () => resolve({ code: res.statusCode ?? 0, body }));
    });
    req.on("error", reject);
    req.end();
  });
  expect(status).toEqual({ code: 421, body: `open http://127.0.0.1:${serve.port}\n` });
  await pair(page, serve);
});

const KEY = "nvapi-PLANTED-E2E-KEY-0123456789";
const HEADER = "hdr-PLANTED-E2E-VALUE-0123456789";
const ENV = "env-PLANTED-E2E-VALUE-0123456789";

test.describe("planted secrets", () => {
  test.use({
    serveOptions: {
      config: { provider: { api_key: KEY, headers: { "X-Planted": "{env:PLANTED_HDR}" } } },
      env: { PLANTED_ENV: ENV, PLANTED_HDR: HEADER },
      project: { mcp: { proj: { type: "local", command: ["true"], environment: { TOKEN: "{env:PLANTED_ENV}" } } } },
    },
  });

  test("never reach a WebSocket frame or a response body", async ({ page, serve, provider }) => {
    provider.push(answer("a turn"));
    const seen: string[] = [];
    page.on("websocket", (ws) => {
      ws.on("framereceived", (f) => seen.push(String(f.payload)));
      ws.on("framesent", (f) => seen.push(String(f.payload)));
    });
    page.on("response", async (r) => {
      try {
        seen.push(await r.text());
      } catch {
        // a body that is not text
      }
    });
    await pair(page, serve);
    for (const command of ["/config", "/doctor", "/status", "/mcp"]) {
      await send(page, command);
    }
    await send(page, "a turn please");
    await expect(transcript(page)).toContainText("a turn");
    const all = seen.join("\n");
    for (const secret of [KEY, HEADER, ENV]) expect(all).not.toContain(secret);
  });
});

