// ST6a (SETTINGS-UI.md §9.1, §9.2, the approved mock's model sheet and providers screen): the model sheet lists the
// ready providers, then the ones with no key; a provider's measured models and its own live list (the fixture's, no
// real provider); a model that is not listed is saved by its id; thinking for new chats writes its two keys together;
// the providers table says where a key comes from in words and never names a variable outside a provider's Details.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, MOCK_MODELS, type MockWireOptions } from "../e2e/mock-wire";
import { hostFixture, settingsOptions } from "../e2e/settings-fixtures";
import type { SetupFixture } from "../e2e/setup-fixtures";
import { changesFor, levelOf, levelsOf, rowAt, shownKey } from "../src/pages/settings/models/thinking";
import { BUILT_IN_MODEL, matching, offeredOf, providerGroups, typedProblem, windowWords } from "../src/pages/settings/models/sheet";
import { settingsData } from "../src/pages/settings/data";
import { Settings } from "../src/pages/settings/Settings";
import { notes, pending } from "../src/pages/settings/save";
import type { SetupProvider } from "../src/gen";
import { start, controller } from "../src/start";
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
const settle = async (n = 8) => {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
};
const ULTRA = MOCK_MODELS[0]!; // nvidia/nemotron-3-ultra: off, low, medium, high
const SMALL = MOCK_MODELS[1]!; // does not think
const CLAUDE = MOCK_MODELS[2]!;

describe("thinking for new chats: the levels and what each writes", () => {
  const empty = (field: string) => rowAt([], ["models", ULTRA.id, field], { kind: "bool" });
  it("offers Automatic and the model's own levels; nothing for a model that does not think", () => {
    expect(levelsOf(ULTRA)).toEqual(["auto", "off", "low", "medium", "high"]);
    expect(levelsOf(SMALL)).toEqual([]);
    expect(levelsOf({ ...CLAUDE, verified_budgets: [1024, 4096, 16384, 32768] })).toEqual(["auto", "off", "low", "medium", "high", "xhigh", "max"]);
  });
  it("writes the two keys together as /effort's levels; Automatic removes both", () => {
    const [e, b] = [empty("enable_thinking"), empty("reasoning_budget")];
    const w = (l: Parameters<typeof changesFor>[0]) => changesFor(l, e, b).map((c) => [c.row.path[2], c.value]);
    expect(w("off")).toEqual([["enable_thinking", false]]);
    expect(w("low")).toEqual([["enable_thinking", true], ["reasoning_budget", 1024]]);
    expect(w("medium")).toEqual([["enable_thinking", true], ["reasoning_budget", 4096]]);
    expect(w("high")).toEqual([["enable_thinking", true]]);
    expect(w("max")).toEqual([["enable_thinking", true], ["reasoning_budget", 32768]]);
    expect(w("auto")).toEqual([]);
    const low = [{ ...e, mine: true }, { ...b, mine: 1024 }] as const;
    expect(changesFor("auto", ...low).map((c) => [c.row.path[2], "value" in c])).toEqual([["enable_thinking", false], ["reasoning_budget", false]]);
    expect(changesFor("medium", ...low).map((c) => [c.row.path[2], c.value])).toEqual([["reasoning_budget", 4096]]);
    expect(levelOf(true, 1024)).toBe("low");
    expect(levelOf(false, null)).toBe("off");
    expect(levelOf(undefined, undefined)).toBe("auto");
    expect(levelOf(true, null)).toBe("high");
  });
  it("a new entry of the models map has no hash yet, and the key the host shows", () => {
    expect(empty("enable_thinking").h).toBe("absent");
    expect(shownKey(["models", "openai/gpt-5.2", "reasoning_budget"])).toBe('models."openai/gpt-5.2".reasoning_budget');
  });
});

describe("the model sheet's rules", () => {
  const p = (id: string, extra: Partial<SetupProvider>): SetupProvider => ({ id, label: id, key_vars: [], key: "set", local: false, main: false, ...extra });
  it("ready first (a key, none needed, Claude Code found), then no key yet; a Claude plan without Claude Code is not offered", () => {
    const g = providerGroups([p("a", {}), p("b", { key: "not_set" }), p("c", { key: "not_needed" }), p("d", { cli: "not_found", key: "not_needed" }), p("e", { cli: "found", key: "not_needed" })]);
    expect(g.ready.map((x) => x.id)).toEqual(["a", "c", "e"]);
    expect(g.noKey.map((x) => x.id)).toEqual(["b"]);
  });
  it("the provider's own list as references, without the measured ones; a search over name and id", () => {
    const offered = offeredOf(MOCK_MODELS, "openrouter", { models: ["openai/gpt-5", "qwen/qwen3-coder"] }, ["nvidia", "openrouter"]);
    expect(offered.map((m) => m.ref)).toEqual(["openrouter/openai/gpt-5", "openrouter/qwen/qwen3-coder"]);
    expect(offered.every((m) => !m.measured)).toBe(true);
    expect(matching(offered, "qwen coder").map((m) => m.name)).toEqual(["qwen3-coder"]);
    const nvidia = offeredOf(MOCK_MODELS, "nvidia", { models: ["nvidia/nemotron-3-ultra", "nvidia/other-1"] }, ["nvidia"]);
    expect(nvidia.map((m) => m.ref)).toEqual(["nvidia/other-1"]);
  });
  it("the built-in model for new chats is the engine's", () => {
    const schema = readFileSync(join(process.cwd(), "..", "crates/hae-config/src/schema.rs"), "utf8");
    expect(schema).toContain(`pub const DEFAULT_MODEL: &str = "${BUILT_IN_MODEL}";`);
  });
  it("a typed id is checked for the slips the host refuses; the host decides the rest", () => {
    expect(typedProblem("")).toBe("Type the model's id first.");
    expect(typedProblem("a b")).not.toBeNull();
    expect(typedProblem("{env:KEY}")).not.toBeNull();
    expect(typedProblem("acme/chat-1")).toBeNull();
    expect(windowWords(131072)).toBe("131k window");
    expect(windowWords(1_000_000)).toBe("1M window");
  });
});

function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}

const options = (setup: SetupFixture = { ready: "all" }): MockWireOptions => ({
  ...settingsOptions,
  setup,
  settingsHost: { ...hostFixture, entryKinds: { models: (path) => (path[2] === "enable_thinking" ? { kind: "bool" } : { kind: "int", min: 0, max: 1_000_000, unit: "tokens" }) } },
});

async function open(tab: "models" | "providers", o: MockWireOptions = options()) {
  const mock = createMockWire(o);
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
  await settle(12);
  return { mock, root };
}

const buttonNamed = (root: Element, name: string | RegExp) => {
  const all = [...root.querySelectorAll("button")];
  const b = all.find((x) => (typeof name === "string" ? (x.getAttribute("aria-label") ?? x.textContent ?? "").trim() === name : name.test(x.getAttribute("aria-label") ?? x.textContent ?? "")));
  if (!b) throw new Error(`no button ${name}: ${all.map((x) => x.getAttribute("aria-label") ?? x.textContent).join(" | ")}`);
  return b;
};
const click = async (b: HTMLElement) => {
  await act(async () => b.click());
  await settle(24); // the pretend host answers, then the page reads the settings again
};
const typeIn = async (input: HTMLInputElement, text: string) => {
  await act(async () => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await settle(2);
};

describe("Settings › Models and Providers against the mock wire", () => {
  afterEach(() => {
    controller?.stop();
    act(() => openPage(null));
    notes.setState({});
    pending.setState({ current: null });
    document.body.innerHTML = "";
    gesture.trusted = true;
  });

  it("thinking for new chats writes enable_thinking and reasoning_budget in one change, with Undo", async () => {
    const { mock, root } = await open("models");
    const row = root.querySelector('[data-row="thinking"]')!;
    const radios = [...row.querySelectorAll('[role="radio"]')];
    expect(radios.map((r) => r.textContent)).toEqual(["Automatic", "Off", "Low", "Medium", "High"]);
    expect(radios[0]!.getAttribute("aria-checked")).toBe("true");
    await click(radios[2] as HTMLElement);
    expect(mock.settingsHost!.writes.map((w) => [w.key, w.value])).toEqual([
      ["models.nvidia/nemotron-3-ultra.enable_thinking", true],
      ["models.nvidia/nemotron-3-ultra.reasoning_budget", 1024],
    ]);
    expect(mock.settingsHost!.log[0]!.changes.length).toBe(2); // one change set, one entry
    expect(row.textContent).toContain("Saved. New chats use it.");
    expect(row.querySelector('[role="radio"][aria-checked="true"]')?.textContent).toBe("Low");
    await click(buttonNamed(row as Element, "Undo"));
    expect(row.querySelector('[role="radio"][aria-checked="true"]')?.textContent).toBe("Automatic");
  });

  it("a script's click on a level saves nothing", async () => {
    gesture.trusted = false;
    const { mock, root } = await open("models");
    const row = root.querySelector('[data-row="thinking"]')!;
    await click(row.querySelectorAll<HTMLElement>('[role="radio"]')[1]!);
    expect(mock.settingsHost!.writes).toEqual([]);
    expect(row.textContent).toContain("only a click or a key of yours");
  });

  it("the model sheet: ready providers, the measured models, the live list, a pick saved by its id", async () => {
    const { mock, root } = await open("models");
    await click(buttonNamed(root, /^nemotron-3-ultra/));
    const sheet = document.querySelector<HTMLDialogElement>("dialog.st-sheet")!;
    expect(sheet).toBeTruthy();
    expect(sheet.querySelector("h2")?.textContent).toBe("Model for new chats");
    const left = sheet.querySelector(".st-sheet-left")!.textContent!;
    // Ready first, the providers with no key after; NVIDIA's key comes from this computer: no variable named.
    expect(left.indexOf("Ready")).toBeLessThan(left.indexOf("No key yet"));
    expect(left.indexOf("OpenRouter")).toBeLessThan(left.indexOf("No key yet"));
    expect(left.indexOf("Anthropic")).toBeGreaterThan(left.indexOf("No key yet"));
    expect(sheet.textContent).not.toContain("NVIDIA_API_KEY");
    expect(sheet.textContent).toContain("Measured with Haecceity");
    expect(sheet.textContent).toContain("Asked integrate.api.nvidia.com for its list just now.");
    expect(sheet.querySelector('.st-mpick[aria-pressed="true"]')?.textContent).toContain("nemotron-3-ultra");
    // A model of the provider's own list: saved by its id, with the line for a model Haecceity has not measured.
    await click(buttonNamed(sheet, /^moonshotai\/kimi-k2-instruct|kimi-k2-instruct/));
    expect(mock.settingsHost!.writes.at(-1)).toMatchObject({ key: "model", value: "moonshotai/kimi-k2-instruct" });
    expect(document.querySelector("dialog.st-sheet")).toBeNull();
    await settle(20);
    const note = root.querySelector('[data-row="model"]')!.textContent!;
    expect(note).toContain("Saved. New chats use it.");
    expect(note).toContain("Haecceity has not measured this model: it uses general settings for it.");
  });

  it("another provider's list, a search, and a model that is not listed", async () => {
    const { mock, root } = await open("models");
    await click(buttonNamed(root, /^nemotron-3-ultra/));
    const sheet = document.querySelector<HTMLDialogElement>("dialog.st-sheet")!;
    await click(buttonNamed(sheet, /^OpenRouter/));
    expect(sheet.textContent).toContain("Also offered by OpenRouter");
    expect(sheet.textContent).toContain("openrouter/openai/gpt-5");
    await typeIn(sheet.querySelector<HTMLInputElement>('input[type="search"]')!, "gpt");
    expect([...sheet.querySelectorAll(".st-mid")].map((c) => c.textContent)).toEqual(["openrouter/openai/gpt-5"]);
    // A slip is said before anything is sent; a well-formed id of a provider that exists is saved as typed.
    const field = sheet.querySelector<HTMLInputElement>('input[aria-label="The id of a model that is not listed"]')!;
    await typeIn(field, "acme chat");
    await click(buttonNamed(sheet, "Use it"));
    expect(sheet.querySelector('[role="alert"]')?.textContent).toContain("no spaces");
    expect(mock.settingsHost!.writes).toEqual([]);
    await typeIn(field, "acme/unlisted-chat-1");
    await click(buttonNamed(sheet, "Use it"));
    expect(mock.settingsHost!.writes.at(-1)).toMatchObject({ key: "model", value: "openrouter/acme/unlisted-chat-1" });
  });

  it("a provider with no key yet offers its key step; a list that did not answer says so and asks again", async () => {
    const { root } = await open("models", options({ ready: "all", check: "offline" }));
    await click(buttonNamed(root, /^nemotron-3-ultra/));
    const sheet = document.querySelector<HTMLDialogElement>("dialog.st-sheet")!;
    expect(sheet.textContent).toContain("NVIDIA did not answer, so its own list is not here. The measured models above still work.");
    expect(buttonNamed(sheet, "Ask again")).toBeTruthy();
    await click(buttonNamed(sheet, /^Anthropic/));
    expect(sheet.textContent).toContain("Anthropic has no key yet.");
    expect(sheet.querySelector('input[type="search"]')).toBeNull();
    await click(buttonNamed(sheet, "Add a key"));
    expect(pages.getState().page).toBe("setup");
  });

  it("the providers table: the key's source in words, no variable and no file; Details holds the variable", async () => {
    const { root } = await open("providers");
    const table = root.querySelector('table[aria-label="Providers"]')!;
    const nvidia = [...table.querySelectorAll("tbody tr")].find((r) => r.textContent?.startsWith("NVIDIA"))!;
    expect(nvidia.textContent).toContain("Ready");
    expect(nvidia.textContent).toContain("integrate.api.nvidia.com");
    expect(nvidia.textContent).toContain("This computer already provides a key for NVIDIA. It is used first; a key saved here is used when that one is gone.");
    const openrouter = [...table.querySelectorAll("tbody tr")].find((r) => r.textContent?.startsWith("OpenRouter"))!;
    expect(openrouter.textContent).toContain("Saved here on 21 Dec.");
    expect(buttonNamed(openrouter, "Replace the key for OpenRouter")).toBeTruthy();
    const anthropic = [...table.querySelectorAll("tbody tr")].find((r) => r.textContent?.startsWith("Anthropic"))!;
    expect(anthropic.textContent).toContain("No key yet");
    expect(buttonNamed(anthropic, "Add a key for Anthropic")).toBeTruthy();
    const body = root.querySelector(".sbody")!.textContent!;
    for (const bad of ["NVIDIA_API_KEY", "OPENROUTER_API_KEY", "keys.json", "hae.jsonc", "hae models", "{env:", "your environment"]) expect(body, bad).not.toContain(bad);
    // The timeouts follow, for every provider.
    expect(body).toContain("For every provider");
    expect(root.querySelector('[data-row="provider.connect_timeout_ms"]')).not.toBeNull();
    // A provider's sheet: its facts; the variable only under Details.
    await click(buttonNamed(nvidia, "NVIDIA"));
    expect(root.querySelector(".st-provsheet h2")?.textContent).toBe("NVIDIA");
    expect(root.textContent).toContain("This computer provides this provider's key, so its address is not changed from this page.");
    expect(root.textContent).not.toContain("NVIDIA_API_KEY");
    await click(root.querySelectorAll<HTMLElement>(".st-provsheet .st-quiet")[0]!);
    expect(root.querySelector(".st-provsheet dl")?.textContent).toContain("NVIDIA_API_KEY");
    await click(buttonNamed(root, "‹ Providers and keys"));
    expect(root.querySelector('table[aria-label="Providers"]')).not.toBeNull();
  });
});
