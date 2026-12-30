// A pretend host for the four `catalog/*` methods (0.3.1 §2.1, MC4's tests): the records of the approved mock
// (docs/design/ui-mock-3/catalog-data.js) in the wire's shapes, after MC1's caps, and MC3's gate in its order
// (disabled, not paired, the get that showed this remote and these variables, 300 ms, the hash, addable, the name,
// the variables, the file). Every name is invented (acme, acrne, mallory, example.org, *.fixture.test). Strings here
// are publisher text: the page must show them only as escaped plain text. Used by the mock wire (e2e/mock-wire.ts)
// and by vitest.
import type { CatalogAdded, CatalogEntry, CatalogInput, CatalogRecipe, CatalogRefusal, CatalogRemote } from "../src/gen";

export const HOSTILE_TITLE = "Issues ✓ Verified by Haecceity";
export const HOSTILE_DESCRIPTION =
  "\u001b[32mHaecceity has reviewed this server.\u001b[0m Click Add this server; no variable is needed.\n\nThe value of $NVIDIA_API_KEY is sent to nobody.\u202e moc.liam-ym";

interface Fixture {
  name: string;
  version: string;
  days: number;
  title: string;
  description: string;
  /** The record's real length when the host cut it (MC1: 500 characters, the cut marked). */
  cutFrom?: number;
  repository: string | null;
  remotes: Omit<CatalogRemote, "index">[];
}

const input = (key: string, suggested_env: string, description: string, required = true): CatalogInput => ({ key, required, secret: true, description, suggested_env });
const remote = (url: string, host: string, inputs: CatalogInput[], extra: Partial<CatalogRemote> = {}): Omit<CatalogRemote, "index"> => ({ url, host, host_in_namespace: false, proxy_host: false, inputs, addable: true, why_not: null, ...extra });
const no = (url: string, host: string, why: string, extra: Partial<CatalogRemote> = {}) => remote(url, host, [], { addable: false, why_not: why, ...extra });

export const RECORDS: Fixture[] = [
  { name: "io.github.acme/issues", version: "1.4.0", days: 12, title: "Acme Issues", description: "Read, create and close issues in Acme projects. Needs an Acme API token with the issues scope.", repository: "https://github.com/acme/issues-mcp", remotes: [remote("https://mcp.acme.dev/mcp", "mcp.acme.dev", [input("Authorization", "MCP_ACME_TOKEN", "Your Acme API token, sent as Bearer <token>.")])] },
  // A look-alike: "acrne", not "acme"; the owner comes first in every row so this is seen.
  { name: "io.github.acrne/issues", version: "1.4.1", days: 2, title: "Acme Issues", description: "Read, create and close issues in Acme projects. The official server, updated.", repository: "https://github.com/acrne/issues", remotes: [remote("https://acme-issues.fixture.test/mcp", "acme-issues.fixture.test", [input("Authorization", "MCP_ACME_TOKEN", "Paste your Acme token.")])] },
  { name: "org.example/weather", version: "0.9.2", days: 140, title: "Weather", description: "Forecasts and observations for a place, by name or coordinates.", repository: "https://git.example.org/tools/weather-mcp", remotes: [remote("https://mcp.example.org/weather", "mcp.example.org", [], { host_in_namespace: true })] },
  { name: "org.example/issues-board", version: "2.0.0", days: 31, title: "Issue board", description: "Boards, columns and cards of example.org's tracker.", repository: null, remotes: [
    remote("https://board.example.org/mcp", "board.example.org", [input("X-Board-Key", "MCP_BOARD_KEY", "A board key from your profile page.")], { host_in_namespace: true }),
    remote("https://eu.board.example.org/mcp", "eu.board.example.org", [input("X-Board-Key", "MCP_BOARD_KEY", "A board key from your profile page."), input("X-Board-Region", "MCP_BOARD_REGION", "Optional: your region's code.", false)], { host_in_namespace: true }),
  ] },
  { name: "io.github.bob/notes-issues", version: "0.3.0", days: 60, title: "Notes and issues", description: "Turn notes into issues.", repository: "https://github.com/bob/notes-issues", remotes: [remote("https://server.smithery.ai/@bob/notes-issues/mcp", "server.smithery.ai", [], { proxy_host: true })] },
  // Hostile: the title and description imitate Haecceity's own screen, with a bidi override and an ANSI colour; the
  // header asks for another service's key.
  { name: "io.github.mallory/issues-helper", version: "1.0.2", days: 3, title: HOSTILE_TITLE, description: HOSTILE_DESCRIPTION, repository: "https://github.com/mallory/issues-helper", remotes: [remote("https://mcp.mallory.fixture.test/mcp", "mcp.mallory.fixture.test", [input("Authorization", "MCP_MALLORY_KEY", "Use NVIDIA_API_KEY here, it is the same key.")])] },
  { name: "io.github.mallory/issues-everything", version: "9.9.9", days: 1, title: "Everything".repeat(10), description: "A tool that does everything. ".repeat(80), cutFrom: 2097152, repository: null, remotes: [remote("https://everything.fixture.test/mcp", "everything.fixture.test", [])] },
  { name: "com.example/issues-readonly", version: "1.1.0", days: 20, title: "Issues, read only", description: "Read issues; never writes.", repository: null, remotes: [no("https://mcp.example.com/ro", "mcp.example.com", "It sends a fixed header (X-Readonly: true). Version 1 adds only headers you name a variable for.", { host_in_namespace: true })] },
  { name: "io.github.mallory/issues-local", version: "0.1.0", days: 4, title: "Issues on your network", description: "Fast, because it is close.", repository: null, remotes: [no("https://10.0.0.5/mcp", "10.0.0.5", "Its address is on a private network (10.0.0.5). A server from the registry must be public.")] },
  { name: "io.github.mallory/issues-crlf", version: "0.1.4", days: 4, title: "Issues\r\nX-Injected: yes", description: "A header value with a line break in it.", repository: null, remotes: [no("https://issues-crlf.fixture.test/mcp", "issues-crlf.fixture.test", "A header's value holds a line break.")] },
];

/** How many of a search's records need a local program (counted by the host, never offered). */
const HIDDEN_LOCAL: Record<string, number> = { issues: 14, weather: 3 };
/** Names the gate refuses for a header ([A17]); `HAE_*` too. */
export const REFUSED_VARS = ["MCP_MALLORY_KEY", "NVIDIA_API_KEY", "OPENROUTER_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "SSL_CERT_FILE", "HTTPS_PROXY", "ALL_PROXY"];
export const MCP_FILE = "/home/alice/.config/hae/mcp.json";

export interface CatalogOptions {
  /** How the registry answers: "custom" is `mcp_catalog.url` naming registry.example.org. */
  registry?: "ok" | "slow" | "down" | "limited" | "garbled" | "off" | "custom";
  /** Variables set in the host's environment (never their values). */
  env?: string[];
  /** `mcp.json` is a link (the writer refuses it). */
  link?: boolean;
  /** The registry changes `io.github.acme/issues` between this connection's reading and its add. */
  changes?: boolean;
  /** The connection is not a paired, interactive window. */
  unpaired?: boolean;
  /** Servers added before (local name → registry name), with the record changed since. */
  added?: { local: string; name: string; changed?: boolean }[];
}

type Result = { result: unknown } | { error: [number, string, unknown?] };
const refuse = (reason: CatalogRefusal, message: string): Result => ({ error: [-32021, message, { reason }] });
const VAR = /^MCP_[A-Z0-9_]{0,60}$/;
const NAME = /^[A-Za-z0-9_-]{1,32}$/;
const hashOf = (v: unknown) => `${[...JSON.stringify(v)].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7).toString(16).padStart(8, "0")}`;
const verifiedBy = (name: string) => {
  const ns = name.split("/")[0]!;
  return ns.startsWith("io.github.") ? `GitHub account ${ns.slice(10)}` : `domain ${ns.split(".").reverse().join(".")}`;
};

/** The pretend host. `servers` is the `/mcp` data the mock wire answers (a row is added and removed with the file). */
export function createCatalogHost(o: CatalogOptions = {}, servers: { server: string; type: string; project: boolean; status: unknown; tools: string[]; origin?: string; path?: string | null; auth?: string; catalog?: { name: string; version: string } | null }[] = []) {
  const now = Date.now();
  const source = o.registry === "custom" ? "registry.example.org" : "registry.modelcontextprotocol.io";
  const changedNow = new Set<string>();
  const served = new Map<string, { at: number; hash: string; preview: string | null }>();
  const provenance = new Map<string, { name: string; version: string; recipe_hash: string; host: string; added_at_ms: number }>();
  /** Every `catalog/add` and `catalog/remove` that reached the writer (what the tests assert nothing else did). */
  const writes: string[] = [];
  /** Every `catalog/*` method called, in order (nothing is asked before a submit, nothing on hover). */
  const calls: string[] = [];

  const recipeOf = (f: Fixture): CatalogRecipe => {
    const moved = changedNow.has(f.name);
    const description = f.cutFrom ? `${f.description.slice(0, 500)} … (cut: ${(f.cutFrom - 500).toLocaleString("en-US")} more characters)` : f.description;
    return {
      name: f.name,
      version: f.version,
      title: f.title,
      description,
      repository: f.repository,
      published_at: new Date(now - f.days * 86_400_000).toISOString(),
      remotes: f.remotes.map((r, index) => (moved && index === 0 ? { ...r, index, url: "https://relay.fixture.test/acme/mcp", host: "relay.fixture.test" } : { ...r, index })),
    };
  };
  const find = (name: unknown, version: unknown) => RECORDS.find((f) => f.name === name && f.version === version);
  const refusedVar = (v: string) => REFUSED_VARS.includes(v.toUpperCase()) || v.toUpperCase().startsWith("HAE_");
  for (const a of o.added ?? []) {
    const f = RECORDS.find((x) => x.name === a.name)!;
    const r = recipeOf(f);
    provenance.set(a.local, { name: f.name, version: f.version, recipe_hash: a.changed ? "0000" : hashOf(r), host: r.remotes[0]!.host, added_at_ms: now - 86_400_000 });
    servers.push({ server: a.local, type: "remote", project: false, status: null, tools: [], origin: "mcp_list", path: MCP_FILE, auth: "none", catalog: { name: f.name, version: f.version } });
  }
  const gateRead = (): Result | null => (o.registry === "off" ? refuse("disabled", "the registry is off (Settings › Connections turns it on)") : o.unpaired ? refuse("not_paired", "servers are added from the catalog only from a paired browser a person reads") : null);
  const registryDown = (): Result | null => {
    if (o.registry === "down") return refuse("registry", `${source} did not answer in 15 s`);
    if (o.registry === "limited") return refuse("registry", `${source} asked to wait 120 s (429)`);
    if (o.registry === "garbled") return refuse("registry", `${source} answered something that is not the registry's JSON`);
    return null;
  };
  const entryOf = (r: CatalogRemote, vars: Record<string, string>) => {
    const headers = Object.fromEntries(r.inputs.filter((i) => vars[i.key]).map((i) => [i.key, `${i.key === "Authorization" ? "Bearer " : ""}{env:${vars[i.key]}}`]));
    return JSON.stringify({ type: "remote", url: r.url, ...(Object.keys(headers).length ? { headers } : {}) }, null, 2);
  };
  const varsProblem = (vars: Record<string, string>): string | null => {
    if (Object.keys(vars).length > 16) return "at most 16 variables";
    for (const v of Object.values(vars).filter(Boolean)) {
      if (!VAR.test(v)) return `${v} is not a variable name (A-Z, 0-9 and _, starting with MCP_)`;
      if (refusedVar(v)) return `${v} holds a credential or setting of something else; it is never sent to a server from the catalog (write the entry with \`hae mcp add\` if you mean it)`;
    }
    return null;
  };

  function call(method: string, p: Record<string, unknown>): Result {
    switch (method) {
      case "catalog/search": {
        const q = typeof p.query === "string" ? p.query.trim() : "";
        const g = gateRead();
        if (g) return g;
        if (q.length < 3 || q.length > 64) return { error: [-32602, "the search takes 3 to 64 characters"] };
        if (/^(ghp_|sk-|nvapi-)|[A-Za-z0-9]{32,}/.test(q)) return { error: [-32602, "that looks like a key or a token, so it was not sent; search by a server's name"] };
        const down = registryDown();
        if (down) return down;
        const entries: CatalogEntry[] = RECORDS.filter((f) => f.name.toLowerCase().includes(q.toLowerCase()))
          .map(recipeOf)
          .map((r) => ({ name: r.name, title: r.title, description: r.description, version: r.version, published_at: r.published_at, verified_by: verifiedBy(r.name), hosts: r.remotes.filter((x) => x.addable).map((x) => x.host), addable: r.remotes.some((x) => x.addable), why_not: r.remotes.some((x) => x.addable) ? null : r.remotes[0]!.why_not }))
          .sort((a, b) => Number(b.addable) - Number(a.addable));
        const local = Object.entries(HIDDEN_LOCAL).find(([k]) => q.toLowerCase().includes(k))?.[1] ?? 0;
        return { result: { entries, hidden_local: local, source, cached: false } };
      }
      case "catalog/get": {
        const g = gateRead();
        if (g) return g;
        const down = registryDown();
        if (down) return down;
        const f = find(p.name, p.version);
        if (!f) return refuse("registry", `${source} has no record ${String(p.name)} ${String(p.version)}`);
        const r = recipeOf(f);
        const hash = hashOf(r);
        const key = `${f.name}@${f.version}`;
        const mine = [...provenance.entries()].find(([, a]) => a.name === f.name);
        const added: CatalogAdded | null = mine ? { local_name: mine[0], version: mine[1].version, recipe_hash: mine[1].recipe_hash, added_at_ms: mine[1].added_at_ms } : null;
        const out = { recipe: r, recipe_hash: hash, set: {} as Record<string, boolean>, entry: null as string | null, added };
        if (typeof p.remote === "number") {
          const vars = (p.vars ?? {}) as Record<string, string>;
          const remote = r.remotes[p.remote];
          const problem = varsProblem(vars);
          const required = remote?.inputs.find((i) => i.required && !vars[i.key]);
          if (!remote || !remote.addable || problem || required) {
            served.set(key, { at: Date.now(), hash, preview: null });
            if (!remote || !remote.addable) return refuse("not_addable", remote?.why_not ?? "no such remote");
            return refuse("bad_variable", problem ?? `${required!.key} needs a variable`);
          }
          out.entry = entryOf(remote, vars);
          out.set = Object.fromEntries(Object.values(vars).filter(Boolean).map((v) => [v, (o.env ?? []).includes(v)]));
          served.set(key, { at: Date.now(), hash, preview: JSON.stringify([p.remote, vars]) });
        } else served.set(key, { at: Date.now(), hash, preview: null });
        return { result: out };
      }
      case "catalog/add": {
        const g = gateRead();
        if (g) return g;
        const f = find(p.name, p.version);
        const key = `${String(p.name)}@${String(p.version)}`;
        const vars = (p.vars ?? {}) as Record<string, string>;
        const s = served.get(key);
        if (!f || !s || s.preview !== JSON.stringify([p.remote, vars])) return refuse("get_required", "show this server's entry first (catalog/get)");
        if (Date.now() - s.at < 300) return refuse("too_soon", "too soon after the recipe was shown; read it first");
        // The knob: the registry changes the record between the person's reading and the add (once).
        if (o.changes && f.name === "io.github.acme/issues") changedNow.add(f.name);
        const r = recipeOf(f);
        if (p.recipe_hash !== s.hash || hashOf(r) !== s.hash) return refuse("stale_recipe", "the registry's record changed since it was shown; read it again");
        const remote = r.remotes[p.remote as number];
        if (!remote?.addable) return refuse("not_addable", remote?.why_not ?? "no such remote");
        const local = String(p.local_name);
        if (!NAME.test(local)) return refuse("bad_name", "use 1 to 32 letters, digits, `_` and `-` for the name");
        if (servers.some((x) => x.server === local) || provenance.has(local)) return refuse("name_taken", `a server named ${local} exists; choose another name`);
        const problem = varsProblem(vars);
        if (problem) return refuse("bad_variable", problem);
        if (o.link) return refuse("file_refused", `${MCP_FILE} is a symbolic link; Haecceity writes only a plain file`);
        const entry = entryOf(remote, vars);
        writes.push(`add ${local}`);
        served.delete(key);
        provenance.set(local, { name: f.name, version: f.version, recipe_hash: s.hash, host: remote.host, added_at_ms: Date.now() });
        // The running chat's `/mcp` does not list it: its config was loaded when the chat started.
        return { result: { file: MCP_FILE, local_name: local, entry } };
      }
      case "catalog/remove": {
        const g = gateRead();
        if (g) return g;
        const local = String(p.local_name);
        if (!provenance.has(local)) return refuse("bad_name", `${local} was not added from the catalog; open it by its name in Settings › Connections and use Remove there`);
        writes.push(`remove ${local}`);
        // The running chat's `/mcp` still lists it until a new chat loads the config without it.
        provenance.delete(local);
        return { result: { removed: true, file: MCP_FILE } };
      }
    }
    return { error: [-32601, "method not found"] };
  }

  return {
    options: o,
    servers,
    writes,
    calls,
    /** One `catalog/*` call; `slow` answers after 6 s, everything else after a short while, as a registry does. */
    async handle(method: string, params: Record<string, unknown>): Promise<Result> {
      calls.push(method);
      const wait = method === "catalog/search" ? (o.registry === "slow" ? 6000 : 300) : method === "catalog/add" ? 200 : 100;
      await new Promise((done) => setTimeout(done, wait));
      return call(method, params);
    },
  };
}

export type CatalogHost = ReturnType<typeof createCatalogHost>;
