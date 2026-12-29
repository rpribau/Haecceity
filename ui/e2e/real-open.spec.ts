// T113-002 against the real binary: `hae serve --open` hands its opener a file and not the pairing link, and that file,
// opened in the browser, pairs the page. The opener is this test's own (HAE_TEST_OPENER, debug builds only): a binary
// without it would open the person's browser, so there the test is skipped.
import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { BIN, connected, expect, Serve, test, watch } from "./real-harness";

test("--open pairs the page through a file, and a reload stays", async ({ page, provider }) => {
  test.skip(!readFileSync(BIN).includes("HAE_TEST_OPENER"), "a release build has no test opener");
  const dir = mkdtempSync(join(tmpdir(), "hae-open-"));
  const opener = join(dir, "opener");
  writeFileSync(opener, `#!/bin/sh\nprintf '%s' "$*" > '${dir}/new'; mv '${dir}/new' '${dir}/args'\n`);
  chmodSync(opener, 0o755);
  // macOS checks a new program at its first run, for over ten seconds on a busy machine: longer than the file lives. So
  // the first run is here.
  execFileSync(opener);
  rmSync(join(dir, "args"));
  const serve = new Serve(provider, { args: ["--open"], env: { HAE_TEST_OPENER: opener } });
  try {
    await serve.start();
    await expect.poll(() => existsSync(join(dir, "args"))).toBe(true);
    const given = readFileSync(join(dir, "args"), "utf8");
    expect(given).not.toContain("pair=");
    const seen = await watch(page, serve.url);
    const sites: string[] = [];
    page.on("request", async (r) => {
      if (r.isNavigationRequest() && r.url().startsWith(serve.url)) sites.push((await r.allHeaders())["sec-fetch-site"] ?? "");
    });
    await page.goto(pathToFileURL(given).href, { waitUntil: "commit" });
    await page.waitForURL(`${serve.url}/**`);
    await connected(page);
    expect(sites[0]).toBe("cross-site");
    await serve.printed("paired a browser");
    await expect.poll(() => page.url()).toContain("?session=");
    // The address now has a query, and the browser still knows the visit began in a file.
    const reloaded = await page.reload();
    expect(reloaded?.status(), `sec-fetch-site ${sites.join(", ")}`).toBe(200);
    await connected(page);
    expect(await seen.violations()).toEqual([]);
  } finally {
    await serve.stop();
    serve.remove();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("another site's page opens the bare page and reaches nothing through it", async ({ page, serve, context }) => {
  await page.goto(serve.link);
  await connected(page);
  const evil = createServer((_, response) => response.setHeader("content-type", "text/html").end("<title>evil</title>"));
  await new Promise<void>((done) => evil.listen(0, "127.0.0.1", done));
  const other = await context.newPage();
  try {
    // `localhost` and 127.0.0.1 are two sites.
    await other.goto(`http://localhost:${(evil.address() as AddressInfo).port}/`);
    const opened = async (path: string) => {
      const [tab] = await Promise.all([
        context.waitForEvent("page"),
        other.evaluate((url) => void ((window as unknown as { tab: Window | null }).tab = window.open(url)), `${serve.url}${path}`),
      ]);
      await tab.waitForLoadState();
      const text = await tab.locator("body").innerText();
      // The site has no hold on the tab it opened (COOP).
      expect(await other.evaluate(() => (window as unknown as { tab: Window | null }).tab?.closed ?? true)).toBe(true);
      await tab.close();
      return text;
    };
    expect(await opened("/")).not.toContain("cross-site request refused");
    expect(await opened("/?session=x")).toContain("cross-site request refused");
    expect(await opened("/licenses.txt")).toContain("cross-site request refused");
    const reached = await other.evaluate(async (url) => {
      const tried = async (path: string, init: RequestInit) =>
        fetch(url + path, init).then((r) => `${r.type} ${r.status}`, () => "refused");
      const frame = document.createElement("iframe");
      frame.src = `${url}/`;
      document.body.append(frame);
      const socket = await new Promise<string>((done) => {
        const ws = new WebSocket(`${url.replace("http", "ws")}/ws`);
        ws.onopen = () => done("open");
        ws.onerror = () => done("refused");
      });
      return [await tried("/", {}), await tried("/pair", { method: "POST", body: "{}" }), socket];
    }, serve.url);
    expect(reached).toEqual(["refused", "refused", "refused"]);
  } finally {
    await other.close();
    evil.close();
  }
});
