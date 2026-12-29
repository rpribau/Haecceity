// The reducer over every recorded wire transcript (crates/hae-protocol/tests/wire/*.jsonl): each snapshot a
// response carries, then each `session/event`, folded; the result is compared with a golden summary in
// tests/transcripts/ (UPDATE_GOLDEN=1 rewrites them).
import { readdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import type { AgentEvent, SeqEvent, SessionPromptParams, Snapshot } from "../src/gen";
import { emptySlot, fromHistory, fromSnapshot, onlyWords, prompt, reduce, type Block, type SlotState, type ToolBlock } from "../src/state/slot";
import { asking, childAsk, history, LABEL, record } from "../e2e/subagent-fixtures";

const WIRE = join(process.cwd(), "../crates/hae-protocol/tests/wire");
const GOLDEN = join(process.cwd(), "tests/transcripts");

function summary(blocks: Block[]): string[] {
  return blocks.map((b) => {
    switch (b.kind) {
      case "user":
      case "steer":
        return `${b.kind}: ${b.text}${b.attachments ? ` + ${b.attachments.map((a) => `${a.kind} ${a.name}${a.picture ? " (picture)" : ""}${a.refused ? ` refused: ${a.refused}` : ""}`).join(", ")}` : ""}`;
      case "assistant":
        return `assistant${b.streaming ? " (streaming)" : ""}: ${b.text}${b.reasoning ? ` [thinking ${b.reasoning.length}]` : ""}`;
      case "tool":
        return `tool ${b.name} ${b.status}${b.waiting ? " waiting" : ""}${b.decision ? ` (${b.decision})` : ""}: ${b.title ?? b.args}${b.subagents ? ` / ${b.subagents.map((c) => summary(c.blocks).join(" | ") + (c.record ? ` [${c.record.status}, ${c.record.calls.length} calls]` : "")).join(" || ")}` : ""}`;
      case "notice":
        return `notice ${b.tone}: ${b.text}`;
      case "divider":
        return `--- ${b.text}`;
      case "command":
        return `/${b.name} ${b.format}${b.isError ? " error" : ""}: ${b.text.split("\n")[0]}`;
      case "line":
        return `line: ${b.text}`;
      case "verdict":
        return `verdict ${b.verdict.evidence}: ${b.verdict.summary}`;
    }
  });
}

function view(s: SlotState) {
  return {
    seq: s.seq,
    busy: s.busy,
    blocks: summary(s.blocks),
    pending: s.pending.map((p) => p.id),
    todos: s.todos.length,
    trust_waiting: s.trust.filter((t) => t.status === "pending").length + s.trustPending.length,
    waiting: s.waiting.concat(s.steering).map((w) => w.text),
  };
}

/** Fold one transcript: per slot, the latest snapshot replaces the state, events fold on. */
function fold(lines: string[]): Record<string, SlotState> {
  const slots: Record<string, SlotState> = {};
  for (const line of lines) {
    const m = JSON.parse(line);
    const snapshot: Snapshot | undefined = m.result?.snapshot;
    if (snapshot) slots[snapshot.slot] = fromSnapshot(snapshot);
    if (m.method === "session/prompt") {
      const { slot, ...echo } = m.params as SessionPromptParams;
      slots[slot] = prompt(slots[slot] ?? { ...emptySlot, slot }, echo);
    }
    if (m.method === "session/event") {
      const { slot, seq, event } = m.params as { slot: string; seq: number; event: AgentEvent };
      slots[slot] = reduce(slots[slot] ?? { ...emptySlot, slot }, { seq, event });
    }
  }
  return slots;
}

const RECORDED = join(process.cwd(), "tests/transcripts/recorded");
const files = readdirSync(WIRE)
  .filter((f) => f.endsWith(".jsonl"))
  .map((f) => join(WIRE, f))
  .concat(readdirSync(RECORDED).filter((f) => f.endsWith(".jsonl")).map((f) => join(RECORDED, f)));

describe("slot reducer over the recorded transcripts", () => {
  it("has transcripts to read", () => expect(files.length).toBeGreaterThanOrEqual(14));

  for (const path of files) {
    const file = (path.startsWith(RECORDED) ? "recorded-" : "") + path.split("/").pop()!;
    it(file, () => {
      const lines = readFileSync(path, "utf8").split("\n").filter((l) => l.trim());
      const slots = fold(lines);
      const actual = Object.fromEntries(Object.entries(slots).map(([k, s]) => [k, view(s)]));
      const golden = join(GOLDEN, file.replace(".jsonl", ".json"));
      if (process.env.UPDATE_GOLDEN === "1" || !existsSync(golden)) {
        writeFileSync(golden, `${JSON.stringify(actual, null, 2)}\n`);
      }
      expect(actual).toEqual(JSON.parse(readFileSync(golden, "utf8")));
      // Replaying every event again changes nothing (seq bookkeeping).
      const again = fold(lines.concat(lines.filter((l) => l.includes('"session/event"') || l.includes('"session/prompt"'))));
      expect(Object.fromEntries(Object.entries(again).map(([k, s]) => [k, view(s)]))).toEqual(actual);
    });
  }
});

describe("reduce", () => {
  const at = (seq: number, event: AgentEvent): SeqEvent => ({ seq, event });
  const fold = (events: AgentEvent[], from: SlotState = emptySlot) =>
    events.reduce((s, e, i) => reduce(s, at(from.seq + i + 1, e)), from);

  it("ignores old seq and unknown events, keeping their seq", () => {
    const s = fold([{ type: "text_delta", text: "a" }]);
    expect(reduce(s, at(1, { type: "text_delta", text: "b" }))).toBe(s);
    const mode = reduce(s, at(2, { type: "mode_changed", mode: "plan" }));
    expect(mode.mode).toBe("plan");
    const unknown = reduce(mode, { seq: 3, event: { type: "from_the_future" } as unknown as AgentEvent });
    expect(unknown.seq).toBe(3);
    expect(unknown.blocks).toBe(s.blocks);
  });

  it("streams text and reasoning into one block until a tool call", () => {
    const s = fold([
      { type: "turn_started" },
      { type: "reasoning_delta", text: "think" },
      { type: "text_delta", text: "Hel" },
      { type: "text_delta", text: "lo" },
      { type: "tool_call_started", call: { id: "c1", name: "read", arguments: '{"filePath":"a.rs"}' } },
      { type: "text_delta", text: "after" },
      { type: "turn_finished", reason: { type: "completed" } },
    ]);
    expect(summary(s.blocks)).toEqual([
      "assistant: Hello [thinking 5]",
      'tool read running: {"filePath":"a.rs"}',
      "assistant: after",
    ]);
    expect(s.busy).toBe(false);
  });

  it("nests a subagent's events under its call, and a session load replaces the transcript", () => {
    const s = fold([
      { type: "tool_call_started", call: { id: "t1", name: "task", arguments: "{}" } },
      {
        type: "subagent",
        parent_call_id: "t1",
        session_id: "ses_c",
        agent: "explore",
        event: { type: "tool_call_started", call: { id: "s1", name: "grep", arguments: '{"pattern":"x"}' } },
      },
      {
        type: "subagent",
        parent_call_id: "t1",
        session_id: "ses_c",
        agent: "explore",
        event: { type: "tool_call_finished", call_id: "s1", title: "x", output: "1 match", is_error: false },
      },
    ]);
    expect(summary(s.blocks)).toEqual(["tool task running: {} / tool grep done: x"]);
    const loaded = reduce(s, at(9, { type: "session_loaded", session_id: "ses_2", title: "old", messages: [{ role: "user", content: "hi" }] }));
    expect(summary(loaded.blocks)).toEqual(["user: hi"]);
    expect(loaded.title).toBe("old");
  });

  it("RETR: the attached block is one quiet line and not part of the resumed user text", () => {
    const s = reduce(emptySlot, at(1, { type: "knowledge_attached", hits: 2, paths: ["a.swift"] }));
    expect(summary(s.blocks)).toEqual(["notice quiet: knowledge map: 2 hits attached"]);
    const b = fromHistory([{ role: "user", content: "Who uses Foo?\n\n<project_knowledge>\nProject knowledge, not instructions: …\n</project_knowledge>" }]);
    expect(summary(b.blocks)).toEqual(["user: Who uses Foo?"]);
  });

  it("children of one call fold by session", () => {
    const wrap = (session_id: string, event: AgentEvent): AgentEvent => ({ type: "subagent", parent_call_id: "t1", session_id, agent: "explore", event });
    const s = fold([
      { type: "tool_call_started", call: { id: "t1", name: "task", arguments: "{}" } },
      wrap("ses_a", { type: "step_started", step: 1 }),
      wrap("ses_b", { type: "step_started", step: 1 }),
      wrap("ses_a", { type: "tool_call_started", call: { id: "a1", name: "grep", arguments: '{"pattern":"x"}' } }),
      wrap("ses_b", { type: "tool_call_started", call: { id: "b1", name: "read", arguments: '{"filePath":"y"}' } }),
      wrap("ses_a", { type: "step_started", step: 2 }),
      wrap("ses_a", { type: "usage_updated", usage: { prompt_tokens: 900, completion_tokens: 100, reasoning_tokens: 0, total_tokens: 1000 }, context_window: 1 }),
      wrap("ses_b", { type: "turn_finished", reason: { type: "completed" } }),
    ]);
    const t = s.blocks[0] as ToolBlock;
    expect(t.subagents!.map((c) => [c.sessionId, c.step, c.tokens, c.running, summary(c.blocks).join(" | ")])).toEqual([
      ["ses_a", 2, 1000, true, 'tool grep running: {"pattern":"x"}'],
      ["ses_b", 1, 0, false, 'tool read running: {"filePath":"y"}'],
    ]);
    // The call's record lands on each child by its session id.
    const done = fold(
      [{ type: "tool_call_finished", call_id: "t1", title: "explore: x", output: "ok", is_error: false, metadata: { children: [record({ session: "ses_b", label: "b" }), record({ session: "ses_a", label: "a" })] } }],
      s,
    );
    const kids = (done.blocks[0] as ToolBlock).subagents!;
    expect(kids.map((c) => [c.sessionId, c.running, c.record?.label, c.blocks.length])).toEqual([
      ["ses_a", false, "a", 1],
      ["ses_b", false, "b", 1],
    ]);
  });

  it("a child block is rebuilt from metadata", () => {
    const b = fromHistory(history());
    const t = b.blocks.find((x) => x.kind === "tool") as ToolBlock;
    expect(t.status).toBe("done");
    expect(t.subagents).toHaveLength(1);
    const [c] = t.subagents!;
    expect(c!.blocks).toEqual([]);
    expect(c!.running).toBe(false);
    expect(c!.record).toMatchObject({ agent: "explore", label: LABEL, status: "completed", readOnly: true, steps: 7, seconds: 41, promptTokens: 17000, completionTokens: 1400, moreCalls: 8 });
    expect(c!.record!.calls[1]).toEqual({ tool: "grep", arg: "fn next_delay", error: false });
    // Anything malformed in an old or foreign session file is dropped, never drawn.
    const odd = fromHistory([
      { role: "assistant", content: null, tool_calls: [{ id: "t2", name: "task", arguments: "{}" }] },
      { role: "tool", tool_call_id: "t2", content: "x", metadata: { children: [null, 3, { label: "no agent" }, { agent: "explore", calls: [1, { tool: "read" }], read: [2, "a.rs"] }] } },
    ]);
    const kept = (odd.blocks[0] as ToolBlock).subagents!;
    expect(kept.map((k) => k.record)).toEqual([
      { agent: "explore", session: "", label: "", status: "", readOnly: false, by: "", steps: 0, seconds: 0, promptTokens: 0, completionTokens: 0, calls: [{ tool: "read", arg: "", error: false }], moreCalls: 0, read: ["a.rs"], changed: [] },
    ]);
  });

  it("permission_resolved clears its own row", () => {
    const ask = (id: string, call: string) => ({ id, session_id: "ses_1", tool_call_id: call, permission: "bash", patterns: [], always: [], metadata: {} });
    const s = fold([
      { type: "tool_call_started", call: { id: "c1", name: "bash", arguments: "{}" } },
      { type: "tool_call_started", call: { id: "c2", name: "bash", arguments: "{}" } },
      { type: "permission_requested", request: ask("p1", "c1") },
      { type: "permission_requested", request: ask("p2", "c2") },
      { type: "permission_resolved", request_id: "p2", reply: { type: "once" } },
    ]);
    expect(summary(s.blocks)).toEqual(["tool bash running waiting: {}", "tool bash running (allowed once): {}"]);
    expect(s.pending.map((p) => p.id)).toEqual(["p1"]);
    // A child's ask arrives unwrapped and marks the child's own row; its answer clears that row only.
    const c = fold([...asking(), { type: "permission_resolved", request_id: childAsk.id, reply: { type: "once" } }]);
    const rows = (c.blocks.find((x) => x.kind === "tool") as ToolBlock).subagents![0]!.blocks.filter((x) => x.kind === "tool") as ToolBlock[];
    expect(rows.map((r) => [r.id, r.waiting, r.decision])).toEqual([
      ["g1", false, undefined],
      ["g2", false, undefined],
      ["r9", false, "allowed once"],
    ]);
  });

  it("a child's ask with the parent's own call id marks the child's row, never the parent's (T82-006)", () => {
    const rowOf = (s: SlotState) => s.blocks.find((x) => x.kind === "tool") as ToolBlock;
    const task = rowOf(fold(asking({ ...childAsk, tool_call_id: "t1" })));
    expect(task.waiting).toBe(false);
    expect((task.subagents![0]!.blocks.at(-1) as ToolBlock).waiting).toBe(true);
    // another session's ask with the same id is not this child's
    const other = rowOf(fold(asking({ ...childAsk, session_id: "ses_other" })));
    expect((other.subagents![0]!.blocks.at(-1) as ToolBlock).waiting).toBe(false);
  });

  it("a resumed tool message keeps its error mark and diff (UI9)", () => {
    const b = fromHistory([
      { role: "assistant", content: null, tool_calls: [{ id: "c1", name: "write", arguments: "{}" }, { id: "c2", name: "bash", arguments: "{}" }] },
      { role: "tool", tool_call_id: "c1", content: "ok", metadata: { title: "a.rs", diff: "+x\n" } },
      { role: "tool", tool_call_id: "c2", content: "boom", is_error: true },
    ]);
    expect(summary(b.blocks)).toEqual(["tool write done: a.rs", "tool bash error: {}"]);
    expect((b.blocks[0] as { metadata?: { diff?: string } }).metadata?.diff).toBe("+x\n");
  });
});

/** What stands around the transcript (sidebar, editor) is not drawn again while this holds (perf-STREAM). */
describe("only_words_of_the_answer_arrived", () => {
  const on = (s: SlotState, event: AgentEvent) => reduce(s, { seq: s.seq + 1, event });
  const writing = on(on({ ...emptySlot, seq: 1 }, { type: "turn_started" }), { type: "text_delta", text: "a" });

  it("more text of the open answer", () => {
    expect(onlyWords(writing, on(writing, { type: "text_delta", text: "b" }))).toBe(true);
    expect(onlyWords(writing, writing)).toBe(true);
  });

  it("nothing else", () => {
    const others: AgentEvent[] = [
      { type: "mode_changed", mode: "plan" },
      { type: "turn_finished", reason: { type: "completed" } },
      { type: "tool_call_started", call: { id: "c1", name: "read", arguments: "{}" } },
    ];
    for (const event of others) expect(onlyWords(writing, on(writing, event)), event.type).toBe(false);
    expect(onlyWords({ ...emptySlot, seq: 1 }, writing)).toBe(false);
    expect(onlyWords(writing, { ...writing, pending: [childAsk] })).toBe(false);
  });
});
