// The page's replies of /permissions, /tasks, /context and /btw (V0.3.2-PART-B.md §3.1, §3.2, §3.4, §3.5, `[B16]`).
import { act } from "react";
import { afterEach, expect, it, vi } from "vitest";
import type { AgentEvent, JsonValue } from "../src/gen";
import { Transcript } from "../src/views/Transcript";
import { askedAside, emptySlot, reduce, unaskedAside } from "../src/state/slot";
import { fold, mount } from "./render-helpers";

const commandInTurn = vi.hoisted(() => vi.fn());
vi.mock("../src/start", () => ({ controller: {} }));
vi.mock("../src/state/app", async (original) => ({ ...(await original<object>()), commandInTurn }));

const reply = (name: string, text: string, data: JsonValue, is_error = false): AgentEvent => ({ type: "command_reply", name, format: "plain", text, is_error, data });
const draw = (e: AgentEvent) => mount(<Transcript blocks={fold([e]).blocks} />);
const button = (root: Element, name: string) =>
  [...root.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name);
const press = async (b: HTMLElement | undefined) => {
  await act(async () => b!.click());
};

const PERMISSIONS = reply("permissions", "mode: manual\nall of it", {
  text: "mode: manual",
  always: [
    { n: 1, trust: false, what: "bash cargo test *" },
    { n: 2, trust: false, what: "edit src/\u202e**" },
    { n: 5, trust: true, what: 'MCP server "linear" of this project' },
  ],
});

afterEach(() => {
  commandInTurn.mockReset();
  document.body.replaceChildren();
});

it("take_back_sends_the_command_and_marks_its_row", async () => {
  const root = await draw(PERMISSIONS);
  expect([...root.querySelectorAll("h3")].map((h) => h.textContent)).toEqual([
    'allowed for this chat (you answered "always")',
    'allowed until Haecceity closes (you answered "always" to a trust question)',
  ]);
  expect(root.textContent).toContain("edit src/\\u{202e}**");
  expect(root.querySelector("details pre")?.textContent).toBe("mode: manual");
  const words = "revoked: bash cargo test *; the next such call asks again";
  commandInTurn.mockResolvedValueOnce(reply("permissions", words, { revoked: [{ n: 1, text: words }] }));
  await press(button(root, "Take back: bash cargo test *"));
  expect(commandInTurn.mock.calls[0]!.slice(1)).toEqual(["permissions", "revoke 1"]);
  expect(root.querySelector(".reply-gone")?.textContent).toBe("bash cargo test *");
  expect(root.querySelector(".reply-row [role=status]")?.textContent).toBe(words);
  // the keyboard goes on from the next one
  expect(document.activeElement?.getAttribute("aria-label")).toContain("Take back: edit src/");
});

it("take_all_back_marks_every_row_the_engine_names", async () => {
  const root = await draw(PERMISSIONS);
  commandInTurn.mockResolvedValueOnce(reply("permissions", "x", { revoked: [1, 2, 5].map((n) => ({ n, text: `revoked: ${n}` })) }));
  await press(button(root, "Take all back"));
  expect(commandInTurn.mock.calls[0]!.slice(1)).toEqual(["permissions", "revoke all"]);
  expect(root.querySelectorAll(".reply-gone")).toHaveLength(3);
  expect(button(root, "Take all back")).toBeUndefined();
});

it("a_refused_take_back_says_why_and_keeps_the_row", async () => {
  const root = await draw(PERMISSIONS);
  commandInTurn.mockResolvedValueOnce(reply("permissions", "no answer 1 to take back; /permissions lists them", null, true));
  await press(button(root, "Take back: bash cargo test *"));
  expect(root.querySelector("[role=alert]")?.textContent).toContain("no answer 1");
  commandInTurn.mockRejectedValueOnce(new Error("offline"));
  await press(button(root, "Take back: bash cargo test *"));
  expect(root.querySelector("[role=alert]")?.textContent).toBe("offline");
  expect(root.querySelector(".reply-gone")).toBeNull();
});

it("nothing_allowed_has_no_button_to_press", async () => {
  const root = await draw(reply("permissions", "x", { text: "mode: manual", always: [] }));
  expect(root.textContent).toContain("nothing is allowed for this chat beyond the rules");
  expect(root.querySelectorAll("button")).toHaveLength(0);
});

it("context_is_a_table_that_says_it_is_estimated", async () => {
  const data: JsonValue = {
    used: 48210,
    window: 200000,
    percent: 24,
    parts: [
      { id: "system", tokens: 3100 },
      { id: "memory", tokens: 410 },
      { id: "tools", tokens: 9870, count: 31 },
    ],
    largest: [{ tool: "read", arg: "src/<b>x</b>.rs", tokens: 4100 }],
  };
  const root = await draw(reply("context", "context: 48210 / 200000 tokens (24%)\nby part", data));
  expect(root.querySelector(".reply-lead")?.textContent).toBe("context: 48,210 / 200,000 tokens (24%)");
  expect([...root.querySelectorAll("tr")].map((r) => [...r.children].map((c) => c.textContent))).toEqual([
    ["system prompt", "3,100"],
    ["of it: memory", "410"],
    ["tools (31)", "9,870"],
  ]);
  expect(root.querySelector(".reply-row")?.textContent).toBe("read src/<b>x</b>.rs4,100");
  expect(root.textContent).toContain("estimated: characters / 4, so the parts do not add up");
  // before the first step, and from an older engine, it is the plain line
  const none = await draw(reply("context", "context: no model step yet", { used: null, window: 0, percent: null, parts: [], largest: [] }));
  expect(none.querySelector("table")).toBeNull();
  expect(none.querySelector("pre")?.textContent).toBe("context: no model step yet");
});

const TASKS = reply("tasks", "all of it", {
  running: [{ agent: "explore", label: "find the users \u202etable", seconds: 41 }],
  background: [
    { n: 2, command: "npm run dev", seconds: 723 },
    { n: 4, command: "python3 -m http.server <b>8080</b>", seconds: 3723 },
  ],
  subagents: { runs: 5, tokens: 31200, last: [{ agent: "explore", label: "callers of parse", status: "max_steps", steps: 1, seconds: 22, tokens: 9800 }] },
});

it("stop_sends_the_command_and_marks_its_row", async () => {
  const root = await draw(TASKS);
  expect([...root.querySelectorAll("h3")].map((h) => h.textContent)).toEqual([
    "running now",
    "background commands (left running by bash)",
    "subagents of this chat (5 runs, 31,200 tokens)",
  ]);
  expect([...root.querySelectorAll(".reply-row")].map((r) => r.textContent)).toEqual([
    "explore find the users \\u{202e}tablestarted 0:41 ago",
    "npm run devstarted 12:03 agoStop",
    "python3 -m http.server <b>8080</b>started 1:02:03 agoStop",
    "explore callers of parsemax steps · 1 step · 22 s · 9,800 tokens",
  ]);
  commandInTurn.mockResolvedValueOnce(reply("tasks", "stopped: npm run dev", { stopped: [{ n: 2, text: "stopped: npm run dev" }] }));
  await press(button(root, "Stop: npm run dev"));
  expect(commandInTurn.mock.calls[0]!.slice(1)).toEqual(["tasks", "stop 2"]);
  expect(root.querySelector(".reply-gone")?.textContent).toBe("npm run dev");
  expect(root.querySelector(".reply-row [role=status]")?.textContent).toBe("stopped");
  expect(document.activeElement?.getAttribute("aria-label")).toContain("Stop: python3");
  // one that ended meanwhile: the engine says so, the row stays
  commandInTurn.mockResolvedValueOnce(reply("tasks", "no background command 4 runs for this chat", null, true));
  await press(button(root, "Stop: python3 -m http.server <b>8080</b>"));
  expect(root.querySelector("[role=alert]")?.textContent).toContain("no background command 4");
  expect(root.querySelectorAll(".reply-gone")).toHaveLength(1);
});

it("nothing_running_is_one_sentence", async () => {
  const words = "nothing is running for this chat, and no subagent has worked in it";
  const root = await draw(reply("tasks", words, { running: [], background: [], subagents: null }));
  expect(root.querySelector(".command-reply p")?.textContent).toBe(words);
  expect(root.querySelectorAll("button, h3")).toHaveLength(0);
});

it("a_side_question_waits_in_its_own_row_and_is_answered_there", async () => {
  const after = (s: typeof emptySlot, e: AgentEvent) => reduce(s, { seq: s.seq + 1, event: e });
  const asides = async (s: typeof emptySlot) => [...(await mount(<Transcript blocks={s.blocks} />)).querySelectorAll(".reply-aside")];
  let s = askedAside(emptySlot, "which <b>file</b>?");
  let [row] = await asides(s);
  expect(row!.getAttribute("aria-busy")).toBe("true");
  expect(row!.textContent).toBe("asidewhich <b>file</b>? Answering.");
  // the same question again is refused in the later row; `/btw` alone touches none
  s = after(askedAside(s, "which <b>file</b>?"), reply("btw", "a side question is already being answered", { question: "which <b>file</b>?" }, true));
  s = after(s, reply("btw", "usage: /btw <question>", null, true));
  expect(s.blocks.map((b) => b.kind === "command" && b.text)).toEqual(["", "a side question is already being answered", "usage: /btw <question>"]);
  s = after(s, reply("btw", "In **wait.rs**.", { question: "which <b>file</b>?", usage: { total_tokens: 2310 } }));
  [row] = await asides(s);
  expect(row!.getAttribute("aria-busy")).toBe("false");
  expect(row!.querySelector("strong")?.textContent).toBe("wait.rs");
  expect(row!.textContent).toContain("2,310 tokens · gone when you reload the page");
  // asked in another tab: a row of its own
  expect(after(emptySlot, reply("btw", "yes", { question: "ok?" })).blocks).toHaveLength(1);
  // it did not go
  expect(unaskedAside(askedAside(emptySlot, "ok?"), "ok?").blocks).toEqual([]);
});
