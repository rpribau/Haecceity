// P0 (map-SETTINGS §3, §4): the shared controls and the frame the later packages use, and the list that no longer
// copies a project's entries into the person's file. jsdom has no trusted events: `trustAll` stands in for the gesture.
import { defFor, SECTIONS } from "../src/pages/settings/sections";
import { act, type ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import { hostFixture, settingsOptions } from "../e2e/settings-fixtures";
import type { HostRowFixture } from "../e2e/settings-host";
import { absentRow, loadSettings, settingsData, shownKey } from "../src/pages/settings/data";
import { EntryList, EntrySheet, NewEntry } from "../src/pages/settings/entries";
import { Row } from "../src/pages/settings/Row";
import { confirmPending, notes, pending } from "../src/pages/settings/save";
import { readValue } from "../src/pages/settings/controls/maps";
import { closeSheet, openSheet, sheetView } from "../src/pages/settings/sheet";
import { wordsFor } from "../src/pages/settings/Row";
import { start, controller } from "../src/start";
import { openPage } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot, useStore } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

let trustAll = true;
vi.mock("../src/dialogs/gesture", async (orig) => {
  const real = await orig<typeof import("../src/dialogs/gesture")>();
  return { ...real, trustedOk: (e: { isTrusted: boolean }) => trustAll || real.trustedOk(e) };
});

const tri = { kind: "bool" } as const;
const rows: HostRowFixture[] = [
  { key: "agent.build.enable_thinking", pattern: "agent.*.enable_thinking", kind: tri, value: null, default: null },
  { key: "models.m.reasoning", pattern: "models.*.reasoning", kind: { kind: "choice", values: ["low", "high"] }, value: null, default: null },
  { key: "models.m.options", pattern: "models.*.options", kind: { kind: "map", max: 3 }, value: { seed: 7 }, default: null, mine: { seed: 7 } },
  { key: "models.n.options", pattern: "models.*.options", kind: { kind: "map", max: 3 }, value: { a: { b: 1 } }, default: null, mine: { a: { b: 1 } } },
  { key: "subagents.parallel_by_provider", kind: { kind: "map", max: 16 }, value: { nvidia: 2 }, default: { nvidia: 2 } },
  { key: "lsp.servers.zls.command", pattern: "lsp.servers.*.command", kind: { kind: "words", max: 8 }, value: [], default: [], class: "confirmed" },
  { key: "lsp.servers.old.command", pattern: "lsp.servers.*.command", kind: { kind: "words", max: 8 }, value: ["old", "--stdio"], default: [] },
  { key: "agent.filed.prompt", pattern: "agent.*.prompt", kind: { kind: "long_text", max: 100 }, value: "x", default: null, class: "never", why: "Made as a file in your agents folder." },
  { key: "provider.headers", kind: { kind: "secret_map", max: 16 }, value: ["Authorization", "X-Team"], default: null, unset: ["X-Team"], class: "never", why: "A header's value can be a key, so it is not shown or changed here." },
  { key: "web.deny_domains", kind: { kind: "list", max: 64, item_max: 256 }, value: ["theirs.example", "mine.example"], default: [], mine: ["mine.example"], origin: "project", project: "restrict" },
];
const options: MockWireOptions = {
  ...settingsOptions,
  settingsHost: {
    ...hostFixture,
    rows,
    entries: [
      { map: "hooks", rows: (name, value) => [{ key: `hooks.${name}.command`, pattern: "hooks.*.command", path: ["hooks", name, "command"], kind: { kind: "words", max: 8 }, value: (value as { command: string[] }).command, default: [] }], view: (name) => ({ title: `Add the hook ${name}?`, means: ["It runs on this computer."], lines: [] }) },
      { map: "agent", rows: () => [], view: () => ({ title: "", means: [], lines: [] }) },
    ],
  },
};

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 4) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}

async function connect() {
  const wire = createMockWire(options);
  slot.setState(emptySlot);
  settingsData.setState((s) => ({ ...s, host: null, loaded: false }));
  notes.setState({});
  pending.setState({ current: null });
  closeSheet();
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
    await loadSettings(controller!);
  });
  return wire;
}

const env = { models: [], agents: [] };

/** One row as a sheet would draw it, from the host's row. */
function One({ k }: { k: string }) {
  const data = useStore(settingsData, (s) => s);
  const host = data.host?.rows.find((r) => r.key === k);
  return host ? <Row id="r" section="memory" row={{ id: k, label: "The setting", meaning: "", key: host.pattern, none: defFor(host.pattern)?.none }} host={host} env={env} blocked={null} /> : null;
}

async function show(node: ReactNode) {
  const wire = await connect();
  const root = await mount(node);
  await settle();
  return { wire, root, writes: () => wire.settingsHost!.writes };
}

const button = (el: Element, name: string) => [...el.querySelectorAll("button")].find((b) => b.textContent === name)!;
const input = (el: Element, label: string) => el.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;
const click = async (el: HTMLElement) => {
  act(() => el.click());
  await settle();
};
const typeIn = (el: HTMLInputElement, value: string) =>
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, value);
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
const choose = (el: HTMLSelectElement, value: string) =>
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(el, value);
    el.dispatchEvent(new Event("change", { bubbles: true }));
  });

afterEach(() => {
  controller?.stop();
  trustAll = true;
  act(() => openPage(null));
  document.body.innerHTML = "";
});

describe("the shared controls", () => {
  it("yes, no or automatic: Automatic removes the key", async () => {
    const { root, writes } = await show(<One k="agent.build.enable_thinking" />);
    expect([...root.querySelectorAll('[role="radio"]')].map((b) => b.textContent)).toEqual(["Automatic", "On", "Off"]);
    await click(button(root, "Off"));
    await click(button(root, "Automatic"));
    expect(writes()).toEqual([
      { key: "agent.build.enable_thinking", value: false, confirmed: false },
      { key: "agent.build.enable_thinking", value: undefined, confirmed: false },
    ]);
  });

  it("an unset reasoning level says Automatic", async () => {
    const { root, writes } = await show(<One k="models.m.reasoning" />);
    const select = root.querySelector("select")!;
    expect(select.options[0]!.textContent).toBe("Automatic");
    choose(select, "high");
    await settle();
    expect(writes()).toEqual([{ key: "models.m.reasoning", value: "high", confirmed: false }]);
  });

  it("names and values: one save for the whole map, numbers and yes-or-no typed, a name twice refused", async () => {
    expect([readValue("true"), readValue("0.5"), readValue('"3"'), readValue("abc"), readValue("")]).toEqual([true, 0.5, "3", "abc", ""]);
    const { root, writes } = await show(<One k="models.m.options" />);
    expect(button(root, "Save").disabled).toBe(true);
    await click(button(root, "Add"));
    typeIn(input(root, "Name 2"), "seed");
    typeIn(input(root, "Value 2"), "false");
    await click(button(root, "Save"));
    expect(root.textContent).toContain("seed is there twice. Nothing was saved.");
    typeIn(input(root, "Name 2"), "stream");
    expect(root.textContent).toContain("yes or no");
    await click(button(root, "Save"));
    expect(writes()).toEqual([{ key: "models.m.options", value: { seed: 7, stream: false }, confirmed: false }]);
  });

  it("a map with a nested part is only shown", async () => {
    const { root } = await show(<One k="models.n.options" />);
    expect(root.textContent).toContain("This value has parts this page does not edit.");
    expect(root.querySelector(".sc input, .sc button")).toBeNull();
  });

  it("helpers per provider: the names are providers, the values a number in range", async () => {
    const { root, writes } = await show(<One k="subagents.parallel_by_provider" />);
    expect(root.querySelector('select[aria-label="Name 1"]')).not.toBeNull();
    typeIn(input(root, "Value 1"), "9");
    await click(button(root, "Save"));
    expect(root.textContent).toContain("takes 1 to 8");
    typeIn(input(root, "Value 1"), "3");
    await click(button(root, "Save"));
    expect(writes()).toEqual([{ key: "subagents.parallel_by_provider", value: { nvidia: 3 }, confirmed: false }]);
  });

  it("a program and its arguments: sent as words; one already set is not changed in place", async () => {
    const { root } = await show(<One k="lsp.servers.zls.command" />);
    typeIn(root.querySelector("input")!, "zls");
    await click(button(root, "Add an argument"));
    typeIn(input(root, "Argument 1"), "--stdio");
    await click(button(root, "Save"));
    expect(pending.getState().current?.changes[0]?.value).toEqual(["zls", "--stdio"]);
    document.body.innerHTML = "";
    const set = await show(<One k="lsp.servers.old.command" />);
    expect(set.root.textContent).toContain("remove it and add it again");
    expect(set.root.querySelector(".sc input")).toBeNull();
  });

  it("names with a hidden value are listed, each Set or Not set, with the host's sentence", async () => {
    const { root } = await show(<One k="provider.headers" />);
    expect([...root.querySelectorAll(".st-item")].map((li) => li.textContent)).toEqual(["AuthorizationSet", "X-TeamNot set"]);
    expect(root.textContent).toContain("A header's value can be a key");
    expect(root.querySelector(".sc button, .sc input")).toBeNull();
  });

  it("a_list_keeps_the_projects_entries_out_of_your_file", async () => {
    const { root, writes } = await show(<One k="web.deny_domains" />);
    const items = [...root.querySelectorAll(".st-item")];
    expect(items.map((li) => li.querySelector(".st-item-v")!.textContent)).toEqual(["mine.example", "theirs.example"]);
    expect(items[1]!.querySelector("button")).toBeNull();
    typeIn(input(root, "Add to The setting"), "theirs.example");
    await click(button(root, "Add"));
    expect(writes()).toEqual([]);
    typeIn(input(root, "Add to The setting"), "new.example");
    await click(button(root, "Add"));
    expect(writes()).toEqual([{ key: "web.deny_domains", value: ["mine.example", "new.example"], confirmed: false }]);
  });

  it("a row of a field no file holds yet", async () => {
    await connect();
    const data = { ...settingsData.getState(), host: { ...settingsData.getState().host!, maps: [{ key: "forge", path: ["forge"], ids: [], fields: [{ name: "kind", kind: { kind: "choice" as const, values: ["gitea"] }, class: "confirmed" as const, required: true }], id: "name" as const, add: "confirmed" as const, page: true }] } };
    expect(absentRow(data, "forge", "git.example.com", "kind")).toMatchObject({ key: 'forge."git.example.com".kind', path: ["forge", "git.example.com", "kind"], h: "absent", class: "confirmed" });
    expect(absentRow(data, "forge", "x", "nope")).toBeUndefined();
    expect(shownKey(["a", "b c"])).toBe('a."b c"');
  });
});

describe("the entry list and the sheet frame", () => {
  it("lists entries: an entry of another has no Open", async () => {
    const opened: string[] = [];
    const { root } = await show(<EntryList label="Hooks" blocked={null} empty="No hooks." add="Add a hook" onAdd={() => opened.push("add")} entries={[{ id: "fmt", line: "cargo fmt", onOpen: () => opened.push("fmt") }, { id: "theirs", line: "make", origin: "project" }]} />);
    expect([...root.querySelectorAll("li")].map((li) => li.querySelectorAll("button").length)).toEqual([2, 0]);
    await click(button(root, "Open"));
    await click(button(root, "Add a hook"));
    expect(opened).toEqual(["fmt", "add"]);
  });

  it("a new entry is sent whole on Next; it closes on its own confirmed answer, and Remove on its own", async () => {
    const done: string[] = [];
    let asked: string | { map: string; id: string; value: { command: string[] } } = "Give it a name.";
    const form = <NewEntry section="code" back="Code helpers" title="Add a hook" env={env} onBack={() => {}} onDone={() => done.push("added")} ask={() => asked}>{null}</NewEntry>;
    const { root, writes } = await show(form);
    expect(document.activeElement?.textContent).toBe("Add a hook");
    await click(button(root, "Next"));
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("Give it a name.");
    asked = { map: "hooks", id: "fmt", value: { command: ["cargo", "fmt"] } };
    await click(button(root, "Next"));
    expect(pending.getState().current?.view.title).toBe("Add the hook fmt?");
    expect(writes()).toEqual([]);
    await act(async () => void (await new Promise((r) => setTimeout(r, 320))));
    await act(async () => confirmPending(wordsFor(env)));
    await settle();
    expect(done).toEqual(["added"]);
    document.body.innerHTML = "";
    const sheet = await mount(<EntrySheet section="code" back="Code helpers" title="fmt" line="Runs after a turn." rows={[]} remove={{ map: "hooks", id: "fmt" }} env={env} blocked={null} onBack={() => done.push("closed")} />);
    await settle();
    expect(done).toEqual(["added"]);
    await click(button(sheet, "Remove fmt"));
    expect(done.at(-1)).toBe("closed"); // the form above is still mounted here; the page closes it
    expect(writes().map((w) => [w.key, w.value === undefined])).toEqual([["hooks.fmt", false], ["hooks.fmt", true]]);
  });

  it("an entry made as a file is not removed: the refusal is said and the sheet stays", async () => {
    const closed: string[] = [];
    const { root, writes } = await show(<EntrySheet section="agents" back="Agents" title="filed" line="Made as a file." rows={[]} remove={{ map: "agent", id: "filed" }} env={env} blocked={null} onBack={() => closed.push("closed")} />);
    await click(button(root, "Remove filed"));
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("Made as a file in your agents folder.");
    expect([closed, writes()]).toEqual([[], []]);
  });

  it("one sheet is open at a time and leaving the section closes it", async () => {
    await connect();
    act(() => openPage("settings", "code"));
    openSheet("code", () => null);
    expect(sheetView.getState().open?.section).toBe("code");
    act(() => openPage("settings", "memory"));
    await settle();
    expect(sheetView.getState().open).toBeNull();
  });
});

describe("the rows of P0", () => {
  it("installing a skill and the terminal's keys have their own parts; the rest of §0.1's tags are gone", () => {
    const all = SECTIONS.flatMap((s) => s.rows);
    expect(all.find((r) => r.id === "tui.keybinds")?.later).toBeUndefined();
    expect(all.find((r) => r.id === "skills-install")?.control?.name).toBe("InstallSkill");
    expect(all.find((r) => r.id === "forges")?.wide).toBe(true);
    expect(all.find((r) => r.id === "team.board_write")?.meaning).toBe("");
  });
});
