// The reducer over every recorded wire transcript (crates/hae-protocol/tests/wire/*.jsonl): each snapshot a
// response carries, then each `session/event`, folded; the result is compared with a golden summary in
// tests/transcripts/ (UPDATE_GOLDEN=1 rewrites them).
import { readdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import type { AgentEvent, SeqEvent, Snapshot } from "../src/gen";
import { emptySlot, fromHistory, fromSnapshot, prompt, reduce, type Block, type SlotState } from "../src/state/slot";

const WIRE = join(process.cwd(), "../crates/hae-protocol/tests/wire");
const GOLDEN = join(process.cwd(), "tests/transcripts");

function summary(blocks: Block[]): string[] {
  return blocks.map((b) => {
    switch (b.kind) {
      case "user":
        return `user: ${b.text}`;
      case "assistant":
        return `assistant${b.streaming ? " (streaming)" : ""}: ${b.text}${b.reasoning ? ` [thinking ${b.reasoning.length}]` : ""}`;
      case "tool":
        return `tool ${b.name} ${b.status}${b.waiting ? " waiting" : ""}${b.decision ? ` (${b.decision})` : ""}: ${b.title ?? b.args}${b.subagent ? ` / ${summary(b.subagent.blocks).join(" | ")}` : ""}`;
      case "notice":
        return `notice ${b.tone}: ${b.text}`;
      case "divider":
        return `--- ${b.text}`;
      case "command":
        return `/${b.name} ${b.format}${b.isError ? " error" : ""}: ${b.text.split("\n")[0]}`;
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
    waiting: s.waiting.map((w) => w.text),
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
      const { slot, seq, text } = m.params as { slot: string; seq: number; text: string };
      slots[slot] = prompt(slots[slot] ?? { ...emptySlot, slot }, { seq, text });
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
