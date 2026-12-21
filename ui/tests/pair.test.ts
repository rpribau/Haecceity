import { describe, expect, it, vi } from "vitest";
import { clearToken, loadToken, pair, PairError, saveToken, takePairSecret } from "../src/wire/pair";

const at = (hash: string) => ({ hash, pathname: "/", search: "?session=x" });

describe("pairing", () => {
  it("takes the secret and removes it from the address", () => {
    const history = { replaceState: vi.fn() };
    expect(takePairSecret(at("#pair=abcdefghijklmnop_-12"), history)).toBe("abcdefghijklmnop_-12");
    expect(history.replaceState).toHaveBeenCalledWith(null, "", "/?session=x");
  });

  it("removes a malformed secret too and returns nothing", () => {
    const history = { replaceState: vi.fn() };
    expect(takePairSecret(at("#pair=<script>"), history)).toBeNull();
    expect(history.replaceState).toHaveBeenCalledOnce();
    expect(takePairSecret(at("#other"), history)).toBeNull();
    expect(history.replaceState).toHaveBeenCalledOnce();
  });

  it("posts the secret as JSON with no credentials and returns the token", async () => {
    const fetchFn = vi.fn(async () => new Response(JSON.stringify({ token: "t".repeat(43) }), { status: 200 }));
    expect(await pair("s".repeat(43), fetchFn as unknown as typeof fetch)).toBe("t".repeat(43));
    const [url, init] = fetchFn.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe("/pair");
    expect(init.method).toBe("POST");
    expect(init.credentials).toBe("omit");
    expect(JSON.parse(String(init.body))).toEqual({ secret: "s".repeat(43) });
  });

  it("refuses an error status, a bad body and an unreachable server in words", async () => {
    const answer = (status: number, body: string) => (async () => new Response(body, { status })) as unknown as typeof fetch;
    await expect(pair("s".repeat(20), answer(403, ""))).rejects.toThrow("already used or has expired");
    await expect(pair("s".repeat(20), answer(200, '{"token":"<b>"}'))).rejects.toBeInstanceOf(PairError);
    // T44-007: the paired-browser limit says the true reason, not "open a newer link".
    const full = pair("s".repeat(20), answer(403, "pairing refused: 8 browsers are paired already; restart hae serve to pair another\n"));
    await expect(full).rejects.toThrow("Restart hae serve");
    const down = (async () => {
      throw new TypeError("network");
    }) as unknown as typeof fetch;
    await expect(pair("s".repeat(20), down)).rejects.toThrow("Could not reach");
  });

  it("keeps the token in localStorage and ignores a tampered one", () => {
    saveToken("k".repeat(43));
    expect(loadToken()).toBe("k".repeat(43));
    localStorage.setItem("hae.token", "not a token");
    expect(loadToken()).toBeNull();
    clearToken();
    expect(localStorage.getItem("hae.token")).toBeNull();
  });
});
