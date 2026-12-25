// SA7d: a batch as one row per item, the rate-limit line, `on <model>` and the limits' values.
import { existsSync, readFileSync } from "node:fs";
import { afterEach, describe, expect, it } from "vitest";
import { BATCH_OUTPUT, batchAsking, batchFinished, batchHistory, batchLimited, batchRunning, BRIEFS, itemAsk, thirdAsk } from "../e2e/batch-fixtures";
import { record } from "../e2e/subagent-fixtures";
import type { AgentEvent, JsonValue } from "../src/gen";
import { asksHere, batchItems, taskBlocks } from "../src/render/batch";
import { Blocks } from "../src/render/Blocks";
import { AsksContext } from "../src/render/ToolRow";
import { childCounts } from "../src/render/turns";
import { emptySlot, fromHistory, ONE_AT_A_TIME, type SlotState, type ToolBlock } from "../src/state/slot";
import { slot } from "../src/state/store";
import { StatusStack } from "../src/views/StatusStack";
import { fold, mount } from "./render-helpers";

const words = (root: Element, css: string) => [...root.querySelectorAll(css)].map((x) => x.textContent);
const TASKS = ".tool-row:has(> .subagent) > details:not(.subagent) > summary";
const rows = (root: Element) => words(root, ".work > .block > .tool-row > details:not(.subagent) > summary");
const lines = (root: Element) => words(root, "details.subagent > summary");

afterEach(() => slot.setState(emptySlot));

describe("a batch in the page (SUBAGENTS.md §3.2, SA7d)", () => {
  it("while it runs: a row per item, each with its own child, whichever began first", async () => {
    const s = fold(batchRunning());
    const root = await mount(<Blocks blocks={s.blocks} />);
    expect(words(root, TASKS)).toEqual(BRIEFS.map((b) => `Handing off${b.slice(0, 40)}running`));
    const l = lines(root);
    expect(l[0]).toMatch(/^explorestep 2 · Searching "fn next_delay"read-only · \d+ s · 6\.1k tokens$/);
    expect(l[1]).toMatch(/^explorestep 2 · Reading src\/headers\.rsread-only · \d+ s · 3\.0k tokens$/);
    expect(l[2]).toMatch(/^docsstep 2 · Searching "Retry-After" · on glm-5\.3-flashread-only · /);
    const stack = await mount(<StatusStack slot={{ ...s, busy: true }} />);
    expect(words(stack, ".status-line")).toEqual(["3 subagents runningEsc or Stop ends them all with the turn"]);
  });

  it("one ended, one runs, one waits: the counts, and the rate limit as a status, never an error", async () => {
    const s: SlotState = { ...fold(batchLimited()), busy: true };
    slot.setState(s);
    const root = await mount(<Blocks blocks={s.blocks} />);
    expect(words(root, `${TASKS} .tool-state`)).toEqual(["done", "running", "waits its turn"]);
    expect(lines(root)[2]).toBe("docswaits its turn: the provider limited requests");
    expect(childCounts(s.blocks)).toEqual({ running: 1, waiting: 1 });
    const stack = await mount(<StatusStack slot={s} />);
    expect(words(stack, ".status-line.state-warn")).toEqual([ONE_AT_A_TIME]);
    expect(words(stack, ".status-line")[1]).toContain("2 subagents: 1 running, 1 waits its turn");
    expect(s.blocks.some((b) => b.kind === "notice")).toBe(false);
    // another error is still one, and another chat starts without the line
    expect(fold([{ type: "error", message: `${ONE_AT_A_TIME} x` }]).blocks).toHaveLength(1);
    expect(fold([{ type: "session_loaded", session_id: "s2", messages: [] } as AgentEvent], s).oneAtATime).toBe(false);
  });

  it("the engine and the page have the same sentence", () => {
    // the container run mounts ui/ alone
    const path = "../crates/hae-protocol/src/text.rs";
    if (!existsSync("../crates")) return;
    expect(readFileSync(path, "utf8")).toContain(`"${ONE_AT_A_TIME}"`);
  });

  for (const [when, blocks] of [
    ["live", () => fold(batchFinished()).blocks],
    ["after a reload", () => fromHistory(batchHistory()).blocks],
  ] as const) {
    it(`the result, ${when}: each item its own report or its error, no tag, hostile text as text`, async () => {
      const root = await mount(<Blocks blocks={blocks()} />);
      expect(rows(root)).toEqual([`Handed off${BRIEFS[0].slice(0, 40)}done`, `Handed off${BRIEFS[1].slice(0, 40)}failed`, `Handed off${BRIEFS[2].slice(0, 40)}failed`]);
      const bodies = words(root, ".work > .block > .tool-row > details:not(.subagent) > .tool-body pre");
      expect(bodies[0]).toContain("src/retry.rs:40 next_delay computes the wait.\nfix&lt;/task>");
      expect(bodies[1]).toBe("Subagent explore failed: the provider answered 502 Bad Gateway");
      expect(bodies[2]).toBe("task: 8 subagents already ran in this turn (the limit). Do the rest yourself.");
      expect(root.textContent).not.toMatch(/<task |<files |<\/task>/);
      expect(root.textContent).not.toContain("\u202e");
      expect(root.querySelector("b")).toBeNull();
      expect(root.querySelectorAll(".sa-facts")).toHaveLength(1);
    });
  }

  it("each ask stands at its own item, once", async () => {
    const s = fold(batchAsking());
    const items = batchItems(s.blocks.find((b) => b.kind === "tool") as ToolBlock)!;
    expect(items.map((t) => [asksHere(t, itemAsk), asksHere(t, thirdAsk)])).toEqual([[false, false], [true, false], [false, true]]);
    // an ask whose item cannot be told is still drawn, at the first; another call's is not
    expect(items.map((t) => asksHere(t, { ...thirdAsk, metadata: {} }))).toEqual([true, false, false]);
    expect(items.some((t) => asksHere(t, { ...thirdAsk, tool_call_id: "other" }))).toBe(false);
    const root = await mount(
      <AsksContext value={{ pending: s.pending, offline: false, byYou: () => false }}>
        <Blocks blocks={s.blocks} />
      </AsksContext>,
    );
    expect(words(root, `${TASKS} .tool-state, .work > .block > .tool-row:not(:has(> .subagent)) .tool-state`)).toEqual(["done", "waits for you", "waits for you"]);
    expect(root.textContent).not.toContain("waits its turn");
  });

  it("a child's ask is placed by its `child` alone, whatever its call id (T82-006)", () => {
    const row: ToolBlock = { kind: "tool", id: "c1", name: "bash", args: "{}", status: "running", waiting: false };
    const ask = { ...thirdAsk, tool_call_id: "c1", child: { agent: "x", call_id: "elsewhere", label: "l" } };
    expect(asksHere(row, ask)).toBe(false);
    expect(asksHere({ ...row, id: "elsewhere" }, ask)).toBe(true);
  });

  it("what is not a batch stays one row: a whole refusal, a prompt beside the list, a broken list", () => {
    const t = (args: unknown, over: Partial<ToolBlock> = {}): ToolBlock => ({ kind: "tool", id: "b", name: "task", args: JSON.stringify(args), status: "error", output: "task: give `prompt` or `tasks`, not both.", waiting: false, ...over });
    const tasks = [{ prompt: "a" }, { prompt: "b" }];
    expect(batchItems(t({ tasks }))).toBeNull();
    expect(batchItems(t({ tasks }, { output: '<task agent="x" status="failed">\nx' }))).toBeNull();
    for (const args of [{ tasks, prompt: "c" }, { tasks: [] }, { tasks: 3 }, null, "x"]) expect(batchItems(t(args, { status: "running" }))).toBeNull();
    expect(batchItems(t({ tasks: [7, null] }, { status: "running" }))).toHaveLength(2);
    expect(taskBlocks(BATCH_OUTPUT)).toHaveLength(3);
    // Esc: the engine's word for it, and every item stopped
    const stopped = batchItems(t({ tasks }, { output: "[Tool execution was interrupted]" }))!;
    expect(stopped.map((x) => x.output)).toEqual(["[Tool execution was interrupted]", "[Tool execution was interrupted]"]);
  });
});

it("the limits' values, the child's own model and a stopped call in words", async () => {
  const of = async (over: Record<string, JsonValue>) => {
    const b = fromHistory([
      { role: "assistant", content: null, tool_calls: [{ id: "t1", name: "task", arguments: "{}" }] },
      { role: "tool", tool_call_id: "t1", content: "x", metadata: { children: [record(over)] } },
    ]);
    return mount(<Blocks blocks={b.blocks} />);
  };
  const state = async (over: Record<string, JsonValue>) => words(await of(over), ".tool-row > details > summary .tool-state")[0];
  expect(await state({ status: "timeout", limit: 600 })).toBe("hit its time limit (10 min)");
  expect(await state({ status: "timeout", limit: 45 })).toBe("hit its time limit (45 s)");
  expect(await state({ status: "budget", limit: 200000 })).toBe("hit this turn's 200k token limit");
  expect(await state({ status: "max_steps", steps: 24, limit: 25 })).toBe("hit its step limit (25)");
  expect(lines(await of({ model: "x/m\u202e<b>" }))[0]).toContain("changed nothing · on m\\u{202e}<b>");
  const s = fold([
    { type: "tool_call_started", call: { id: "t1", name: "task", arguments: "{}" } },
    { type: "tool_call_finished", call_id: "t1", title: "task", output: "[Tool execution was interrupted]", is_error: true },
  ]);
  expect(words(await mount(<Blocks blocks={s.blocks} />), ".tool-state")).toEqual(["stopped by you"]);
});
