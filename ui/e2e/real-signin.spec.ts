// Signing in to a server from Settings on the real binary (SETTINGS-UI.md §8.5, ST7b): a server at an address that asks
// for a sign-in, with its authorization server, both on this machine. The person reads the address, opens it with a
// click, the browser comes back to the binary's own listener, and the sign-in is kept in its private file; no token,
// verifier or state is in a frame to the page, in stderr or in a log. Then Cancel, and Sign out.
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { editor, expect, pair, test } from "./real-harness";

const ACCESS = "planted-access-3c51";
const REFRESH = "planted-refresh-9ae0";

/** The server `notes` and its authorization server, on one port of this machine. */
async function notes() {
  const seen = { verifiers: [] as string[], states: [] as string[], signedCalls: 0 };
  const challenges = new Map<string, string>();
  const server: Server = createServer((req, res) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      const at = new URL(req.url!, base());
      const json = (status: number, value: unknown, headers = {}) => res.writeHead(status, { "content-type": "application/json", ...headers }).end(JSON.stringify(value));
      if (at.pathname.startsWith("/.well-known/oauth-protected-resource")) return json(200, { resource: `${base()}/mcp`, authorization_servers: [base()] });
      if (at.pathname.startsWith("/.well-known/oauth-authorization-server"))
        return json(200, { issuer: base(), authorization_endpoint: `${base()}/authorize`, token_endpoint: `${base()}/token`, registration_endpoint: `${base()}/register`, response_types_supported: ["code"], code_challenge_methods_supported: ["S256"] });
      if (at.pathname === "/register") return json(201, { client_id: "page-client", ...(JSON.parse(body) as object) });
      if (at.pathname === "/authorize") {
        const q = at.searchParams;
        seen.states.push(q.get("state")!);
        challenges.set("the-code", q.get("code_challenge")!);
        const back = new URL(q.get("redirect_uri")!);
        back.searchParams.set("code", "the-code");
        back.searchParams.set("state", q.get("state")!);
        return res.writeHead(302, { location: back.href }).end();
      }
      if (at.pathname === "/token") {
        const f = new URLSearchParams(body);
        const verifier = f.get("code_verifier") ?? "";
        seen.verifiers.push(verifier);
        if (createHash("sha256").update(verifier).digest("base64url") !== challenges.get(f.get("code") ?? "")) return json(400, { error: "invalid_grant" });
        return json(200, { access_token: ACCESS, token_type: "Bearer", expires_in: 3600, refresh_token: REFRESH });
      }
      if (at.pathname !== "/mcp") return res.writeHead(404).end();
      if (req.headers.authorization !== `Bearer ${ACCESS}`) return res.writeHead(401, { "www-authenticate": `Bearer resource_metadata="${base()}/.well-known/oauth-protected-resource/mcp"` }).end();
      if (req.method !== "POST") return res.writeHead(405).end();
      seen.signedCalls++;
      const call = JSON.parse(body) as { id?: number; method: string; params?: { protocolVersion?: string } };
      if (call.id === undefined) return res.writeHead(202).end();
      if (call.method === "initialize") return json(200, { jsonrpc: "2.0", id: call.id, result: { protocolVersion: call.params!.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "notes", version: "1" } } });
      if (call.method === "tools/list") return json(200, { jsonrpc: "2.0", id: call.id, result: { tools: [{ name: "find", description: "finds a note", inputSchema: { type: "object" } }] } });
      return json(200, { jsonrpc: "2.0", id: call.id, result: {} });
    });
  });
  const base = () => `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  return { seen, base, close: () => new Promise((r) => (server.closeAllConnections(), server.close(r))) };
}

async function openConnections(page: Page) {
  await editor(page).fill("/config");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await page.getByRole("navigation", { name: "Settings" }).getByRole("button", { name: "Connections", exact: true }).click();
  await expect(page.getByRole("heading", { level: 2 })).toHaveText("Connections");
}

/** Every file under `dir`, with its text. */
const filesOf = (dir: string): [string, string][] =>
  existsSync(dir)
    ? readdirSync(dir, { recursive: true, withFileTypes: true })
        .filter((e) => e.isFile())
        .map((e) => [join(e.parentPath, e.name), readFileSync(join(e.parentPath, e.name), "latin1")])
    : [];

test("sign in to a server from the page: read, opened, kept in its private file, cancelled, signed out", async ({ page, serve }) => {
  const as = await notes();
  try {
    writeFileSync(join(serve.home, "config/hae/hae.jsonc"), JSON.stringify({ provider: { base_url: serve.provider.url }, mcp: { notes: { type: "remote", url: `${as.base()}/mcp` } } }));
    await serve.restart();
    const frames: string[] = [];
    page.on("websocket", (ws) => ws.on("framereceived", (f) => frames.push(String(f.payload))));
    await pair(page, serve);
    await openConnections(page);
    const box = page.getByRole("group", { name: "Signing in to notes" });
    const folder = join(serve.home, "data/hae/mcp-auth");
    const kept = () => filesOf(folder).filter(([, text]) => text.includes(ACCESS));

    // Cancelled: nothing is kept.
    await page.getByRole("button", { name: "Sign in to notes" }).click();
    await expect(box).toContainText(`${as.base()}/authorize`);
    await box.getByRole("button", { name: "Cancel" }).click();
    await expect(box).toContainText("Signing in was cancelled. Nothing changed.");
    expect(as.seen.states).toEqual([]); // nothing was opened
    expect(kept()).toEqual([]);

    // Signed in: the address first, a new tab on the click, the binary's own page at the end.
    await box.getByRole("button", { name: "Sign in to notes" }).click();
    const link = box.getByRole("link", { name: "Open it in a new tab" });
    const [tab] = await Promise.all([page.context().waitForEvent("page"), link.click()]);
    await expect(tab.locator("body")).toContainText("go back to Haecceity");
    await expect(box).toContainText("Signed in");
    await expect.poll(() => kept().length).toBe(1);
    expect(statSync(kept()[0]![0]).mode & 0o777).toBe(0o600);
    // The open chat's server starts again with it.
    await expect.poll(() => as.seen.signedCalls).toBeGreaterThan(0);

    // The secrets are in that one file only: in no frame, not in stderr, in no other file of this person or project.
    // (The state is in the address the person opens, and nowhere else.)
    const secrets = [ACCESS, REFRESH, ...as.seen.verifiers];
    expect(as.seen.verifiers).toHaveLength(1);
    const elsewhere = [...filesOf(serve.home).filter(([path]) => !path.startsWith(folder)).map(([, text]) => text), serve.stderr];
    for (const text of [...frames, ...elsewhere]) for (const secret of secrets) expect(text.includes(secret)).toBe(false);
    for (const text of elsewhere) expect(text.includes(as.seen.states[0]!)).toBe(false);
    expect(serve.stderr).toContain("settings: signed in to notes on the web page");

    await box.getByRole("button", { name: "Sign out of notes" }).click();
    await expect(box.getByRole("button", { name: "Sign in to notes" })).toBeVisible();
    expect(kept()).toEqual([]);
  } finally {
    await as.close();
  }
});
