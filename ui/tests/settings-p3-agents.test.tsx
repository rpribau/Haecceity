// P3 (map-SETTINGS §4): the rows of agents, commands, helpers and instruction files, one case a row named by its key
// (a person's change sends the value, a script's sends nothing; a confirmed one writes nothing before the confirm; Reset
// removes), and the lists, sheets and forms around them. jsdom has no trusted events: `trustAll` stands in for the gesture.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS } from "../e2e/mock-wire";
import { FILE_WHY, p3Options } from "../e2e/settings-p3-fixtures";
import type { JsonValue } from "../src/gen";
import type { SettingsTab } from "../src/state/dialogs";
import { BUILT_IN_AGENTS } from "../src/pages/settings/agents/Agents";
import { loadSettings, settingsData } from "../src/pages/settings/data";
import { wordsFor } from "../src/pages/settings/Row";
import { confirmPending, notes, pending } from "../src/pages/settings/save";
import { Settings } from "../src/pages/settings/Settings";
import { closeSheet } from "../src/pages/settings/sheet";
import { start, controller } from "../src/start";
import { openPage } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";

let trustAll = true;
vi.mock("../src/dialogs/gesture", async (orig) => {
  const real = await orig<typeof import("../src/dialogs/gesture")>();
  return { ...real, trustedOk: (e: { isTrusted: boolean }) => trustAll || real.trustedOk(e) };
});

const frame = () => new Promise((r) => setTimeout(r, 30));
async function settle(n = 4) {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
}

async function open(tab: "agents" | "memory" = "agents", options = p3Options) {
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
  act(() => openPage("settings", tab));
  const root = await mount(<Settings tab={tab} />);
  await settle();
  return { wire, root, writes: () => wire.settingsHost!.writes };
}

const buttons = (el: Element) => [...el.querySelectorAll("button")];
const button = (el: Element, name: string) => buttons(el).find((b) => b.textContent === name || b.getAttribute("aria-label") === name)!;
const click = async (el: HTMLElement) => {
  act(() => el.click());
  await settle();
};
const setValue = (el: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement, value: string) => {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement : el instanceof HTMLSelectElement ? HTMLSelectElement : HTMLInputElement;
  act(() => {
    Object.getOwnPropertyDescriptor(proto.prototype, "value")!.set!.call(el, value);
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
};
const enter = async (el: HTMLElement) => {
  act(() => void el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  await settle();
};
const confirm = async () => {
  await act(async () => void (await new Promise((r) => setTimeout(r, 320))));
  await act(async () => confirmPending(wordsFor({ models: [], agents: [] })));
  await settle();
};

afterEach(() => {
  controller?.stop();
  trustAll = true;
  closeSheet();
  act(() => openPage(null));
  document.body.innerHTML = "";
});

type Act = (row: HTMLElement) => Promise<void>;
const typed = (v: string): Act => async (row) => {
  const field = row.querySelector<HTMLInputElement>("input")!;
  setValue(field, v);
  await enter(field);
};
const long = (v: string): Act => async (row) => {
  setValue(row.querySelector("textarea")!, v);
  await click(button(row, "Save"));
};
const picked = (v: string): Act => async (row) => setValue(row.querySelector("select")!, v) ?? (await settle());
const pressed = (name: string): Act => async (row) => click(button(row, name) ?? [...row.querySelectorAll('[role="radio"]')].find((b) => b.textContent === name));
const toggled: Act = async (row) => click(row.querySelector<HTMLElement>('[role="switch"]')!);
const pairs: Act = async (row) => {
  setValue(row.querySelector<HTMLInputElement>('input[aria-label="Value 1"]')!, "2");
  await click(button(row, "Save"));
};

interface Case {
  key: string;
  row: string;
  act: Act;
  value: JsonValue;
  /** Asked for: nothing is written before the confirm. */
  asks?: boolean;
}

const agentCases: Case[] = [
  { key: "agent.*.description", row: "agent-description", act: typed("Checks the tests"), value: "Checks the tests", asks: true },
  { key: "agent.*.mode", row: "agent-mode", act: pressed("As a helper"), value: "subagent", asks: true },
  { key: "agent.*.model", row: "agent-model", act: picked("nvidia/small"), value: "nvidia/small", asks: true },
  { key: "agent.*.prompt", row: "agent-prompt", act: long("Review the diff."), value: "Review the diff.", asks: true },
  { key: "agent.*.steps", row: "agent-steps", act: typed("20"), value: 20, asks: true },
  { key: "agent.*.temperature", row: "agent-temperature", act: typed("0.5"), value: 0.5 },
  { key: "agent.*.top_p", row: "agent-top_p", act: typed("0.9"), value: 0.9 },
  { key: "agent.*.enable_thinking", row: "agent-enable_thinking", act: pressed("Off"), value: false },
  { key: "agent.*.parallel_tool_calls", row: "agent-parallel_tool_calls", act: pressed("On"), value: true },
  { key: "agent.*.hidden", row: "agent-hidden", act: toggled, value: true },
  { key: "agent.*.disable", row: "agent-disable", act: toggled, value: true },
  { key: "agent.*.instructions", row: "agent-instructions", act: pressed("Off"), value: false },
];
const commandCases: Case[] = [
  { key: "command.*.template", row: "command-template", act: long("Ship it all"), value: "Ship it all", asks: true },
  { key: "command.*.description", row: "command-description", act: typed("Ships"), value: "Ships" },
  { key: "command.*.agent", row: "command-agent", act: picked("build"), value: "build", asks: true },
  { key: "command.*.model", row: "command-model", act: picked("nvidia/small"), value: "nvidia/small", asks: true },
];
const sectionCases: (Case & { tab?: SettingsTab })[] = [
  { key: "subagents.explore", row: "subagents.explore", act: pressed("Always"), value: "on", asks: true },
  { key: "subagents.parallel", row: "subagents.parallel", act: typed("5"), value: 5, asks: true },
  { key: "subagents.parallel_by_provider", row: "subagents.parallel_by_provider", act: pairs, value: { nvidia: 2 }, asks: true },
  { key: "subagents.batch", row: "subagents.batch", act: toggled, value: true, asks: true },
  { key: "subagents.per_turn", row: "subagents.per_turn", act: typed("9"), value: 9, asks: true },
  { key: "subagents.tokens_per_turn", row: "subagents.tokens_per_turn", act: pressed("No limit"), value: 0, asks: true },
  { key: "subagents.seconds", row: "subagents.seconds", act: typed("900"), value: 900, asks: true },
  { key: "subagents.result_bytes", row: "subagents.result_bytes", act: typed("16"), value: 16_384, asks: true },
  {
    key: "instructions",
    row: "instructions",
    tab: "memory",
    act: async (row) => {
      setValue(row.querySelector("input")!, "docs/style.md");
      await click(button(row, "Add"));
    },
    value: ["docs/style.md"],
    asks: true,
  },
];

/** A script's act sends nothing; a person's sends the value (after the confirm when asked); Reset removes it. */
async function check(c: Case, root: HTMLElement, writes: () => { key: string; value: JsonValue | undefined; confirmed: boolean }[], key: string) {
  const row = () => root.querySelector<HTMLElement>(`[data-row="${c.row}"]`)!;
  trustAll = false;
  await c.act(row());
  expect(writes(), "a script's").toEqual([]);
  expect(pending.getState().current).toBeNull();
  expect(row().textContent).toContain("Not saved");
  trustAll = true;
  await c.act(row());
  if (c.asks) {
    expect(writes(), "before the confirm").toEqual([]);
    expect(pending.getState().current).not.toBeNull();
    await confirm();
    expect(writes()).toEqual([{ key, value: c.value, confirmed: true }]);
  } else {
    expect(writes()).toEqual([{ key, value: c.value, confirmed: false }]);
    await click(button(row(), "Reset"));
    expect(writes().at(-1)).toEqual({ key, value: undefined, confirmed: false });
  }
}

describe("an agent's rows", () => {
  it.each(agentCases)("$key", async (c) => {
    const { root, writes } = await open();
    await click(button(root, "Open reviewer"));
    await check(c, root, writes, c.key.replace("*", "reviewer"));
  });
});

describe("a command's rows", () => {
  it.each(commandCases)("$key", async (c) => {
    const { root, writes } = await open();
    await click(button(root, "Open ship"));
    await check(c, root, writes, c.key.replace("*", "ship"));
  });
});

describe("the helpers' and the instruction rows", () => {
  it.each(sectionCases)("$key", async (c) => {
    const { root, writes } = await open(c.tab === "memory" ? "memory" : "agents");
    await check(c, root, writes, c.key);
  });

  it("the lines above the helpers say that raising a limit asks", async () => {
    const { root } = await open();
    expect(root.textContent).toContain("These limits keep helpers in check when nobody is watching: raising one asks first.");
  });
});

const items = (root: Element, label: string) => [...root.querySelectorAll(`ul[aria-label="${label}"] > li`)] as HTMLElement[];
const names = (lis: HTMLElement[]) => lis.map((li) => li.querySelector("b, .st-link")!.textContent);

describe("the lists", () => {
  it("built in, yours, made as a file and the project's: only the first two open", async () => {
    const { root } = await open();
    const agents = items(root, "Agents");
    expect(names(agents)).toEqual(["build", "explore", "learn", "hae-init", "hae-review", "filed", "reviewer", "theirs"]);
    const opens = (name: string) => !!button(root, `Open ${name}`);
    expect([opens("build"), opens("reviewer"), opens("filed"), opens("theirs")]).toEqual([true, true, false, false]);
    expect(agents[5]!.textContent).toContain(FILE_WHY);
    expect(agents[7]!.textContent).toContain("This project's.");
  });

  it("a snippet is not a command here, and a project's command that waits has Review", async () => {
    const { root } = await open();
    act(() =>
      slot.setState({
        trust: [{ item: { kind: "command", id: "deploy", sources: [], env_reads: [], files: {}, cwd_resolved: null, template: "x", shell: [], agent: null }, hash: "h", status: "pending", changed: [], content_not_bound: false, request: {} as never }],
      }),
    );
    await settle();
    const commands = items(root, "Your commands");
    expect(names(commands)).toEqual(["deploy", "ship"]);
    expect(commands[0]!.textContent).toContain("Waits in Review");
    expect(button(commands[0]!, "Review")).toBeTruthy();
    expect(button(commands[0]!, "Open deploy")).toBeUndefined();
  });

  it("the built-in agents are the program's own", () => {
    const source = readFileSync(join(process.cwd(), "..", "crates/hae-config/src/discover.rs"), "utf8");
    const listed = /BUILTIN_AGENTS: &\[&str\] = &\[([^\]]*)\]/.exec(source)![1]!;
    expect(Object.keys(BUILT_IN_AGENTS).sort()).toEqual([...listed.matchAll(/"([^"]+)"/g)].map((m) => m[1]).sort());
  });
});

describe("the sheets", () => {
  it("a built-in has no Remove; build is not turned off, and the other four say where they are used", async () => {
    const { root } = await open();
    await click(button(root, "Open build"));
    expect(buttons(root).some((b) => b.textContent?.startsWith("Remove "))).toBe(false);
    expect(root.querySelector('[data-row="agent-disable"]')).toBeNull();
    expect(root.querySelector('[data-row="agent-mode"] [role="radio"][aria-checked="true"]')?.textContent).toBe("As built in");
    await click(button(root, "‹ Agents and commands"));
    await click(button(root, "Open learn"));
    expect(root.querySelector('[data-row="agent-mode"] .sc')?.textContent).toBe("As a helper");
    expect(root.querySelector('[data-row="agent-hidden"] .sc')?.textContent).toBe("Always");
  });

  it("Open Permissions opens the page on that agent's rules", async () => {
    // The rules field is Permissions' own (P2): the real host names it, this package's pretend one does not.
    const rules = { name: "permission", kind: { kind: "rules" as const }, class: "confirmed" as const, required: false };
    const host = p3Options.settingsHost!;
    const { root } = await open("agents", { ...p3Options, settingsHost: { ...host, maps: host.maps!.map((m) => (m.key === "agent" ? { ...m, fields: [...m.fields, rules] } : m)) } });
    await click(button(root, "Open explore"));
    await click(button(root, "Open Permissions"));
    const page = await mount(<Settings tab="permissions" />);
    await settle();
    expect(page.querySelector<HTMLSelectElement>(".st-agentpick select")!.value).toBe("explore");
  });

  it("a command's text has no Reset, and an empty one is not saved", async () => {
    const { root, writes } = await open();
    await click(button(root, "Open ship"));
    const row = () => root.querySelector<HTMLElement>('[data-row="command-template"]')!;
    expect(button(row(), "Reset")).toBeUndefined();
    await long("")(row());
    expect(row().textContent).toContain("A command needs its text. Nothing was saved.");
    expect([writes(), pending.getState().current]).toEqual([[], null]);
  });

  it("what is typed in a long text stays when the confirmation is cancelled", async () => {
    const { root } = await open();
    await click(button(root, "Open reviewer"));
    await long("A long instruction")(root.querySelector('[data-row="agent-prompt"]')!);
    expect(pending.getState().current).not.toBeNull();
    act(() => pending.setState({ current: null }));
    await settle();
    expect(root.querySelector("textarea")!.value).toBe("A long instruction");
  });

  it("Remove takes an agent away and goes back to the list", async () => {
    const { root, writes } = await open();
    await click(button(root, "Open reviewer"));
    await click(button(root, "Remove reviewer"));
    expect(writes()).toEqual([{ key: "agent.reviewer", value: undefined, confirmed: false }]);
    expect(names(items(root, "Agents"))).not.toContain("reviewer");
  });
});

describe("the forms", () => {
  it("an agent is sent whole on Next, after its name is checked; Cancel on the confirmation keeps the form", async () => {
    const { root, writes } = await open();
    await click(button(root, "Add an agent"));
    const field = (label: string) => [...root.querySelectorAll<HTMLElement>(".st-field")].find((l) => l.querySelector("span")!.textContent === label)!;
    const next = () => click(button(root, "Next"));
    await next();
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("Give it a name.");
    for (const [name, said] of [["no spaces", "A name is 1 to 32"], ["Build", "There is one named Build already."], ["reviewer", "There is one named reviewer already."]] as const) {
      setValue(field("Name").querySelector("input")!, name);
      await next();
      expect(root.querySelector('[role="alert"]')?.textContent).toContain(said);
    }
    setValue(field("Name").querySelector("input")!, "tester");
    setValue(field("Its instructions").querySelector("textarea")!, "Run the tests.");
    await next();
    expect(pending.getState().current?.view.title).toBe("Add the agent tester?");
    expect(writes()).toEqual([]);
    act(() => pending.setState({ current: null }));
    await settle();
    expect(field("Name").querySelector("input")!.value).toBe("tester");
    await next();
    await confirm();
    expect(writes()).toEqual([{ key: "agent.tester", value: { prompt: "Run the tests." }, confirmed: true }]);
    expect(names(items(root, "Agents"))).toContain("tester");
  });

  it("a command needs a name of its own and its text", async () => {
    const { root, writes } = await open();
    await click(button(root, "Add a command"));
    const nameField = () => root.querySelector<HTMLInputElement>("#new-name")!;
    const next = () => click(button(root, "Next"));
    setValue(nameField(), "/ship");
    await next();
    expect(root.querySelector('[role="alert"]')?.textContent).toContain("There is one named ship already.");
    setValue(nameField(), "/release");
    await next();
    expect(root.querySelector('[role="alert"]')?.textContent).toBe("Type the command's text.");
    setValue(root.querySelector("textarea")!, "Release $ARGUMENTS");
    await next();
    await confirm();
    expect(writes()).toEqual([{ key: "command.release", value: { template: "Release $ARGUMENTS" }, confirmed: true }]);
  });
});
