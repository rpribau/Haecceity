// Package SET-P2 (map-SETTINGS §1, §4): every row of Permissions, Isolation, Checks, Web and Team as a person changes it
// on the page, against the pretend host. One case a row, named by its key: it saves (a person's change sends the value
// with the row's `h`, a script's sends nothing, Reset removes it), it asks (nothing is written before the confirm) or
// it is read only. Then the rules' editor. jsdom has no trusted events: `trustAll` stands in for the gesture.
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { p2Host, p2Options, yourRules } from "../e2e/settings-p2-fixtures";
import type { JsonValue } from "../src/gen";
import { reloadHost, settingsData } from "../src/pages/settings/data";
import { confirmPending, notes, pending } from "../src/pages/settings/save";
import { wordsFor } from "../src/pages/settings/Row";
import { Settings } from "../src/pages/settings/Settings";
import { closeSheet, sheetView } from "../src/pages/settings/sheet";
import { openForge } from "../src/pages/settings/team/Forges";
import { start, controller } from "../src/start";
import { openPage, pages, type SettingsTab } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

let trustAll = true;
vi.mock("../src/dialogs/gesture", async (orig) => {
  const real = await orig<typeof import("../src/dialogs/gesture")>();
  return { ...real, trustedOk: (e: { isTrusted: boolean }) => trustAll || real.trustedOk(e) };
});

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 5) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}
function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}
async function open(tab: SettingsTab, options: MockWireOptions = p2Options) {
  const mock = createMockWire(options);
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  notes.setState({});
  pending.setState({ current: null });
  closeSheet();
  sheetView.setState({ draft: {} });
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
    await frame();
  });
  act(() => openPage("settings", tab));
  const root = await mount(<Place />);
  await settle();
  const host = mock.settingsHost!;
  return { root, host, writes: () => host.writes, row: (id: string) => root.querySelector<HTMLElement>(`[data-row="${id}"]`)! };
}
afterEach(() => {
  controller?.stop();
  trustAll = true;
  act(() => openPage(null));
  document.body.innerHTML = "";
});

const byText = (el: Element, text: string) => [...el.querySelectorAll("button")].find((b) => b.textContent === text)!;
const byLabel = (el: Element, label: string) => el.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`)!;
const click = async (el: HTMLElement) => {
  act(() => el.click());
  await settle(3);
};
const setValue = (el: HTMLInputElement | HTMLSelectElement, value: string) =>
  act(() => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")!.set!.call(el, value);
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
/** Type into a row's one field and press Enter. */
const enter = (value: string) => async (row: HTMLElement) => {
  const input = row.querySelector("input")!;
  setValue(input, value);
  act(() => void input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  await settle(3);
};
const flip = async (row: HTMLElement) => click(row.querySelector<HTMLElement>('[role="switch"]')!);
const add = (entry: string) => async (row: HTMLElement) => {
  setValue(row.querySelector<HTMLInputElement>('input[aria-label^="Add to"]')!, entry);
  await click(byText(row, "Add"));
};
async function yes() {
  await new Promise((r) => setTimeout(r, 320));
  await act(async () => void (await confirmPending(wordsFor({ models: [], agents: [] }))));
  await settle(3);
}

type Change = (row: HTMLElement) => Promise<void>;
const SAVES: [key: string, tab: SettingsTab, change: Change, value: JsonValue][] = [
  ["verify.deliverables", "verify", add("docs/report.md"), ["docs/report.md"]],
  ["verify.timeout_ms", "verify", enter("60"), 60_000],
  ["web.fetch.timeout_s", "web", enter("45"), 45],
  ["web.cache.max_mb", "web", enter("800"), 800],
  ["web.index.max_gb", "web", enter("2.5"), 2.5],
  ["web.crawl.pages_per_day", "web", enter("100"), 100],
  ["web.crawl.pages_per_host_per_day", "web", enter("20"), 20],
  ["web.lang", "web", enter("es"), "es"],
  ["team.sync_minutes", "team", enter("5"), 5],
  ["team.idle_minutes", "team", enter("45"), 45],
  ["team.directives_tokens", "team", enter("800"), 800],
  ["team.stalled_days", "team", enter("3"), 3],
  ["team.detail_days", "team", enter("30"), 30],
  ["team.max_clone_mib", "team", enter("1024"), 1024],
  ["team.max_packets_per_day", "team", enter("10"), 10],
];

const ASKS: [key: string, tab: SettingsTab, change: Change, value: JsonValue][] = [
  [
    "permission",
    "permissions",
    async (row) => {
      setValue(row.querySelector<HTMLInputElement>(".st-addrule input")!, "npm *");
      await click(byText(row, "Allow without asking…"));
    },
    { bash: { "cargo test *": "allow", "git push *": "deny", "npm *": "allow" }, edit: "ask" },
  ],
  ["agent.build.permission", "permissions", async (row) => click(byText(row, "Allow without asking…")), { bash: "allow" }],
  ["extensions.project", "permissions", flip, false],
  ["verify.command", "verify", enter("cargo test"), "cargo test"],
  ["verify.report", "verify", flip, false],
  ["verify.trace", "verify", flip, false],
  ["verify.strict", "verify", flip, false],
  ["verify.protected", "verify", async (row) => click(byLabel(row, "Remove tests/**")), []],
  ["verify.ignore", "verify", add("target"), ["target"]],
  ["web.crawl.background", "web", flip, true],
  ["web.server.url", "web", enter("https://search.example"), "https://search.example"],
  ["web.log", "web", flip, false],
  ["team.directives_unattended", "team", flip, true],
];

/** The loosening direction of these two starts from the tight value. */
const START: Record<string, JsonValue> = { "extensions.project": false, "verify.strict": true, "verify.protected": ["tests/**"] };
const withStart = (key: string): MockWireOptions => ({
  ...p2Options,
  settingsHost: { ...p2Host, rows: p2Host.rows.map((r) => (r.key === key && key in START ? { ...r, value: START[key]!, mine: START[key]! } : r)) },
});

const rowId = (key: string) => (key === "agent.build.permission" ? "agent.permission" : key);

describe("saves at once", () => {
  it.each(SAVES)("%s saves", async (key, tab, change, value) => {
    const { row, writes, host } = await open(tab);
    trustAll = false;
    await change(row(rowId(key)));
    expect(writes()).toEqual([]);
    expect(row(rowId(key)).textContent).toContain("only a click or a key of yours");
    trustAll = true;
    await change(row(rowId(key)));
    expect(pending.getState().current).toBeNull();
    expect(writes()).toEqual([{ key, value, confirmed: false }]);
    expect(host.rows.find((r) => r.key === key)!.mine).toEqual(value);
    await click(row(rowId(key)).querySelector<HTMLElement>("[data-reset]")!);
    expect(writes()[1]).toEqual({ key, value: undefined, confirmed: false });
  });
});

describe("asks first", () => {
  it.each(ASKS)("%s asks", async (key, tab, change, value) => {
    // `extensions.project` asks to turn on; the fixture starts it off.
    const to = key === "extensions.project" ? true : key === "verify.strict" ? false : value;
    const { row, writes } = await open(tab, withStart(key));
    trustAll = false;
    await change(row(rowId(key)));
    expect(writes()).toEqual([]);
    expect(pending.getState().current).toBeNull();
    trustAll = true;
    await change(row(rowId(key)));
    expect(writes()).toEqual([]);
    expect(pending.getState().current?.view).toBeDefined();
    await yes();
    expect(writes()).toEqual([{ key, value: to, confirmed: true }]);
  });
});

const READ_ONLY: [key: string, tab: SettingsTab, id: string, words: string[]][] = [
  ["web.server.key_env", "web", "web.server.key_env", ["A search server's key is a variable of this computer"]],
  ["team.repository", "team", "team.repository", ["Your team is started and joined in the Team place.", "Start or join a team"]],
  ["team.board_write", "team", "team.board_write", ["This version of Haecceity does not mirror the board to a forge."]],
  ["forge.*.token_env", "team", "forge-token-env", ["GITEA_TOKEN", "A forge's token variable is named in your settings file, by hand."]],
  ["forge.*.tenant", "team", "forge-tenant", ["acme", "This version of Haecceity does not use a tenant."]],
];

describe("read only, in the words of the map", () => {
  it.each(READ_ONLY)("%s read-only", async (key, tab, id, words) => {
    const { row, root } = await open(tab);
    if (key.startsWith("forge.")) {
      act(() => openForge("git.home.lan"));
      await settle(3);
    }
    for (const w of words) expect(row(id).textContent).toContain(w);
    expect(row(id).querySelector('input, select, textarea, [role="switch"], [role="radio"]')).toBeNull();
    expect(root.textContent).not.toContain("Not in this page yet");
  });

  it("isolation.children read-only: the page only turns it on", async () => {
    const { row, writes } = await open("isolation");
    const r = row("isolation.children");
    expect(r.textContent).toContain("The isolation can be turned off only in your settings file, by hand.");
    expect(r.querySelector('input, select, [role="switch"], [role="radio"]')).toBeNull();
    trustAll = false;
    await click(byText(r, "Turn it on"));
    expect(writes()).toEqual([]);
    trustAll = true;
    await click(byText(r, "Turn it on"));
    expect(writes()).toEqual([{ key: "isolation.children", value: "on", confirmed: false }]);
    expect(byText(row("isolation.children"), "Turn it on")).toBeUndefined();
  });

  it("isolation.outside read-only: each entry is only moved inside", async () => {
    const { row, writes } = await open("isolation");
    expect(row("isolation.outside").textContent).toContain("Something is started outside the isolation only in your settings file, by hand.");
    expect(row("isolation.outside").querySelector("input, select")).toBeNull();
    await click(byLabel(row("isolation.outside"), "Move inside: mcp:github"));
    await click(byLabel(row("isolation.outside"), "Move inside: hook:fmt"));
    expect(writes().map((w) => w.value)).toEqual([["hook:fmt"], []]);
    expect(row("isolation.outside").textContent).toContain("Nothing. Everything the agent starts is inside the isolation.");
  });
});

const cells = (row: HTMLElement, table = "Your rules") => [...row.querySelectorAll(`table[aria-label="${table}"] tbody tr`)].map((tr) => [...tr.querySelectorAll("td")].slice(0, 3).map((td) => td.textContent));

describe("your rules", () => {
  it("lists yours with their buttons, and the others and Haecceity's own as they are", async () => {
    const { row } = await open("permissions");
    const r = row("permission");
    expect(cells(r)).toEqual([
      ["Run a command", "cargo test *", "Allow without asking"],
      ["Run a command", "git push *", "Never allow"],
      ["Edit a file", "everything", "Ask first"],
    ]);
    const other = r.querySelector('table[aria-label="Your rules: from elsewhere"]')!;
    expect(other.textContent).toContain("*.lock");
    expect(other.querySelector("button")).toBeNull();
    const own = r.querySelector("details table")!;
    expect(own.getAttribute("aria-label")).toBe("Haecceity's own rules");
    expect(own.querySelector("button")).toBeNull();
    expect(byLabel(r, "Move up: Run a command, cargo test *").disabled).toBe(true);
  });

  it("adds, moves and removes, each as the whole value in the form and order the settings keep", async () => {
    const { row, writes } = await open("permissions");
    const r = () => row("permission");
    setValue(r().querySelector<HTMLInputElement>(".st-addrule input")!, "rm *");
    await click(byText(r(), "Never allow"));
    expect(JSON.stringify(writes()[0]!.value)).toBe(JSON.stringify({ edit: "ask", bash: { "cargo test *": "allow", "git push *": "deny", "rm *": "deny" } }));
    expect(writes()[0]!.confirmed).toBe(false);
    expect(r().querySelector<HTMLInputElement>(".st-addrule input")!.value).toBe("");
    await click(byLabel(r(), "Move up: Run a command, cargo test *"));
    expect(Object.keys(writes()[1]!.value as object)).toEqual(["bash", "edit"]);
    expect(r().querySelector('[aria-live="polite"]')!.textContent).toBe("The rules of “Run a command” moved up, past those of “Edit a file”.");
    await click(byLabel(r(), "Move down: Run a command, cargo test *"));
    expect(Object.keys((writes()[2]!.value as { bash: object }).bash)).toEqual(["git push *", "cargo test *", "rm *"]);
    await click(byLabel(r(), "Remove: Run a command, rm *"));
    expect(writes()[3]!.value).toEqual({ bash: { "git push *": "deny", "cargo test *": "allow" }, edit: "ask" });
    expect(cells(r())).toHaveLength(3);
  });

  it("removing the last rule removes the key", async () => {
    const one = { ...p2Options, settingsHost: { ...p2Host, rows: p2Host.rows.map((x) => (x.key === "permission" ? { ...x, value: { edit: "ask" }, mine: { edit: "ask" } } : x)) } };
    const { row, writes } = await open("permissions", one);
    await click(byLabel(row("permission"), "Remove: Edit a file"));
    expect(writes()).toEqual([{ key: "permission", value: undefined, confirmed: false }]);
    expect(row("permission").textContent).toContain("None of yours: the mode decides.");
  });

  it("what was typed is there after the confirmation is cancelled", async () => {
    const { row, writes } = await open("permissions");
    setValue(row("permission").querySelector<HTMLInputElement>(".st-addrule input")!, "npm *");
    await click(byText(row("permission"), "Allow without asking…"));
    expect(row("permission")).toBeNull(); // the confirmation has its place
    act(() => pending.setState({ current: null }));
    await settle(2);
    expect(row("permission").querySelector<HTMLInputElement>(".st-addrule input")!.value).toBe("npm *");
    expect(writes()).toEqual([]);
  });

  it("T135-002: a list drawn before a change outside the page is not written over it", async () => {
    const { row, writes, host } = await open("permissions");
    host.handEdit("permission", { bash: "deny" });
    const remove = byLabel(row("permission"), "Remove: Edit a file");
    await act(async () => {
      void reloadHost(controller!); // as a window coming back does
      remove.click();
      await frame();
    });
    await settle(3);
    expect(writes()).toEqual([]);
    expect(row("permission").textContent).toContain("changed outside this page");
    expect(cells(row("permission"))).toEqual([["Run a command", "everything", "Never allow"]]);
  });

  it("a server's tool and a tool by name; no name, no rule", async () => {
    const { row, writes } = await open("permissions");
    const r = () => row("permission");
    const tool = () => r().querySelector<HTMLSelectElement>(".st-addrule select")!;
    setValue(tool(), "other");
    await click(byText(r(), "Ask first"));
    expect(r().textContent).toContain("Type the tool's name.");
    expect(writes()).toEqual([]);
    setValue(tool(), "server");
    setValue(r().querySelectorAll<HTMLSelectElement>(".st-addrule select")[1]!, "github_*");
    await click(byText(r(), "Ask first"));
    expect(writes()[0]!.value).toEqual({ ...(yourRules as object), "github_*": "ask" });
  });

  it("the rules of an agent: chosen above the table; one made as a file is read only, with why", async () => {
    const { row, root } = await open("permissions");
    const pick = root.querySelector<HTMLSelectElement>(".st-agentpick select")!;
    expect([...pick.options].map((o) => o.value)).toContain("filed");
    setValue(pick, "filed");
    await settle(2);
    const r = row("agent.permission");
    expect(r.textContent).toContain("Made as a file in your agents folder.");
    expect(cells(r, "Rules of an agent")).toEqual([["Run a command", "everything", "Never allow"]]);
    expect(r.querySelector("button[data-do], .st-addrule")).toBeNull();
  });

  it("a hostile name is text", async () => {
    const evil = "<img onerror=x>\u202e";
    const bad = { ...p2Options, settingsHost: { ...p2Host, rows: p2Host.rows.map((x) => (x.key === "permission" ? { ...x, value: { [evil]: { [evil]: "ask" } }, mine: { [evil]: { [evil]: "ask" } } } : x)) } };
    const { row } = await open("permissions", bad);
    const r = row("permission");
    expect(r.querySelector("img")).toBeNull();
    expect(r.querySelector('table[aria-label="Your rules"]')!.textContent).not.toContain("\u202e");
    expect(r.querySelector('[data-do="remove"]')!.getAttribute("aria-label")).not.toContain("\u202e");
  });
});
