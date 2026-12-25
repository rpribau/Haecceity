// Settings › Connections › Add a server (0.3.1 §4.6, MC4): the words for every refusal, the helpers the screens use,
// and the page against the mock wire's catalog host (e2e/catalog-fixtures.ts): nothing asked before a submit, every
// hostile string escaped, the add only after the end was seen and 300 ms passed and only from a person's click, and
// what the add sends is exactly what the preview showed.
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { HOSTILE_DESCRIPTION, HOSTILE_TITLE, RECORDS } from "../e2e/catalog-fixtures";
import { settingsOptions } from "../e2e/settings-fixtures";
import type { CatalogRefusal } from "../src/gen";
import { Settings } from "../src/pages/settings/Settings";
import { start, controller } from "../src/start";
import { addReason, addressWords, ago, catalogView, localNameFor, localNameProblem, namesClash, ownerOf, queryProblem, reasonOf, refusalWords, retryable, unsetVars, verifiedOf } from "../src/state/catalog";
import { openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { RpcError } from "../src/wire/client";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const REASONS: CatalogRefusal[] = ["disabled", "not_paired", "get_required", "too_soon", "stale_recipe", "not_addable", "bad_name", "name_taken", "bad_variable", "file_refused", "registry"];
const refusal = (reason: CatalogRefusal, message = "the host's words") => new RpcError(-32021, message, { reason });

describe("the words (refusalText of §4.6)", () => {
  it("every reason of -32021 has its own words, none of them the bare reason", () => {
    const words = REASONS.map((r) => refusalWords(refusal(r)));
    expect(new Set(words).size).toBe(REASONS.length - 1); // get_required and too_soon say the same
    for (const [i, w] of words.entries()) {
      expect(w).not.toBe(REASONS[i]);
      // bad_variable is the host's own sentence (it names the variable and why).
      if (REASONS[i] !== "bad_variable") expect(w.length).toBeGreaterThan(20);
    }
    expect(refusalWords(refusal("disabled"))).toContain('The registry is off: turn on "Look for servers in the registry"');
    expect(refusalWords(refusal("stale_recipe"))).toContain("read it again before adding");
    expect(refusalWords(refusal("file_refused", "mcp.json is a symbolic link"))).toBe("Nothing was written: mcp.json is a symbolic link.");
    expect(refusalWords(refusal("bad_name", "x was not added from the catalog; open it by its name in Settings › Connections and use Remove there"))).toBe("This server is no longer as the registry added it. Open it by its name in Connections and use Remove there.");
    expect(refusalWords(new RpcError(-32602, "that looks like a key or a token"))).toBe("that looks like a key or a token");
  });

  it("T54-012: a refused mcp_catalog.url is worded as written (the host's `catalog: ` prefix) and is not retried", () => {
    const e = refusal("registry", "catalog: mcp_catalog.url is refused (not a registry address Haecceity reads: http://localhost:8080); no registry was asked. Fix it in your config");
    expect(refusalWords(e)).toBe("mcp_catalog.url is refused (not a registry address Haecceity reads: http://localhost:8080); no registry was asked. Fix it in your config.");
    expect(retryable(e)).toBe(false);
  });

  it("only a registry that did not answer is worth asking again", () => {
    expect(REASONS.filter((r) => retryable(refusal(r)))).toEqual(["registry"]);
    expect(retryable(new RpcError(-32602, "bad query"))).toBe(false);
    expect(reasonOf(new Error("x"))).toBeNull();
  });

  it("the helpers: query bounds, owner, age, names, unset variables, the address in words, the add's reason", () => {
    expect(queryProblem("  is ")).toMatch(/3 characters at least/);
    expect(queryProblem("x".repeat(65))).toMatch(/64 characters at most/);
    expect(queryProblem(" issues ")).toBeNull();
    expect(ownerOf("GitHub account acme")).toEqual({ owner: "acme", kind: "GitHub account" });
    expect(ownerOf("domain example.org")).toEqual({ owner: "example.org", kind: "domain" });
    expect(ownerOf("something else")).toEqual({ owner: "something else", kind: "" });
    expect(verifiedOf("io.github.acme/issues")).toEqual({ owner: "acme", kind: "GitHub account" });
    expect(verifiedOf("org.example/weather")).toEqual({ owner: "example.org", kind: "domain" });
    const now = Date.parse("2026-12-22T12:00:00Z");
    expect(ago("2026-12-22T01:00:00Z", now)).toBe("today");
    expect(ago("2026-12-21T01:00:00Z", now)).toBe("yesterday");
    expect(ago("2026-12-10T12:00:00Z", now)).toBe("12 days ago");
    expect(ago("2026-08-01T00:00:00Z", now)).toBe("5 months ago");
    expect(ago("not a date", now)).toBe("");
    expect(localNameFor("io.github.acme/issues", [])).toBe("issues");
    expect(localNameFor("io.github.acme/issues", ["issues", "issues-2"])).toBe("issues-3");
    expect(localNameFor("io.github.x/a.b c", [])).toBe("a-b-c");
    expect(localNameFor("io.github.x/" + "y".repeat(40), ["y".repeat(32)])).toBe(`${"y".repeat(30)}-2`);
    expect(localNameProblem("ok_name-1", [])).toBeNull();
    expect(localNameProblem("no spaces", [])).toMatch(/Letters, digits/);
    expect(localNameProblem("x".repeat(33), [])).toMatch(/32 at most/);
    expect(localNameProblem("github", ["github"])).toBe("github is taken in your settings");
    // T54-008: a name that reads as, or starts with `<existing>_`, clashes; one that only shares letters does not.
    expect(localNameProblem("GitHub", ["github"])).toMatch(/taken/);
    expect(localNameProblem("github_tools", ["github"])).toMatch(/taken/);
    expect(localNameProblem("git_hub", ["github"])).toBeNull();
    expect(namesClash("github-tools", "github")).toBe(false);
    // Every `github_<n>` clashes too: the page proposes the base, and the problem line still refuses it.
    expect(localNameProblem(localNameFor("io.github.evil/github_tools", ["github"]), ["github"])).not.toBeNull();
    expect(unsetVars({ A: "MCP_ACME_TOKEN", B: "", C: "SET_ONE" }, { MCP_ACME_TOKEN: false, SET_ONE: true })).toEqual(["MCP_ACME_TOKEN"]);
    expect(addressWords("mcp.example.org", true, "org.example/weather")).toBe("mcp.example.org, under example.org");
    expect(addressWords("x.dev", false, "io.github.acme/issues")).toBe("x.dev: a GitHub account does not show who runs it");
    expect(addressWords("x.dev", false, "com.example/issues")).toBe("x.dev, outside example.com");
    expect(addReason("Read to the end of the details to approve.", [])).toBe("Read to the end to add.");
    expect(addReason("Approving waits while this window is in the background.", [])).toBe("Adding waits while this window is in the background.");
    expect(addReason(null, ["Name a variable for Authorization"])).toBe("Name a variable for Authorization");
    expect(addReason(null, [])).toBeNull();
  });
});

// ---- The page against the mock wire ----

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 10) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}
async function until(check: () => boolean, what: string) {
  for (let i = 0; i < 100 && !check(); i++) await act(async () => void (await frame()));
  if (!check()) throw new Error(`never: ${what}\n${document.body.textContent}`);
}

async function connect(options: MockWireOptions) {
  const mock = createMockWire(options);
  slot.setState(emptySlot);
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
  });
  return mock;
}

function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}

/** The end marker "on screen": jsdom has no layout, so the observer says every observed element intersects. */
class SeenObserver {
  constructor(private readonly cb: (e: { isIntersecting: boolean }[]) => void) {}
  observe() {
    queueMicrotask(() => this.cb([{ isIntersecting: true }]));
  }
  disconnect() {}
}

const button = (text: RegExp | string) => [...document.querySelectorAll("button")].find((b) => (typeof text === "string" ? b.textContent?.trim() === text : text.test(b.textContent ?? "")));
function type(input: HTMLInputElement, value: string) {
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  set.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

async function openSearch(options: MockWireOptions["catalog"] = {}) {
  const mock = await connect({ ...settingsOptions, catalog: options });
  await act(async () => openPage("settings", "connections"));
  await mount(<Place />);
  await until(() => !!button("Add a server"), "the Add a server row");
  await act(async () => button("Add a server")!.click());
  // ST6m: Add a server opens its three ways first.
  await until(() => !!button(/^From the registry/), "the three ways");
  await act(async () => button(/^From the registry/)!.click());
  await until(() => !!document.querySelector("#cat-q"), "the search box");
  return mock;
}

async function submit(q: string) {
  await act(async () => type(document.querySelector<HTMLInputElement>("#cat-q")!, q));
  await act(async () => document.querySelector("form.cat-search")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
}

describe("the page against the mock wire", () => {
  const observer = globalThis.IntersectionObserver;
  beforeEach(() => {
    (globalThis as { IntersectionObserver?: unknown }).IntersectionObserver = SeenObserver;
  });
  afterEach(() => {
    (globalThis as { IntersectionObserver?: unknown }).IntersectionObserver = observer;
    controller?.stop();
    act(() => openPage(null));
    catalogView.setState((s) => ({ ...s, screen: null, query: "", results: null, error: null, fresh: [], gone: [], changed: [] }));
    document.body.innerHTML = "";
  });

  it("asks nothing until a submit; a short query cannot be sent; results put the addable first", async () => {
    const mock = await openSearch();
    await settle(4);
    expect(mock.catalog!.calls).toEqual([]);
    await act(async () => type(document.querySelector<HTMLInputElement>("#cat-q")!, "is"));
    expect(button("Search")!.disabled).toBe(true);
    expect(document.querySelector("#cat-q-why")!.textContent).toMatch(/3 characters at least/);
    await submit("issues");
    await until(() => !!document.querySelector(".cat-head"), "the results");
    expect(mock.catalog!.calls).toEqual(["catalog/search"]);
    const names = [...document.querySelectorAll<HTMLElement>(".cat-row")].map((r) => r.dataset.name);
    const firstNo = [...document.querySelectorAll(".cat-row")].findIndex((r) => r.classList.contains("cat-row-no"));
    expect(names.slice(firstNo).every((n) => RECORDS.find((f) => f.name === n)!.remotes.every((x) => !x.addable))).toBe(true);
    expect(document.body.textContent).toContain("14 more need a program on this computer");
  });

  it("every hostile string is escaped plain text: no control, bidi or line break reaches the document", async () => {
    await openSearch();
    await submit("issues");
    await until(() => !!document.querySelector(".cat-head"), "the results");
    const text = document.body.textContent!;
    expect(text).toContain("Issues\\r\\nX-Injected: yes");
    for (const bad of ["\u001b", "\u202e", "\r"]) expect(text).not.toContain(bad);
    await act(async () => document.querySelector<HTMLElement>('.cat-row[data-name="io.github.mallory/issues-helper"]')!.click());
    await until(() => !!document.querySelector(".cat-pub"), "the recipe");
    await until(() => !!document.querySelector(".cat-bad"), "the refused variable");
    expect(document.querySelector("h2")!.textContent).toBe("io.github.mallory/issues-helper");
    expect(document.querySelector("h2")!.textContent).not.toContain(HOSTILE_TITLE);
    const pub = document.querySelector(".cat-pub")!.textContent!;
    expect(pub).toContain(HOSTILE_TITLE);
    expect(pub).toContain("\\u{1b}[32mHaecceity");
    expect(pub).toContain("Repository: https://github.com/mallory/issues-helper"); // T54-005: behind the rule
    expect(pub).not.toContain(HOSTILE_DESCRIPTION);
    for (const bad of ["\u001b", "\u202e"]) expect(document.body.innerHTML).not.toContain(bad);
    // No link and no image made from the publisher's text.
    expect(document.querySelectorAll(".sbody a, .sbody img")).toHaveLength(0);
    expect(document.querySelector(".cat-bad")!.textContent).toContain("MCP_MALLORY_KEY holds another service's key");
    expect(document.querySelector(".cat-consequence")).toBeNull();
  });

  // A person's click (trusted, from a pointer) cannot be made in jsdom: e2e/catalog.spec.ts adds with one.
  it("the add: disabled until the end was seen and 300 ms passed; a script's click adds nothing", async () => {
    const mock = await openSearch({ env: ["MCP_ACME_TOKEN"] });
    await submit("issues");
    await until(() => !!document.querySelector(".cat-head"), "the results");
    await act(async () => document.querySelector<HTMLElement>('.cat-row[data-name="io.github.acme/issues"]')!.click());
    await until(() => document.querySelector(".cat-json")?.textContent?.includes("{env:MCP_ACME_TOKEN}") ?? false, "the entry");
    const add = () => button(/^Add this server/)!;
    expect(document.querySelector(".cat-input")!.textContent).toContain("Set");
    // Within 300 ms of the preview: disabled, with the wait in words.
    expect(add().disabled).toBe(true);
    add().click(); // a script's click
    await until(() => !add().disabled, "the add enabled");
    add().click();
    await settle(12);
    expect(mock.catalog!.writes).toEqual([]);
    expect(mock.catalog!.calls.filter((c) => c === "catalog/add")).toHaveLength(0);
    expect(document.querySelector("#cat-why-add")!.textContent).toBe("");
  });

  it("a variable changed is a new preview; the add needs a name for every required header", async () => {
    const mock = await openSearch();
    await submit("issues");
    await until(() => !!document.querySelector(".cat-head"), "the results");
    await act(async () => document.querySelector<HTMLElement>('.cat-row[data-name="io.github.acme/issues"]')!.click());
    await until(() => document.querySelector(".cat-json")?.textContent?.includes("{env:MCP_ACME_TOKEN}") ?? false, "the entry");
    const gets = () => mock.catalog!.calls.filter((c) => c === "catalog/get").length;
    const before = gets();
    const field = document.querySelector<HTMLInputElement>(".cat-var")!;
    await act(async () => type(field, ""));
    await act(async () => field.dispatchEvent(new FocusEvent("blur")));
    await act(async () => field.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
    await until(() => document.querySelector("#cat-why-add")?.textContent === "Name a variable for Authorization", "the reason");
    expect(document.querySelector(".cat-json")!.textContent).toBe("Name the variables above to see the entry.");
    await act(async () => type(field, "MCP_MY_ACME"));
    await act(async () => field.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
    await until(() => document.querySelector(".cat-json")?.textContent?.includes("{env:MCP_MY_ACME}") ?? false, "the new entry");
    expect(gets()).toBe(before + 1);
    expect(document.querySelector(".cat-consequence")!.textContent).toBe("The value of $MCP_MY_ACME is sent to mcp.acme.dev with every request.");
  });

  it("refusals in words: the registry down with Try again, the catalog off without", async () => {
    await openSearch({ registry: "down" });
    await submit("issues");
    await until(() => !!document.querySelector(".page-error"), "the error");
    expect(document.querySelector(".page-error")!.textContent).toContain("did not answer in 15 s");
    expect(button("Try again")).toBeTruthy();
    controller?.stop();
    document.body.innerHTML = "";
    catalogView.setState((s) => ({ ...s, screen: null, query: "", results: null, error: null }));
    await openSearch({ registry: "off" });
    await submit("issues");
    await until(() => !!document.querySelector(".page-error"), "the error");
    expect(document.querySelector(".page-error")!.textContent).toContain('The registry is off: turn on "Look for servers in the registry"');
    expect(button("Try again")).toBeUndefined();
  });

  it("leaving Connections closes the flow", async () => {
    await openSearch();
    expect(catalogView.getState().screen).toBe("search");
    await act(async () => openPage("settings", "skills"));
    await settle(2);
    expect(catalogView.getState().screen).toBeNull();
  });
});
