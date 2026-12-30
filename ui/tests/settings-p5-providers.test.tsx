// Package P5 of map-SETTINGS (Add a provider), against the pretend host: the three-step form sends one whole entry that
// the host confirms, a provider of your own is shown and removed, and one in use or with a saved key is not.
import { readFileSync } from "node:fs";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { configData, settingsOptions } from "../e2e/settings-fixtures";
import { p5Fixture } from "../e2e/settings-p5-fixtures";
import type { HostRowFixture, SettingsHostFixture } from "../e2e/settings-host";
import type { SetupFixture } from "../e2e/setup-fixtures";
import type { SetupProvider } from "../src/gen";
import { settingsData } from "../src/pages/settings/data";
import { BUILT_IN } from "../src/pages/settings/providers/builtin";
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

function Place() {
  const tab = useStore(pages, (s) => s.tab);
  return tab ? <Settings tab={tab} /> : null;
}

async function open(fixture: SettingsHostFixture, setup: SetupFixture, config: unknown = configData) {
  const tab = "providers" as const;
  const mock = createMockWire({ ...settingsOptions, setup, settingsHost: fixture, settings: { ...settingsOptions.settings, config } } as MockWireOptions);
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

const field = (root: Element, label: string) => root.querySelector(`#${[...root.querySelectorAll("label")].find((l) => l.textContent === label)!.htmlFor}`);
const problem = (root: Element) => root.querySelector("[role=alert]")?.textContent ?? "";

const LAB: SetupProvider = { id: "lab", label: "lab", key_vars: [], key: "not_set", local: false, main: false, host: "https://llm.lab.example" };
const LAB_ROWS: HostRowFixture[] = [{ key: "providers.lab.base_url", kind: { kind: "text", max: 2048 }, value: "https://llm.lab.example", default: null, mine: "https://llm.lab.example", applies: "next_start", class: "confirmed" }];

async function form(name: string, address: string) {
  const o = await open(p5Fixture(), { ready: "none" });
  await click(button(o.root, "Add a provider"));
  await type(field(o.root, "Name"), name);
  await type(field(o.root, "Address"), address);
  await click(button(o.root, "Next"));
  return o;
}

describe("Add a provider (P5)", () => {
  it("sends one whole entry, and writes nothing before the host's confirmation", async () => {
    const { mock, root } = await form("lab", "https://llm.lab.example/v1");
    expect(root.textContent).toContain("Chats can use it after Haecceity starts again.");
    await click(button(root, "Anthropic"));
    gesture.trusted = false;
    await click(button(root, "Next"));
    expect(pending.getState().current, "a script's Next asks nothing").toBeNull();
    gesture.trusted = true;
    await click(button(root, "Next"));
    expect(mock.settingsHost!.writes, "nothing before the confirm").toEqual([]);
    await confirm();
    expect(mock.settingsHost!.writes).toEqual([{ key: "providers.lab", value: { base_url: "https://llm.lab.example/v1", dialect: "anthropic_messages" }, confirmed: true }]);
  });

  it("writes `[]` for one that needs no key, which plain http to another computer must be", async () => {
    const { mock, root } = await form("box", "http://box.lan:8000/v1");
    await click(button(root, "Next"));
    expect(problem(root)).toContain("never sent over plain http");
    await click(root.querySelector('[aria-label="It needs a key"]'));
    await click(button(root, "Next"));
    await confirm();
    expect(mock.settingsHost!.writes.at(-1)!.value).toEqual({ base_url: "http://box.lan:8000/v1", api_key_env: [] });
  });

  it("asks for another name or address before anything is sent", async () => {
    const { root } = await form("OpenAI", "https://llm.lab.example/v1");
    expect(problem(root)).toContain("already");
    await type(field(root, "Name"), "my lab");
    await click(button(root, "Next"));
    expect(problem(root)).toContain("letters, digits");
    await type(field(root, "Name"), "lab");
    for (const bad of ["llm.lab.example", "https://me:pw@llm.lab.example", "file:///etc/passwd"]) {
      await type(field(root, "Address"), bad);
      await click(button(root, "Next"));
      expect(problem(root), bad).toContain("starting with https://");
    }
  });

  const sheet = async (p: SetupProvider, config: unknown = configData) => {
    const o = await open(p5Fixture(LAB_ROWS), { ready: "none", own: [p] }, config);
    act(() => openProvider(p.id));
    await settle();
    return o;
  };

  it("a provider of your own says it is used with no key, and is removed", async () => {
    const { mock, root } = await sheet(LAB);
    expect(root.textContent).toContain("No key saved");
    expect(root.textContent).toContain("Used with no key until you save one here.");
    await click(button(root, "Remove lab"));
    expect(mock.settingsHost!.writes).toEqual([{ key: "providers.lab", value: undefined, confirmed: false }]);
    expect(root.querySelector('[aria-label="Providers"]'), "back at the table").not.toBeNull();
  });

  it("is not removed while its key is saved here or something uses it", async () => {
    const saved = await sheet({ ...LAB, key: "set", key_source: "file" });
    expect((button(saved.root, "Remove lab") as HTMLButtonElement).disabled).toBe(true);
    expect(saved.root.textContent).toContain("remove its saved key first");
    controller?.stop();
    closeSheet();
    document.body.innerHTML = "";
    const config = { ...configData, settings: configData.settings.map((s) => (s.key === "fallback_models" ? { ...s, value: ["lab/m1"] } : s)) };
    const used = await sheet(LAB, config);
    expect((button(used.root, "Remove lab") as HTMLButtonElement).disabled).toBe(true);
    expect(used.root.textContent).toContain("stop using it first: fallback m1");
  });

  it("a built-in provider has no Remove, and the built-in list is the program's", async () => {
    const o = await open(p5Fixture(), { ready: "none" });
    act(() => openProvider("openai"));
    await settle();
    expect(button(o.root, "Remove openai")).toBeUndefined();
    const rust = readFileSync("../crates/hae-config/src/providers.rs", "utf8");
    const table = rust.slice(rust.indexOf("pub const BUILTIN_PROVIDERS"), rust.indexOf("/// The built-in provider that drives"));
    const ids = [...table.matchAll(/row\(\s*(?:"([\w-]+)"|(\w+)),/g)].map((m) => m[1] ?? (m[2] === "DEFAULT_PROVIDER" ? "nvidia" : "claude-subscription"));
    expect([...ids].sort()).toEqual([...BUILT_IN].sort());
  });
});
