// ST6r (SETTINGS-UI.md §9.4 Web, §9.5, §9.7 Terminal; the approved mock): the rows of Web, Knowledge and chats, Memory
// and context and the terminal's look on ST5's generic controls; the web sources a switch each (a new entry of the map
// for a source your settings do not name yet); the page's two questions of Knowledge and chats; plain characters as
// Automatic · Always · Never. A person's gesture is stood in for by `trustAll` (jsdom has no trusted events); with it
// off a click saves nothing, as everywhere.
// The sections first: a row file imported on its own would reach the row index before the index is done.
import { defFor, SECTIONS } from "../src/pages/settings/sections";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { st6rOptions } from "../e2e/settings-st6r-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { chatsOffQuestion, emptyOldQuestion } from "../src/pages/settings/rows/knowledge";
import { notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { parseSources, sourceRow, stateWords } from "../src/pages/settings/web/Sources";
import { start, controller } from "../src/start";
import { openPage, pages, type SettingsTab } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

let trustAll = false;
vi.mock("../src/dialogs/gesture", async (orig) => {
  const real = await orig<typeof import("../src/dialogs/gesture")>();
  return { ...real, trustedOk: (e: { isTrusted: boolean }) => trustAll || real.trustedOk(e) };
});

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 8) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}

function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}

async function open(tab: SettingsTab, options: MockWireOptions = st6rOptions) {
  const wire = createMockWire(options);
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  notes.setState({});
  pending.setState({ current: null });
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = wire.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(wire),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
  });
  act(() => openPage("settings", tab));
  const root = await mount(<Place />);
  await settle();
  return { wire, root, row: (id: string) => root.querySelector(`[data-row="${id}"]`)! };
}

const button = (el: Element, name: string) => [...el.querySelectorAll("button")].find((b) => b.textContent === name)!;

describe("ST6r's words", () => {
  it("the terminal's rows say they apply when the terminal UI starts; Keys stays for the second step", () => {
    const t = SECTIONS.find((s) => s.id === "terminal")!;
    for (const r of t.rows.filter((r) => r.id.startsWith("tui.") && r.id !== "tui.keybinds")) expect(r.meaning, r.id).toContain("Applies the next time the terminal UI starts.");
    expect(defFor("tui.ascii")?.none).toBe("Automatic");
  });

  it("a source's state never names a variable", () => {
    expect(stateWords("ok")).toBeNull();
    expect(stateWords("needs a key: GITHUB_TOKEN is not set")).toBe("Needs a key");
    expect(stateWords("disabled: robots.txt")).toBe("Not usable now");
  });

  it("the sources' list keeps only entries with an id", () => {
    expect(parseSources({ sources: [{ id: "wikipedia", title: "Wikipedia", enabled: true, state: "ok" }, { title: "no id" }, null, { id: "" }] })).toEqual([{ id: "wikipedia", title: "Wikipedia", enabled: true, state: "ok" }]);
    expect(parseSources({ sources: "x" })).toEqual([]);
    expect(parseSources(null)).toEqual([]);
  });

  it("a source your settings name has the host's row; another is a new entry of the map, or nothing without one", () => {
    const maps = [{ key: "web.sources", page: true, fields: [{ name: "enabled", class: "direct" as const }] }];
    const src = { id: "crates", title: "crates.io", enabled: true, state: "ok" };
    const fresh = sourceRow([], maps, src)!;
    expect(fresh).toMatchObject({ key: "web.sources.crates.enabled", path: ["web", "sources", "crates", "enabled"], h: "absent", value: true, applies: "next_start" });
    const own = { ...fresh, h: "abc", value: false };
    expect(sourceRow([own], maps, src)).toBe(own);
    expect(sourceRow([{ ...own, value: null, default: null }], maps, src)).toMatchObject({ value: true, default: true });
    expect(sourceRow([], [], src)).toBeNull();
    expect(sourceRow([], [{ ...maps[0]!, page: false }], src)).toBeNull();
  });

  it("the two questions: only turning chats off, only a number of days", () => {
    expect(chatsOffQuestion(true, false)?.title).toBe("Turn off chats on the map?");
    expect(chatsOffQuestion(false, true)).toBeNull();
    expect(emptyOldQuestion(0, 30)?.title).toBe("Empty the text of chats older than 30 days?");
    expect(emptyOldQuestion(0, 365)?.title).toBe("Empty the text of chats older than a year?");
    expect(emptyOldQuestion(30, 0)).toBeNull();
  });
});

describe("ST6r's rows against the mock wire", () => {
  afterEach(() => {
    trustAll = false;
    controller?.stop();
    act(() => openPage(null));
    document.body.innerHTML = "";
  });

  it("Web: the switch, the lists and the three budgets are generic controls; the sources a switch each, no variable shown", async () => {
    const { root, row } = await open("web");
    expect(row("web.enabled").querySelector('[role="switch"]')?.getAttribute("aria-checked")).toBe("true");
    expect(row("web.index.record").querySelector('[role="switch"]')).not.toBeNull();
    expect(row("web.allow_domains").textContent).toContain("Any public site");
    expect(row("web.limits.searches_per_turn").querySelector<HTMLInputElement>("input")!.value).toBe("8");
    expect(row("web.limits.fetches_per_turn").textContent).toContain("1 to 200");
    const sources = row("web.sources");
    expect([...sources.querySelectorAll('[role="switch"]')].map((s) => s.getAttribute("aria-label"))).toEqual(["crates.io", "Wikipedia", "GitHub"]);
    expect(sources.textContent).toContain("GitHub · Needs a key");
    expect(root.textContent).not.toContain("GITHUB_TOKEN");
  });

  it("a source turned off is a new entry of the map: written, then the host's own row", async () => {
    const { wire, row } = await open("web");
    const off = () => row("web.sources").querySelector<HTMLButtonElement>('[role="switch"][aria-label="Wikipedia"]')!;
    act(() => off().click());
    await settle(3);
    expect(wire.settingsHost!.writes).toEqual([]); // a script's click
    trustAll = true;
    act(() => off().click());
    await settle(4);
    expect(wire.settingsHost!.writes).toEqual([{ key: "web.sources.wikipedia.enabled", value: false, confirmed: false }]);
    expect(off().getAttribute("aria-checked")).toBe("false");
    expect(row("web.sources").querySelector('[role="status"]')?.textContent).toContain("It applies the next time Haecceity starts.");
    expect(settingsData.getState().host!.rows.find((r) => r.key === "web.sources.wikipedia.enabled")?.h).not.toBe("absent");
  });

  it("Chats on the map: off asks in the page first; Keep them saves nothing, Turn off saves", async () => {
    const { wire, row } = await open("knowledge");
    trustAll = true;
    const sw = () => row("knowledge.chats.enabled").querySelector<HTMLButtonElement>('[role="switch"]')!;
    act(() => sw().click());
    await settle(2);
    const ask = row("knowledge.chats.enabled").querySelector('[role="group"]')!;
    expect(ask.getAttribute("aria-label")).toBe("Turn off chats on the map?");
    expect(ask.textContent).toContain("The chats themselves stay.");
    act(() => button(ask, "Keep them").click());
    await settle(2);
    expect(row("knowledge.chats.enabled").querySelector('[role="group"]')).toBeNull();
    expect(wire.settingsHost!.writes).toEqual([]);
    act(() => sw().click());
    await settle(2);
    act(() => button(row("knowledge.chats.enabled").querySelector('[role="group"]')!, "Turn off").click());
    await settle(4);
    expect(wire.settingsHost!.writes).toEqual([{ key: "knowledge.chats.enabled", value: false, confirmed: false }]);
    // Turning it back on asks nothing.
    act(() => sw().click());
    await settle(4);
    expect(wire.settingsHost!.writes.length).toBe(2);
  });

  it("Empty the text of older chats: After starts at 30 days and asks; Undo says what does not come back", async () => {
    const { wire, row } = await open("knowledge");
    trustAll = true;
    const r = () => row("knowledge.chats.retain_days");
    act(() => button(r(), "After").click());
    await settle(2);
    const ask = r().querySelector('[role="group"]')!;
    expect(ask.getAttribute("aria-label")).toBe("Empty the text of chats older than 30 days?");
    act(() => button(ask, "Empty it").click());
    await settle(4);
    expect(wire.settingsHost!.writes).toEqual([{ key: "knowledge.chats.retain_days", value: 30, confirmed: false }]);
    expect(r().querySelector(".save-note")?.textContent).toContain("the text already emptied does not come back.");
  });

  it("Plain characters: Automatic · Always · Never; Always writes true, Automatic removes the key", async () => {
    const { wire, row } = await open("terminal");
    const r = () => row("tui.ascii");
    expect([...r().querySelectorAll('[role="radio"]')].map((b) => [b.textContent, b.getAttribute("aria-checked")])).toEqual([
      ["Automatic", "true"],
      ["Always", "false"],
      ["Never", "false"],
    ]);
    trustAll = true;
    act(() => button(r(), "Always").click());
    await settle(4);
    expect(button(r(), "Always").getAttribute("aria-checked")).toBe("true");
    act(() => button(r(), "Automatic").click());
    await settle(4);
    expect(wire.settingsHost!.writes).toEqual([
      { key: "tui.ascii", value: true, confirmed: false },
      { key: "tui.ascii", value: undefined, confirmed: false },
    ]);
    expect(row("tui.keybinds").querySelector(".soon-tag")).toBeNull();
    expect(row("tui.keybinds").querySelector("table")).not.toBeNull();
    expect(row("tui.mouse").textContent).toContain("Applies the next time the terminal UI starts.");
  });
});
