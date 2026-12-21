// Pairing (UI.md §3.2): the link carries a one-time secret in the fragment; the page removes it from the address bar
// at once, exchanges it with `POST /pair` for a bearer token and keeps the token in this origin's localStorage (no
// cookie, audit A1). Every `initialize` sends it.
const TOKEN_KEY = "hae.token";
const SECRET = /^[A-Za-z0-9_-]{16,128}$/;

/** The `#pair=<secret>` of the address, removed from it (also when malformed). `null` when there is none. */
export function takePairSecret(
  location: Pick<Location, "hash" | "pathname" | "search"> = window.location,
  history: Pick<History, "replaceState"> = window.history,
): string | null {
  if (!location.hash.startsWith("#pair=")) return null;
  const secret = location.hash.slice("#pair=".length);
  history.replaceState(null, "", location.pathname + location.search);
  return SECRET.test(secret) ? secret : null;
}

/** The server's answer when the secret was right but every paired-browser place is taken (T44-007). */
const LIMIT = /browsers are paired already/;

export class PairError extends Error {
  constructor(
    readonly status: number,
    body = "",
  ) {
    super(
      status === 0
        ? "Could not reach hae serve."
        : LIMIT.test(body)
          ? "hae serve has paired as many browsers as it allows. Restart hae serve to pair this one; a new link will not help."
          : "That pairing link was already used or has expired. Print a new one: p and Enter in the terminal running hae serve.",
    );
    this.name = "PairError";
  }
}

/** Exchange the secret for a token. */
export async function pair(secret: string, fetchFn: typeof fetch = fetch): Promise<string> {
  let response: Response;
  try {
    response = await fetchFn("/pair", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ secret }),
      credentials: "omit",
      cache: "no-store",
    });
  } catch {
    throw new PairError(0);
  }
  if (!response.ok) throw new PairError(response.status, await response.text().catch(() => ""));
  const body: unknown = await response.json().catch(() => null);
  const token = (body as { token?: unknown } | null)?.token;
  if (typeof token !== "string" || !SECRET.test(token)) throw new PairError(response.status);
  return token;
}

type TokenStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

function storage(): TokenStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null; // storage blocked: the page must be paired again on each load
  }
}

export function loadToken(store: TokenStorage | null = storage()): string | null {
  try {
    const token = store?.getItem(TOKEN_KEY) ?? null;
    return token && SECRET.test(token) ? token : null;
  } catch {
    return null;
  }
}

export function saveToken(token: string, store: TokenStorage | null = storage()): void {
  try {
    store?.setItem(TOKEN_KEY, token);
  } catch {
    // not kept: the next load asks for a new link
  }
}

export function clearToken(store: TokenStorage | null = storage()): void {
  try {
    store?.removeItem(TOKEN_KEY);
  } catch {
    // nothing to clear
  }
}
