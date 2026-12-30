// Package P1 of map-SETTINGS (Models, Providers and keys), one case per row, named by its key, against the pretend
// host: saves (a person's change sends the value, a script's sends nothing, Reset removes it), asks (the same, and
// nothing is written before the confirm) and read-only (no control; the words of §5).
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, MOCK_MODELS, type MockWireOptions } from "../e2e/mock-wire";
import { settingsOptions } from "../e2e/settings-fixtures";
import { p1Fixture } from "../e2e/settings-p1-fixtures";
import type { HostRowFixture } from "../e2e/settings-host";
import type { SetupFixture } from "../e2e/setup-fixtures";
import { settingsData } from "../src/pages/settings/data";
import { openModel } from "../src/pages/settings/models/tuning";
import { openProvider } from "../src/pages/settings/providers/Sheet";
import { wordsFor } from "../src/pages/settings/Row";
import { confirmPending, notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { closeSheet } from "../src/pages/settings/sheet";
import { controller, start } from "../src/start";
import { app } from "../src/state/app";
import { openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

const gesture = vi.hoisted(() => ({ trusted: true }));
vi.mock("../src/dialogs/gesture", async (original) => ({
  ...(await original<typeof import("../src/dialogs/gesture")>()),
  trustedOk: (e: { isTrusted: boolean }) => gesture.trusted || e.isTrusted,
}));

const frame = () => new Promise((r) => setTimeout(r, 0));
const settle = async (n = 24) => {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
  await act(async () => void (await new Promise((r) => setTimeout(r, 20)))); // the store redraws once a frame
};
const MODEL = MOCK_MODELS[0]!.id;

function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}

async function open(tab: "models" | "providers", fixture = p1Fixture(), setup: SetupFixture = { ready: "all" }) {
  const mock = createMockWire({ ...settingsOptions, setup, settingsHost: fixture } as MockWireOptions);
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock, []),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
  });
  act(() => openPage("settings", tab));
  const root = await mount(<Place />);
  await settle();
  return { mock, root };
}

const click = async (el: Element | null | undefined) => {
  if (!el) throw new Error("nothing to click");
  await act(async () => (el as HTMLElement).click());
  await settle();
};
const button = (root: Element, name: string) => [...root.querySelectorAll("button, [role=radio]")].find((b) => (b.getAttribute("aria-label") ?? b.textContent ?? "").trim() === name);
/** React's own setter, so that its onChange runs. */
async function type(el: Element | null, text: string) {
  if (!el) throw new Error("nothing to type into");
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement : el instanceof HTMLSelectElement ? HTMLSelectElement : HTMLInputElement;
  await act(async () => {
    Object.getOwnPropertyDescriptor(proto.prototype, "value")!.set!.call(el, text);
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
  await settle(2);
}
const enter = async (el: Element) => {
  await act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  await settle();
};

type Act = (row: Element) => Promise<void>;
const number =
  (text: string): Act =>
  async (row) => {
    const input = row.querySelector("input.st-num")!;
    await type(input, text);
    await enter(input);
  };
const radio =
  (name: string): Act =>
  async (row) =>
    click(button(row, name));
const select =
  (value: string): Act =>
  async (row) => {
    await type(row.querySelector("select"), value);
    await settle();
  };
const long =
  (text: string): Act =>
  async (row) => {
    await type(row.querySelector("textarea"), text);
    await click(button(row, "Save"));
  };
const pair =
  (name: string, value: string): Act =>
  async (row) => {
    await click(button(row, "Add"));
    await type(row.querySelector('[aria-label="Name 1"]'), name);
    await type(row.querySelector('[aria-label="Value 1"]'), value);
    await click(button(row, "Save"));
  };
const address =
  (text: string): Act =>
  async (row) => {
    await click(button(row, "Change"));
    await type(row.querySelector('[aria-label="The provider\'s new address"]'), text);
    await click(button(row, "Save"));
  };

const rowOf = (root: Element, id: string) => {
  const r = root.querySelector(`[data-row="${id}"]`);
  if (!r) throw new Error(`no row ${id}: ${[...root.querySelectorAll("[data-row]")].map((x) => x.getAttribute("data-row")).join(", ")}`);
  return r;
};
const confirm = async () => {
  await act(async () => void (await new Promise((r) => setTimeout(r, 320)))); // the host's 300 ms
  await act(async () => confirmPending(wordsFor({ models: app.getState().models, agents: [] })));
  await settle();
};

afterEach(() => {
  controller?.stop();
  act(() => openPage(null));
  closeSheet();
  notes.setState({});
  pending.setState({ current: null });
  document.body.innerHTML = "";
  gesture.trusted = true;
});

interface Case {
  key: string;
  row: string;
  act: Act;
  value: unknown;
  /** A row of the person's own that stays after Reset is not there: the Reset button goes away. */
  sheet: () => Promise<{ mock: Awaited<ReturnType<typeof open>>["mock"]; root: Element }>;
}

const tune = async () => {
  const o = await open("models");
  act(() => openModel(MODEL));
  await settle();
  return o;
};
const provider = (id: string, setup: SetupFixture) => async () => {
  const o = await open("providers", p1Fixture(), setup);
  act(() => openProvider(id));
  await settle();
  return o;
};

const model = (field: string, act_: Act, value: unknown): Case => ({ key: `models.*.${field}`, row: `tune-${field}`, act: act_, value, sheet: tune });
const of = (id: string, field: string, act_: Act, value: unknown, setup: SetupFixture = { ready: "none" }): Case => ({ key: `providers.${id}.${field}`, row: field, act: act_, value, sheet: provider(id, setup) });
const main = (field: string, act_: Act, value: unknown): Case => ({ key: `provider.${field}`, row: field, act: act_, value, sheet: provider("nvidia", { ready: "none" }) });

const SAVES: Case[] = [
  model("context_window", number("200000"), 200000),
  model("max_output_tokens", number("32000"), 32000),
  model("temperature", number("0.2"), 0.2),
  model("top_p", number("0.9"), 0.9),
  model("top_k", number("40"), 40),
  model("parallel_tool_calls", radio("Off"), false),
  model("preserve_reasoning_in_history", radio("On"), true),
  model("think_tags", radio("On"), true),
  model("images", radio("Off"), false),
  model("reasoning", select("effort"), "effort"),
  of("openrouter", "connect_timeout_ms", number("20"), 20000),
  of("openrouter", "first_byte_timeout_ms", number("60"), 60000),
  of("openrouter", "stream_idle_timeout_ms", number("90"), 90000),
  of("openrouter", "requests_per_minute", number("12"), 12),
];

const ASKS: Case[] = [
  model("options", pair("reasoning_effort", "high"), { reasoning_effort: "high" }),
  model("prompt_addendum", long("Answer in British English."), "Answer in British English."),
  main("dialect", radio("Anthropic"), "anthropic_messages"),
  main("base_url", address("https://llm.lab.example.net/v1"), "https://llm.lab.example.net/v1"),
  of("openrouter", "dialect", radio("Anthropic"), "anthropic_messages"),
  of("openrouter", "base_url", address("https://llm.lab.example.net/v1"), "https://llm.lab.example.net/v1"),
  of("claude-subscription", "settings", pair("effort", "high"), { effort: "high" }),
];

/** The case's row is the one the host wrote: the key of a model holds its id. */
const wrote = (c: Case) => (c.key.startsWith("models.*.") ? c.key.replace("*", MODEL) : c.key);

describe("P1: saves", () => {
  it.each(SAVES)("$key", async (c) => {
    const { mock, root } = await c.sheet();
    gesture.trusted = false;
    await c.act(rowOf(root, c.row));
    expect(mock.settingsHost!.writes, "a script saves nothing").toEqual([]);
    gesture.trusted = true;
    // A refused field goes back to what it was.
    await c.act(rowOf(root, c.row));
    expect(mock.settingsHost!.writes.map((w) => [w.key, w.value, w.confirmed])).toEqual([[wrote(c), c.value, false]]);
    expect(pending.getState().current).toBeNull();
    expect(rowOf(root, c.row).textContent).toContain("Saved.");
    await click(button(rowOf(root, c.row), "Reset"));
    expect(mock.settingsHost!.writes.at(-1)).toMatchObject({ key: wrote(c), value: undefined });
  });
});

describe("P1: asks", () => {
  it.each(ASKS)("$key", async (c) => {
    const { mock, root } = await c.sheet();
    gesture.trusted = false;
    await c.act(rowOf(root, c.row));
    expect(mock.settingsHost!.writes, "a script saves nothing").toEqual([]);
    expect(pending.getState().current, "and asks nothing").toBeNull();
    gesture.trusted = true;
    if (c.row === "settings" || c.row === "tune-options") await click(button(rowOf(root, c.row), "Remove line 1") ?? button(rowOf(root, c.row), `Remove ${Object.keys(c.value as object)[0]}`));
    if (c.row === "base_url") await click(button(rowOf(root, c.row), "Cancel"));
    await c.act(rowOf(root, c.row));
    expect(mock.settingsHost!.writes, "nothing before the confirm").toEqual([]);
    expect(pending.getState().current).not.toBeNull();
    await confirm();
    expect(mock.settingsHost!.writes.map((w) => [w.key, w.value, w.confirmed])).toEqual([[wrote(c), c.value, true]]);
    expect(rowOf(root, c.row).textContent).toContain("Saved.");
    await click(button(rowOf(root, c.row), "Reset"));
    if (pending.getState().current) await confirm();
    expect(mock.settingsHost!.writes.at(-1)).toMatchObject({ key: wrote(c), value: undefined });
  });
});

const headers = (key: string): HostRowFixture => ({ key, kind: { kind: "secret_map", max: 16 }, value: ["X-Team"], default: [], mine: ["X-Team"], origin: "user", class: "never", why: "This version shows a provider's headers and does not change them.", applies: "next_start" });
const HELD = "This computer provides this provider's key, so its address is not changed from this page.";

describe("P1: read-only", () => {
  it("provider.api_key and provider.api_key_env: the key's own place, the variable under Details, no row", async () => {
    const { root } = await open("providers", p1Fixture({ held: HELD }));
    act(() => openProvider("nvidia"));
    await settle();
    const sheet = root.querySelector(".st-provsheet")!;
    expect(sheet.querySelector('[data-row="api_key"], [data-row="api_key_env"]')).toBeNull();
    expect(sheet.textContent).not.toContain("NVIDIA_API_KEY");
    await click(sheet.querySelector(".st-quiet"));
    expect(sheet.querySelector("dl")?.textContent).toContain("NVIDIA_API_KEY");
    expect(sheet.querySelector("dl")?.textContent).toContain("Not from this page");
    // [A5]: a held key fixes the address and the dialect, and the rows say why.
    for (const id of ["base_url", "dialect"]) {
      expect(rowOf(root, id).textContent).toContain(HELD);
      expect(rowOf(root, id).querySelector("button[role=radio], input")).toBeNull();
      expect(button(rowOf(root, id), "Change")).toBeUndefined();
    }
  });

  it("providers.*.api_key and providers.*.api_key_env: a key from this computer fixes the address before any entry exists", async () => {
    const { root } = await open("providers", p1Fixture(), { ready: "none" });
    act(() => openProvider("anthropic"));
    await settle();
    expect(root.querySelector('[data-row="api_key"], [data-row="api_key_env"]')).toBeNull();
    await click(root.querySelector(".st-provsheet .st-quiet"));
    expect(root.querySelector(".st-provsheet dl")?.textContent).toContain("ANTHROPIC_API_KEY");
  });

  it("provider.env_file: only when set, one sentence under Key", async () => {
    const set: HostRowFixture = { key: "provider.env_file", kind: { kind: "path" }, value: "keys.env", default: null, mine: "keys.env", origin: "user", class: "never" };
    const fixture = p1Fixture();
    fixture.rows = fixture.rows.map((r) => (r.key === "provider.env_file" ? set : r));
    const { root } = await open("providers", fixture);
    act(() => openProvider("nvidia"));
    await settle();
    expect(root.querySelector(".st-provsheet")!.textContent).toContain("A file read for a key is changed in your settings file, by hand.");
    expect(root.querySelector('[data-row="env_file"]')).toBeNull();
  });

  it.each(["provider.headers", "providers.openrouter.headers"])("%s: the names and the sentence; no row when there are none", async (key) => {
    const id = key === "provider.headers" ? "nvidia" : "openrouter";
    const fixture = p1Fixture({ extra: id === "openrouter" ? [headers(key)] : [] });
    if (id === "nvidia") fixture.rows = fixture.rows.map((r) => (r.key === key ? headers(key) : r));
    const { root } = await open("providers", fixture, { ready: "none" });
    act(() => openProvider(id));
    await settle();
    const row = rowOf(root, "headers");
    expect(row.textContent).toContain("X-Team");
    expect(row.textContent).toContain("This version shows a provider's headers and does not change them.");
    expect(row.querySelector("input, button[role=radio]")).toBeNull();
    act(() => openProvider("ollama"));
    await settle();
    expect(root.querySelector('[data-row="headers"]')).toBeNull();
  });

  it("provider.settings and providers.*.settings: drawn on the Claude plan's sheet, elsewhere only when set", async () => {
    const { root } = await open("providers", p1Fixture(), { ready: "all" });
    act(() => openProvider("openrouter"));
    await settle();
    expect(root.querySelector('[data-row="settings"]')).toBeNull();
    act(() => openProvider("claude-subscription"));
    await settle();
    expect(rowOf(root, "settings")).toBeTruthy();
    expect(rowOf(root, "dialect").textContent).toContain("Claude Code");
    expect(rowOf(root, "dialect").querySelector("[role=radio]")).toBeNull();
  });
});

describe("P1: a model's sheet and a provider's", () => {
  it("Choose a model opens its sheet and writes nothing; a changed model is listed; Remove takes the entry away", async () => {
    const { mock, root } = await open("models");
    await click(button(rowOf(root, "models"), "Choose a model"));
    const dialog = document.querySelector("dialog.st-sheet")!;
    expect(dialog.querySelector("h2")?.textContent).toBe("Choose a model to change");
    await click(dialog.querySelector(".st-mpick"));
    expect(mock.settingsHost!.writes).toEqual([]);
    expect(root.querySelector("h2#set-h")).toBeTruthy();
    expect(rowOf(root, "tune-context_window")).toBeTruthy();
    expect(button(root, `Remove ${MODEL}`)).toBeUndefined();
    await number("64000")(rowOf(root, "tune-context_window"));
    await click(button(root, "‹ Models"));
    expect(rowOf(root, "models").textContent).toContain("How much it can read at once: 64,000 tokens");
    await click(button(root, `Open ${MODEL}`));
    await click(button(root, `Remove ${MODEL}`));
    expect(mock.settingsHost!.writes.at(-1)).toMatchObject({ key: `models.${MODEL}`, value: undefined });
    expect(rowOf(root, "models").textContent).toContain("No model is changed.");
  });

  it("an address with a key saved here says what happens to the key, and Cancel of the confirmation keeps what was typed", async () => {
    const { root } = await open("providers");
    act(() => openProvider("openrouter"));
    await settle();
    expect(rowOf(root, "base_url").textContent).toContain("The key saved here stays with the old address.");
    await address("https://llm.lab.example.net/v1")(rowOf(root, "base_url"));
    expect(root.querySelector('[data-row="base_url"]')).toBeNull(); // the host's confirmation is in its place
    await click(root.querySelector(".cat-back")); // the confirmation's own way back
    expect((rowOf(root, "base_url").querySelector("input") as HTMLInputElement).value).toBe("https://llm.lab.example.net/v1");
    expect(rowOf(root, "base_url").textContent).toContain("Applies the next time Haecceity starts");
  });
});
