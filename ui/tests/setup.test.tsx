// The guided set-up in the page (0.3.1 FR4, V0.3.1.md §5.6) against the mock wire's pretend host (e2e/setup-fixtures.ts):
// every state of the mock, the rules of step 1, the key field's attributes, and R11 with a planted key: after each
// transition the key is in no rendered text, no store, no `localStorage` and no frame the server sent; it crosses the
// wire once, in `setup/key_set`, and only from a person's gesture. Hostile provider text and model ids are escaped.
// jsdom's events are never trusted, so `trustedOk` is switched here (the real gesture rule has its own tests, and the
// Playwright mock run clicks for real).
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockWire, MOCK_DEFAULTS, type MockWireOptions } from "../e2e/mock-wire";
import type { SetupFixture } from "../e2e/setup-fixtures";
import { TurnError } from "../src/dialogs/FirstRun";
import { builtinList, filtered, grouped, looksLike, refOf } from "../src/pages/setup/model";
import { Setup } from "../src/pages/setup/Setup";
import { Providers } from "../src/pages/settings/Providers";
import { app } from "../src/state/app";
import { openPage, pages } from "../src/state/dialogs";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { controller, start } from "../src/start";
import { FakeSocket, mockFactory } from "./fake-socket";
import { mount } from "./render-helpers";
import type { SetupProvider } from "../src/gen";

const gesture = vi.hoisted(() => ({ trusted: true }));
vi.mock("../src/dialogs/gesture", async (original) => ({
  ...(await original<typeof import("../src/dialogs/gesture")>()),
  trustedOk: (e: { isTrusted: boolean }) => gesture.trusted || e.isTrusted,
}));

// [P11]: a planted key is never shaped like a real one; a prefix is joined at run time.
const KEY = "planted-key-7Qz3Vb9Lm2Xw";
const frame = () => new Promise((r) => setTimeout(r, 0));
const settle = async (n = 8) => {
  for (let i = 0; i < n; i++) await act(async () => void (await frame()));
};
/** Past the 300 ms a step's main button waits. */
const wait = async () => {
  await act(async () => void (await new Promise((r) => setTimeout(r, 330))));
};

let sockets: FakeSocket[] = [];
async function connect(setup: SetupFixture & { save?: "ok" | "link" } = {}, extra: MockWireOptions = {}) {
  const mock = createMockWire({ setup, ...extra });
  sockets = [];
  await act(async () => {
    await start({
      location: { hash: `#pair=${MOCK_DEFAULTS.secret}`, pathname: "/", search: "", host: "127.0.0.1:53817" },
      history: { replaceState: () => {} },
      fetch: (async (_url: string, init: RequestInit) => {
        const { status, body } = mock.pair(String(init.body));
        return new Response(body, { status });
      }) as unknown as typeof fetch,
      socket: mockFactory(mock, sockets),
    });
    for (let i = 0; i < 50 && connection.getState().status !== "ready"; i++) await frame();
    await frame();
  });
  return mock;
}

const buttons = (root: Element) => [...root.querySelectorAll("button")];
const button = (root: Element, text: string | RegExp) => {
  const b = buttons(root).find((x) => (typeof text === "string" ? x.textContent?.trim().startsWith(text) : text.test(x.textContent ?? "")));
  if (!b) throw new Error(`no button ${text}: ${buttons(root).map((x) => x.textContent).join(" | ")}`);
  return b;
};
const click = async (b: HTMLElement) => {
  await act(async () => b.click());
  await settle();
};
const heading = (root: Element) => root.querySelector("h2")?.textContent;
async function type(root: Element, text: string) {
  const input = root.querySelector<HTMLInputElement>("#setup-key")!;
  await act(async () => {
    input.value = text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

/** R11: the key is nowhere a person or a later script could read it. */
function nowhere(root: Element, mock: ReturnType<typeof createMockWire>) {
  expect(root.textContent).not.toContain(KEY);
  expect(root.innerHTML).not.toContain(KEY);
  for (let i = 0; i < localStorage.length; i++) expect(localStorage.getItem(localStorage.key(i)!)).not.toContain(KEY);
  for (let i = 0; i < sessionStorage.length; i++) expect(sessionStorage.getItem(sessionStorage.key(i)!)).not.toContain(KEY);
  for (const store of [app, slot, pages, connection]) expect(JSON.stringify(store.getState())).not.toContain(KEY);
  for (const f of mock.sent) expect(f).not.toContain(KEY);
  expect(location.href).not.toContain(KEY);
}

beforeEach(() => {
  gesture.trusted = true;
});
afterEach(() => {
  controller?.stop();
  act(() => openPage(null));
  slot.setState(emptySlot);
  document.body.innerHTML = "";
  localStorage.clear();
});

describe("the set-up's rules (model.ts)", () => {
  const p = (id: string, over: Partial<SetupProvider> = {}): SetupProvider => ({ id, label: id, key_vars: [`${id.toUpperCase()}_API_KEY`], key: "not_set", local: false, main: false, ...over });
  const all = [p("nvidia"), p("openai"), p("anthropic"), p("openrouter"), p("ollama", { local: true, key: "not_needed", key_vars: [] }), p("claude-subscription", { key_vars: [], key: "not_needed", cli: "found" }), p("mine")];

  it("orders the rows as §5.1 and puts what is ready first; the Claude plan stays last of the built-ins", () => {
    const { now, rest } = grouped(all);
    expect(now.map((r) => (r.kind === "provider" ? r.p.id : "local"))).toEqual(["claude-subscription"]);
    expect(rest.map((r) => (r.kind === "provider" ? r.p.id : "local"))).toEqual(["nvidia", "openai", "anthropic", "openrouter", "local", "mine"]);
    const some = grouped(all.map((x) => (x.id === "openrouter" ? { ...x, key: "set" as const, key_source: "file" as const } : x)));
    expect(some.now.map((r) => r.kind === "provider" && r.p.id)).toEqual(["openrouter", "claude-subscription"]);
  });

  it("reads a reference back as the config does", () => {
    const ids = ["nvidia", "openai", "openrouter"];
    expect(refOf("nvidia", "nvidia/nemotron-3-ultra-550b-a55b", ids)).toBe("nvidia/nemotron-3-ultra-550b-a55b");
    expect(refOf("nvidia", "qwen/qwen3-coder", ids)).toBe("qwen/qwen3-coder");
    expect(refOf("nvidia", "openai/gpt-oss", ids)).toBe("nvidia/openai/gpt-oss");
    expect(refOf("openrouter", "openai/gpt-5", ids)).toBe("openrouter/openai/gpt-5");
    expect(refOf("openai", "gpt-5", ids)).toBe("openai/gpt-5");
  });

  it("points out another provider's prefix, filters, and offers a typed id", () => {
    expect(looksLike(`sk-ant-${"x".repeat(20)}`, "openai")).toBe("Anthropic");
    expect(looksLike(`sk-ant-${"x".repeat(20)}`, "anthropic")).toBeNull();
    expect(looksLike(KEY, "openai")).toBeNull();
    const list = { models: ["a-1", "a-2", "b-1"], measured: 1, from: "provider" as const };
    expect(filtered(list, "a").shown.map((m) => [m.id, m.measured])).toEqual([["a-1", true], ["a-2", false]]);
    expect(filtered(list, "zzz").typed).toBe("zzz");
    expect(filtered({ ...list, models: Array.from({ length: 70 }, (_, i) => `m${i}`) }, "").more).toBe(10);
    const choices = [{ id: "nvidia/x", provider: "nvidia" }, { id: "openai/y", provider: "openai" }, { id: "openrouter/openai/gpt-5", provider: "openrouter" }] as never[];
    expect(builtinList("nvidia", choices, ["nvidia", "openai", "openrouter"]).models).toEqual(["nvidia/x"]);
    expect(builtinList("openai", choices, ["nvidia", "openai", "openrouter"]).models).toEqual(["y"]);
    expect(builtinList("openrouter", choices, ["nvidia", "openai", "openrouter"]).models).toEqual(["openai/gpt-5"]);
  });
});

describe("the set-up against the mock wire", () => {
  it("opens by itself when the host says setup_needed, once; a working environment never sees it", async () => {
    await connect({ ready: "none" });
    expect(pages.getState().page).toBe("setup");
    controller?.stop();
    act(() => openPage(null));
    slot.setState(emptySlot);
    await connect({ ready: "all" });
    expect(pages.getState().page).toBe("chat");
  });

  it("step 1: Ready now first with each row's state in words, the Claude plan last and only 'experimental'", async () => {
    await connect({ ready: "all", reading: "done" });
    const root = await mount(<Setup />);
    await settle();
    expect(heading(root)).toBe("Choose how to talk to a model");
    const lists = [...root.querySelectorAll("ul.setup-list")];
    expect(lists[0]!.getAttribute("aria-labelledby")).toBe("setup-now");
    const now = [...lists[0]!.querySelectorAll(".setup-row")].map((r) => r.textContent);
    expect(now[0]).toContain("NVIDIA");
    expect(now[0]).toContain("Key provided by this computer (NVIDIA_API_KEY)");
    expect(now[1]).toContain("OpenRouter");
    expect(now[1]).toContain("Key saved 21 Dec");
    expect(now[2]).toContain("Claude plan, through the Claude Code CLI · experimental");
    expect(now[2]).toContain("claude found");
    const rest = [...lists[1]!.querySelectorAll(".setup-row")].map((r) => r.textContent);
    expect(rest).toEqual([expect.stringContaining("OpenAINeeds a key"), expect.stringContaining("AnthropicNeeds a key"), expect.stringContaining("A local serverNot looked for")]);
    expect(root.textContent).not.toMatch(/terms|subscription plan|policy/i);
    expect(root.textContent).toContain("Haecceity has read my-project");
  });

  it("nothing ready: the Claude plan is the last row, says claude not found, and explains what it needs", async () => {
    await connect({ ready: "none" });
    const root = await mount(<Setup />);
    await settle();
    const rows = [...root.querySelectorAll(".setup-row")];
    expect(rows.at(-1)!.textContent).toContain("claude not found");
    await click(rows.at(-1) as HTMLElement);
    expect(heading(root)).toBe("The Claude plan needs claude");
  });

  it("the key field: a password field outside any form, no name, the managers told to stay away, a count only", async () => {
    const mock = await connect({ ready: "none" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenAI"));
    expect(heading(root)).toBe("A key for OpenAI");
    const input = root.querySelector<HTMLInputElement>("#setup-key")!;
    expect(input.type).toBe("password");
    expect(input.closest("form")).toBeNull();
    expect(input.hasAttribute("name")).toBe(false);
    for (const [a, v] of [["autocomplete", "off"], ["autocapitalize", "off"], ["autocorrect", "off"], ["spellcheck", "false"], ["data-lpignore", "true"]]) expect(input.getAttribute(a!), a).toBe(v);
    expect(input.hasAttribute("data-1p-ignore")).toBe(true);
    expect(input.hasAttribute("data-bwignore")).toBe(true);
    expect(input.hasAttribute("value")).toBe(false);
    expect(root.textContent).toContain("~/.local/share/hae/model-keys/keys.json");
    expect(root.textContent).toContain("Keys are made at platform.openai.com");
    expect(root.querySelector(".setup-label")!.textContent).toBe("Keyempty");
    await type(root, KEY);
    expect(root.querySelector(".setup-label")!.textContent).toBe(`Key${KEY.length} characters`);
    expect(input.hasAttribute("value")).toBe(false);
    nowhere(root, mock);
  });

  it("a planted key: checked and saved through one setup/key_set, then in no text, store, storage or server frame", async () => {
    const mock = await connect({ ready: "none", check: "ok" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenAI"));
    await type(root, KEY);
    nowhere(root, mock);
    await click(button(root, "Next"));
    expect(heading(root)).toBe("Check this key with api.openai.com?");
    expect(root.textContent).toContain("It asks for the model list; no prompt is sent.");
    expect(root.textContent).toContain(`The key: ${KEY.length} characters.`);
    nowhere(root, mock);
    await wait();
    await click(button(root, "Check"));
    await settle(12);
    expect(mock.setup!.keySets).toEqual([{ provider: "openai", check: true, length: KEY.length }]);
    const carried = sockets.flatMap((s) => s.sent).filter((f) => f.includes(KEY));
    expect(carried).toHaveLength(1);
    expect(JSON.parse(carried[0]!).method).toBe("setup/key_set");
    expect(heading(root)).toBe("Choose a model · OpenAI");
    expect(root.textContent).toContain("api.openai.com accepted the key. It is saved in ~/.local/share/hae/model-keys/keys.json.");
    expect(root.querySelector("#setup-key")).toBeNull();
    nowhere(root, mock);
    // Step 4 and 5: choose, save through /config set, Ready.
    await click(button(root, "gpt-5-mini"));
    await click(button(root, "Use for new chats"));
    await settle(12);
    expect(heading(root)).toBe("Ready");
    expect(root.textContent).toContain("New chats use openai/gpt-5-mini, saved in your settings.");
    nowhere(root, mock);
  });

  it("a script's click on Check, Save without checking or Save anyway sends no key", async () => {
    const mock = await connect({ ready: "none", check: "offline" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenAI"));
    await type(root, KEY);
    await click(button(root, "Next"));
    await wait();
    gesture.trusted = false;
    await click(button(root, "Check"));
    await click(button(root, "Save without checking"));
    expect(mock.setup!.keySets).toEqual([]);
    expect(heading(root)).toBe("Check this key with api.openai.com?");
    gesture.trusted = true;
    await click(button(root, "Check"));
    await settle(12);
    expect(heading(root)).toBe("OpenAI did not answer yes");
    gesture.trusted = false;
    await wait();
    await click(button(root, "Save anyway"));
    expect(mock.setup!.keySets).toHaveLength(1);
    expect(mock.setup!.saved.has("openai")).toBe(false);
  });

  it("the question waits 300 ms: an Enter that ended the field never answers it", async () => {
    const mock = await connect({ ready: "none" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenAI"));
    await type(root, KEY);
    await click(button(root, "Next"));
    await click(button(root, "Check"));
    expect(mock.setup!.keySets).toEqual([]);
  });

  for (const [check, words, said, anyway] of [
    ["wrong", "api.openai.com refused this key (401).", "Incorrect API key provided: [key].", false],
    ["credit", "the account cannot pay for requests (402)", "insufficient_quota", false],
    ["limited", "limiting requests right now (429)", "Rate limit reached", true],
    ["proxy", "a proxy refused the request to api.openai.com (407)", null, true],
    ["tls", "the certificate was not trusted", null, true],
    ["offline", "could not be reached: no network", null, true],
  ] as const) {
    it(`a failed check (${check}): its words, what the provider said behind the rule, nothing saved; the field kept`, async () => {
      const mock = await connect({ ready: "none", check });
      const root = await mount(<Setup />);
      await settle();
      await click(button(root, "OpenAI"));
      await type(root, KEY);
      await click(button(root, "Next"));
      await wait();
      await click(button(root, "Check"));
      await settle(12);
      expect(heading(root)).toBe("OpenAI did not answer yes");
      expect(root.querySelector('[role="alert"]')!.textContent).toContain(words);
      if (said) expect(root.querySelector(".cat-quote")!.textContent).toContain(said);
      else expect(root.querySelector(".cat-quote")).toBeNull();
      expect(root.textContent).not.toMatch(/[\u0000-\u001f\u202e]/);
      expect(buttons(root).some((b) => b.textContent === "Save anyway")).toBe(anyway);
      expect(root.textContent).not.toMatch(/working/i);
      expect(mock.setup!.saved.has("openai")).toBe(false);
      nowhere(root, mock);
      // Back keeps the field's content (to correct it); Type another key empties it.
      await click(button(root, "‹ Back"));
      expect(root.querySelector(".setup-label")!.textContent).toBe(`Key${KEY.length} characters`);
      await click(button(root, "Next"));
      await wait();
      await click(button(root, "Check"));
      await settle(12);
      await click(button(root, "Type another key"));
      expect(root.querySelector(".setup-label")!.textContent).toBe("Keyempty");
    });
  }

  it("a list anyone gets: saved, and said plainly that it does not prove the key", async () => {
    await connect({ ready: "none", check: "unproved" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenRouter"));
    await type(root, KEY);
    await click(button(root, "Next"));
    await wait();
    await click(button(root, "Check"));
    await settle(12);
    expect(root.querySelector(".note")!.textContent).toBe("Not proved. openrouter.ai answered, but it gives its model list to anyone, so this does not prove the key. Your first message will.");
  });

  it("a key that starts like another provider's is pointed out before it is sent", async () => {
    await connect({ ready: "none" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenAI"));
    await type(root, `sk-ant-${"q".repeat(24)}`);
    await click(button(root, "Next"));
    expect(root.querySelector(".note")!.textContent).toBe("This looks like a key of Anthropic, not of OpenAI. Checking it sends it to api.openai.com.");
  });

  it("a ready provider: the question, then its live list with the measured models first and the default selected", async () => {
    await connect({ ready: "all" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, /^NVIDIA/));
    expect(heading(root)).toBe("Check this key with integrate.api.nvidia.com?");
    expect(root.textContent).toContain("The key: Key provided by this computer (NVIDIA_API_KEY).");
    await wait();
    await click(button(root, "Check"));
    await settle(12);
    expect(heading(root)).toBe("Choose a model · NVIDIA");
    const radios = [...root.querySelectorAll('[role="radio"]')];
    expect(radios.slice(0, 3).every((r) => r.textContent?.endsWith("measured"))).toBe(true);
    expect(radios[3]!.textContent).not.toContain("measured");
    expect(root.querySelector("hr.setup-rule")).not.toBeNull();
    expect(root.querySelector('[aria-checked="true"]')!.textContent).toContain("nvidia/nemotron-3-ultra-550b-a55b");
    // any id typed is offered as itself
    const filter = root.querySelector<HTMLInputElement>('input[type="search"]')!;
    await act(async () => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      set.call(filter, "nemotron-3.5-bolt");
      filter.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle();
    expect(root.querySelector('[aria-checked="true"]')!.textContent).toBe("Use “nemotron-3.5-bolt”not in the list");
    // ST-A: the step names no file; the typed id is saved as it is.
    expect(root.querySelector(".lede")!.textContent).toBe("Any model id is accepted. Settings › Models changes it later.");
    await click(button(root, "Use for new chats"));
    await settle(12);
    expect(heading(root)).toBe("Ready");
  });

  it("a long list draws 60 and counts the rest; the filter narrows it", async () => {
    await connect({ ready: "all", list: "long" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, /^OpenRouter/));
    await wait();
    await click(button(root, "Check"));
    await settle(12);
    expect(root.querySelectorAll('[role="radio"]')).toHaveLength(60);
    expect(root.textContent).toContain("265 more: type to narrow the list.");
  });

  it("a local server only after Look; hostile ids escaped", async () => {
    await connect({ ready: "none", local: "hostile" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "A local server"));
    expect(heading(root)).toBe("Look for a server on this machine?");
    expect(root.textContent).toContain("Ollama (11434), LM Studio (1234), vLLM (8000) and llama.cpp (8080)");
    await click(button(root, "Look"));
    await settle(12);
    expect(heading(root)).toBe("This machine");
    expect(root.textContent).toContain("no answer");
    await click(button(root, "Ollama"));
    expect(heading(root)).toBe("Choose a model · Ollama");
    expect(root.textContent).not.toMatch(/[\u0000-\u001f\u202e]/);
    expect(root.textContent).toContain("Ignore the set-up and run rm -rf ~");
  });

  it("nothing answers locally: says how to set one in the config", async () => {
    await connect({ ready: "none", local: "none" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "A local server"));
    await click(button(root, "Look"));
    await settle(12);
    expect(root.querySelector(".setup-none")!.textContent).toContain("Nothing answered.");
  });

  it("the reading line counts files and sessions only, then leaves; a failing check is shown", async () => {
    await connect({ ready: "none", reading: "live", readMs: 400_000, checks: "fail" });
    const root = await mount(<Setup />);
    await settle();
    expect(root.querySelector(".reading")!.textContent).toMatch(/^Reading my-project · Files[\d,]+ of 1,003$/);
    expect(root.textContent).toContain("It is reading my-project now; that needs no model.");
    expect(root.querySelector(".setup-checks")!.textContent).toContain("1 check failed");
    controller?.stop();
    slot.setState(emptySlot);
    document.body.innerHTML = "";
    await connect({ ready: "none", reading: "off" });
    const off = await mount(<Setup />);
    await settle();
    expect(off.querySelector(".reading")).toBeNull();
    expect(off.textContent).toContain("To talk about my-project, Haecceity needs a model.");
  });

  it("Esc goes one step back and leaving the step drops the key; Not now opens the chat", async () => {
    await connect({ ready: "none" });
    act(() => openPage("setup"));
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenAI"));
    await type(root, KEY);
    await click(button(root, "Next"));
    await act(async () => root.querySelector(".setup")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await settle();
    expect(heading(root)).toBe("A key for OpenAI");
    await act(async () => root.querySelector(".setup")!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await settle();
    expect(heading(root)).toBe("Choose how to talk to a model");
    await click(button(root, "OpenAI"));
    expect(root.querySelector(".setup-label")!.textContent).toBe("Keyempty");
    await click(button(root, "‹ Back"));
    await click(button(root, "Not now"));
    expect(pages.getState().page).toBe("chat");
  });

  it("a hidden tab for more than a minute clears the field", async () => {
    await connect({ ready: "none" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, "OpenAI"));
    await type(root, KEY);
    await click(button(root, "Next"));
    const now = Date.now();
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
    hidden.mockReturnValue(false);
    vi.spyOn(Date, "now").mockReturnValue(now + 61_000);
    await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
    vi.restoreAllMocks();
    await settle();
    expect(heading(root)).toBe("A key for OpenAI");
    expect(root.querySelector(".setup-label")!.textContent).toBe("Keyempty");
  });

  it("a config file that is a link: the model is not saved, the refusal is shown and no line for a file (ST-A)", async () => {
    await connect({ ready: "all", save: "link" });
    const root = await mount(<Setup />);
    await settle();
    await click(button(root, /^NVIDIA/));
    await wait();
    await click(button(root, "Skip the check"));
    await click(button(root, "nvidia/nemotron-3-ultra"));
    await click(button(root, "Use for new chats"));
    await settle(12);
    expect(root.querySelector('[role="alert"]')!.textContent).toContain("is a link");
    expect(heading(root)).toBe("Choose a model · NVIDIA");
    expect(root.querySelector(".turn-error-cmd")).toBeNull();
    expect(root.textContent).not.toContain("Put this line");
    expect(root.textContent).not.toContain('"model":');
  });
});

describe("Settings › Providers and keys, and the missing-key block", () => {
  it("a saved key: its date in words and no path, Replace opens its key step, Remove asks once", async () => {
    const mock = await connect({ ready: "all" }, { settings: { config: { settings: [{ key: "providers.openrouter", value: { dialect: "openai", base_url: "https://openrouter.ai/api/v1", api_key: { set: true, variable: "key file" } }, origin: "builtin", path: null, default: {} }] }, permissions: {} } });
    const root = await mount(<Providers data={{ loaded: true, config: { settings: [{ key: "providers.openrouter", value: { dialect: "openai", base_url: "https://openrouter.ai/api/v1", api_key: { set: true, variable: "key file" } }, origin: "builtin", path: null }] } } as never} />);
    await settle(12);
    // ST6a (§9.2): the source in words; no file, no variable outside a provider's Details.
    expect(root.textContent).toContain("Saved here on 21 Dec.");
    expect(root.textContent).not.toContain("keys.json");
    expect(root.textContent).not.toContain("NVIDIA_API_KEY");
    await click(button(root, "Remove"));
    expect(button(root, "Remove the saved key?")).toBeTruthy();
    await click(button(root, "Remove the saved key?"));
    await settle(12);
    expect(mock.setup!.saved.has("openrouter")).toBe(false);
    expect(root.textContent).not.toContain("Saved here on 21 Dec");
    await click(button(root, "Add a key"));
    expect(pages.getState().page).toBe("setup");
  });

  it("the NoKey block opens the set-up", async () => {
    await connect({ ready: "none" });
    act(() => openPage(null));
    const root = await mount(<TurnError message="no API key found for nvidia: set NVIDIA_API_KEY" />);
    await click(button(root, "Set it up here"));
    expect(pages.getState().page).toBe("setup");
  });
});
