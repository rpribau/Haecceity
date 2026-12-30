// Every event kind of UI.md §6.7 that the transcript or the status stack draws.
import { describe, expect, it } from "vitest";
import type { AgentEvent, JsonValue, Verdict } from "../src/gen";
import { StatusStack } from "../src/views/StatusStack";
import { Transcript } from "../src/views/Transcript";
import { fold, mount } from "./render-helpers";
import { BRIEF, finished, history, HOSTILE, LABEL, OUTPUT, personHistory, personRunning, record, running, taskHelp } from "../e2e/subagent-fixtures";
import { emptySlot, fromHistory, type SlotState, userInput } from "../src/state/slot";
import { slot } from "../src/state/store";

const verdict: Verdict = {
  evidence: "checked",
  flags: [],
  gaps: [],
  last_change: null,
  last_run: null,
  check: null,
  changed_files: 1,
  flagged_paths: [],
  backoff_ms: 0,
  tool_timeout_ms: 0,
  wall_ms: 41000,
  summary: "edited 1 file; cargo test -p parser passed after it",
};

const diff = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,2 +1,2 @@\n fn a() {}\n-fn b() {}\n+fn b() { reset(); }\n";

const events: AgentEvent[] = [
  { type: "session_started", protocol_version: 5, session_id: "ses_1", agent: "build", model: "m", thinking: true, reasoning_budget: null },
  { type: "turn_started" },
  { type: "step_started", step: 1 },
  { type: "reasoning_delta", text: "first line\nsecond line" },
  { type: "text_delta", text: "Here is **bold** and a table:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n" },
  { type: "tool_call_started", call: { id: "c1", name: "edit", arguments: '{"filePath":"src/lib.rs"}' } },
  { type: "tool_call_finished", call_id: "c1", title: "src/lib.rs", output: "edited", is_error: false, metadata: { diff } },
  { type: "tool_call_started", call: { id: "c2", name: "bash", arguments: '{"command":"cargo test -p parser"}' } },
  { type: "permission_requested", request: { id: "p1", session_id: "ses_1", tool_call_id: "c2", permission: "bash", patterns: ["cargo test -p parser"], always: [], metadata: {} } },
  { type: "permission_resolved", request_id: "p1", reply: { type: "once" } },
  { type: "tool_call_finished", call_id: "c2", title: "cargo test -p parser", output: "error: 1 failed", is_error: true },
  { type: "tool_call_started", call: { id: "t1", name: "task", arguments: '{"description":"look around"}' } },
  { type: "subagent", parent_call_id: "t1", session_id: "ses_c", agent: "explore", event: { type: "tool_call_started", call: { id: "g1", name: "grep", arguments: '{"pattern":"reset"}' } } },
  { type: "retrying", attempt: 2, delay_ms: 4000, message: "503 busy" },
  { type: "usage_updated", usage: { prompt_tokens: 1, completion_tokens: 1, reasoning_tokens: 0, total_tokens: 2 }, context_window: 128000 },
  { type: "todos_updated", todos: [{ content: "Run tests", status: "pending", priority: "high" }, { content: "Fix parser", status: "in_progress", priority: "high" }] },
  { type: "compaction_started", auto: true },
  { type: "error", message: "model returned 500" },
  { type: "reminder", kind: "failed_command" },
  { type: "hook_finished", id: "fmt", event: "post_tool", tool_call_id: "c1", exit_code: 1, duration_ms: 120, outcome: "block" },
  { type: "command_reply", name: "status", format: "markdown", text: "**ok**", is_error: false },
  { type: "command_reply", name: "version", format: "plain", text: "hae 0.3.0\nwire 1", is_error: false },
  { type: "turn_verdict", verdict },
  { type: "turn_finished", reason: { type: "max_steps" } },
];

describe("rendering of every event kind", () => {
  it("draws the transcript", async () => {
    const s = fold(events);
    const root = await mount(<Transcript blocks={s.blocks} />);
    const text = root.textContent ?? "";
    // reasoning: collapsed by default
    const reasoning = root.querySelector("details.reasoning") as HTMLDetailsElement;
    expect(reasoning.open).toBe(false);
    expect(reasoning.textContent).toContain("Thinking (2 lines)");
    // markdown: bold, table, highlighted code with copy
    expect(root.querySelector(".markdown strong")?.textContent).toBe("bold");
    expect(root.querySelectorAll(".markdown table td")).toHaveLength(2);
    expect(root.querySelector(".code-head")?.textContent).toContain("rust");
    expect(root.querySelector(".code-head button")?.textContent).toBe("Copy");
    expect(root.querySelector(".code-block .hljs-keyword")?.textContent).toBe("fn");
    // the request is the turn's heading; work lines say the verb in words; the last edit opens with its diff
    expect(root.querySelector("h2.request")).toBeNull(); // no user message in this script
    const edit = root.querySelector(".tool-done") as HTMLElement;
    expect(edit.querySelector(".verb")?.textContent).toBe("Edited");
    expect(edit.querySelector(".obj")?.textContent).toBe("src/lib.rs");
    expect(edit.querySelector(".tool-counts")?.textContent).toBe("+1 −1");
    expect((edit.querySelector("details") as HTMLDetailsElement).open).toBe(true);
    expect(root.querySelector(".diff-add")?.textContent).toContain("fn b() { reset(); }");
    expect(root.querySelector(".diff-del")?.textContent).toContain("removed: ");
    // the failed run is its own line, in words, with who allowed it (not this window: no "by you")
    const failed = root.querySelector(".tool-failed") as HTMLElement;
    expect(failed.querySelector(".act")?.textContent).toBe("Rancargo test -p parserfailed · allowed once");
    // a running child: the task row is the hand-off, the child's own line under it (SA7c)
    expect(root.querySelector(".tool-row:has(> .subagent) > details:not(.subagent) > summary")?.textContent).toBe("Handing offlook aroundrunning");
    expect(root.querySelector("details.subagent > summary")?.textContent).toMatch(/^explorestarting · Searching "reset"read-only · \d+ s$/);
    // quiet and error lines
    expect(text).toContain("model returned 500");
    expect(text).toContain("reminded the model: a command failed");
    expect(root.querySelector(".notice-warn")?.textContent).toBe("hook fmt (post_tool): block, 120 ms");
    expect(text).toContain("stopped: step limit reached");
    // command replies, the outcome with its evidence in place
    expect(root.querySelector(".command-reply strong")?.textContent).toBe("ok");
    expect(text).toContain("hae 0.3.0\nwire 1");
    expect(root.querySelector(".outcome")?.textContent).toBe(
      "Checked: A command that exercises the change ran after the last edit and passed.edited 1 file; cargo test -p parser passed after it",
    );
    const evidence = root.querySelector(".outcome-evidence") as HTMLDetailsElement;
    expect(evidence.open).toBe(false);
    expect(evidence.querySelector("summary")?.textContent).toBe("Evidence and what it touched");
    // UID-W6: the edited file is in the map, one click from the outcome; and Show in map on its diff
    expect([...evidence.querySelectorAll("dt")].map((d) => d.textContent)).toEqual(["Changed", "Time", "In the map"]);
    expect(evidence.querySelector("dd")?.textContent).toBe("1 file");
    expect([...evidence.querySelectorAll(".chip-link")].map((b) => b.textContent)).toEqual(["lib.rs"]);
    expect([...edit.querySelectorAll("button")].some((b) => b.textContent === "Show in map")).toBe(true);
  });

  it("draws the status stack and the waiting row", async () => {
    const mid = fold(events.slice(0, 9));
    const row = await mount(<Transcript blocks={mid.blocks} pending={mid.pending} />);
    expect(row.querySelector(".tool-waiting .act")?.textContent).toBe("Runningcargo test -p parserwaits for you");
    const busy = fold(events.slice(0, 18));
    const stack = await mount(<StatusStack slot={busy} />);
    const text = stack.textContent ?? "";
    expect(text).toContain("Retrying in 4 s (attempt 2): 503 busy");
    expect(text).toContain("Compacting…");
    const done = fold([{ type: "compaction_finished" }], busy);
    const after = await mount(<Transcript blocks={done.blocks} />);
    expect(after.querySelector("[role=separator]")?.textContent).toBe("history compacted");
    // A failed `/compact`: its error, and no "history compacted".
    const failed = fold([
      { type: "compaction_started", auto: false },
      { type: "error", message: "compaction produced an empty summary" },
    ]);
    expect(failed.compacting).toBe(false);
    const said = await mount(<Transcript blocks={failed.blocks} />);
    expect(said.querySelector("[role=separator]")).toBeNull();
    const trust = fold([
      {
        type: "trust_pending",
        item: { kind: "hook", id: "hooks.fmt", sources: [], env_reads: [], files: {}, cwd_resolved: null, event: "turn_end", tools: null, command: "x", timeout_ms: 1, enabled: true },
        hash: "h",
        changed: [],
        content_not_bound: false,
        request: { id: "trust:hook:fmt", session_id: "s", tool_call_id: null, permission: "project_code", patterns: [], always: [], metadata: {} },
      },
    ]);
    const notice = await mount(<StatusStack slot={trust} />);
    expect(notice.textContent).toContain("1 project item waits for your approval (/trust)"); // the ⏸ is now the `pause` icon
  });

  it("shows only the newest blocks of a long session, with the rest one click away", async () => {
    const many = fold(Array.from({ length: 5000 }, (_, i) => ({ type: "error", message: `m${i}` }) as AgentEvent));
    const t0 = performance.now();
    const root = await mount(<Transcript blocks={many.blocks} />);
    expect(performance.now() - t0).toBeLessThan(5000);
    expect(root.querySelectorAll(".block")).toHaveLength(200);
    expect(root.textContent).toContain("m4999");
    expect(root.querySelector(".show-earlier")?.textContent).toBe("Show 200 earlier (4800 not shown)");
  });

  it("draws startup lines as a warning and a notice in their own words, once, not as a failed turn (WE14)", async () => {
    const notice = "Web tools are on. A search sends your query to the public sites chosen for it.";
    const s = fold([
      { type: "error", message: "config: web.server … is ignored (it could redirect every query)" },
      { type: "error", message: `config: ${notice}` },
      { type: "error", message: `config: ${notice}` },
    ]);
    expect(s.blocks).toHaveLength(2);
    const root = await mount(<Transcript blocks={s.blocks} empty={<p className="empty-chat">Start</p>} />);
    const text = root.textContent ?? "";
    expect(text).not.toContain("Something went wrong");
    expect(text).not.toContain("config: ");
    expect(root.querySelector("[role=alert]")).toBeNull();
    expect(root.querySelector(".notice-startup.notice-warn")?.textContent).toBe(
      "Warning at startup: web.server … is ignored (it could redirect every query)",
    );
    expect(root.querySelector(".notice-startup.notice-info")?.textContent).toBe(`Notice: ${notice}`);
    // the empty chat still shows beside them; the work hairline does not hold them
    expect(root.querySelector(".empty-chat")).not.toBeNull();
    expect(root.querySelector(".work .notice-startup")).toBeNull();
    // a real error is still the turn's error block
    const failed = fold([{ type: "error", message: "model returned 500" }], s);
    const after = await mount(<Transcript blocks={failed.blocks} empty={<p className="empty-chat">Start</p>} />);
    expect(after.textContent).toContain("Something went wrong in this turn");
    expect(after.querySelector(".empty-chat")).toBeNull();
  });
});

describe("subagents in the page (SUBAGENTS.md §8.4, the approved mock)", () => {
  const head = (root: Element) => root.querySelector(".tool-row:has(> .subagent) > details:not(.subagent) > summary")?.textContent;
  const line = (root: Element) => root.querySelector("details.subagent > summary")?.textContent;

  it("a running child: its step, its call, read-only and its tokens; the status line counts it", async () => {
    const s = fold(running());
    const root = await mount(<Transcript blocks={s.blocks} />);
    expect(head(root)).toBe(`Handing off${LABEL}running`);
    expect(line(root)).toMatch(/^explorestep 2 · Searching "fn next_delay"read-only · \d+ s · 6\.1k tokens$/);
    // its calls open under the line, live with their outputs
    expect([...root.querySelectorAll(".subagent-rows .tool-row .act")].map((a) => a.textContent)).toEqual(["Searchedsrc/**/*.rs", 'Searchingfn next_delayrunning']);
    const stack = await mount(<StatusStack slot={s} />);
    expect(stack.querySelector(".status-line")?.textContent).toBe("1 subagent runningEsc or Stop ends it with the turn");
  });

  it("the summary words: done, and every other way a child ends, with what it cost", async () => {
    const s = fold(finished());
    const root = await mount(<Transcript blocks={s.blocks} />);
    expect(head(root)).toBe(`Handed off${LABEL}done`);
    expect(line(root)).toBe("explore12 calls · read 4 files · changed nothing7 steps · 41 s · 18.4k tokens");
    const words: [Record<string, JsonValue>, string][] = [
      [{ status: "needs_input" }, "came back with a question"],
      [{ status: "max_steps", steps: 25 }, "hit its step limit (25)"],
      [{ status: "timeout" }, "hit its time limit"],
      [{ status: "budget" }, "hit this turn's token limit"],
      [{ by: "person" }, "done · by you"],
      [{ changed: ["src/a.rs"] }, "done"],
    ];
    for (const [over, word] of words) {
      const b = fromHistory([
        { role: "assistant", content: null, tool_calls: [{ id: "t1", name: "task", arguments: "{}" }] },
        { role: "tool", tool_call_id: "t1", content: OUTPUT, metadata: { children: [record(over)] } },
      ]);
      const r = await mount(<Transcript blocks={b.blocks} />);
      expect(r.querySelector(".tool-row > details > summary .tool-state")?.textContent).toBe(word);
      if (over.changed) expect(line(r)).toContain("changed 1 file");
    }
    // failed and stopped by the person: the call is an error, with no record
    for (const [output, word] of [["Subagent explore failed: 502", "failed"], ["Cancelled", "stopped by you"]]) {
      const f = fold([
        { type: "tool_call_started", call: { id: "t1", name: "task", arguments: "{}" } },
        { type: "tool_call_finished", call_id: "t1", title: "explore", output: output!, is_error: true },
      ]);
      const r = await mount(<Transcript blocks={f.blocks} />);
      expect(r.querySelector(".tool-row .tool-state")?.textContent).toBe(word);
    }
  });

  it("what came back is the clean report body, then Read / Changed / Cost from the record", async () => {
    const root = await mount(<Transcript blocks={fold(finished()).blocks} />);
    const body = root.querySelector(".tool-row:has(> .subagent) > details:not(.subagent) > .tool-body")!;
    expect(body.querySelector(".sa-caption")?.textContent).toBe("What came back. The model read this and answered from it.");
    expect(body.querySelector("pre")?.textContent).toBe("src/retry.rs:40 next_delay computes the wait.\nsrc/client.rs:118 send_with_retry, the only caller.");
    expect(body.textContent).not.toContain("<task");
    expect(body.textContent).not.toContain("report to check");
    expect([...body.querySelectorAll(".outcome-fact")].map((f) => f.textContent)).toEqual([
      "Readsrc/retry.rs, src/client.rs, src/lib.rs, +1 more",
      "Changednothing",
      "Cost7 steps · 12 calls · 41 s · 18.4k tokens (17.0k in, 1.4k out)",
    ]);
  });

  it("after a reload the rows come back from the record: its calls, no outputs, and the kept line", async () => {
    const b = fromHistory(history());
    const root = await mount(<Transcript blocks={b.blocks} />);
    expect(head(root)).toBe(`Handed off${LABEL}done`);
    expect(line(root)).toBe("explore12 calls · read 4 files · changed nothing7 steps · 41 s · 18.4k tokens");
    const rows = root.querySelector(".subagent-rows")!;
    expect([...rows.querySelectorAll(".sub-call")].map((a) => a.textContent)).toEqual(["Searchedsrc/**/*.rs", 'Searched"fn next_delay"', "Readsrc/retry.rs", "Readsrc/client.rs"]);
    expect(rows.querySelector("details, pre")).toBeNull();
    expect(rows.querySelector(".sa-more")?.textContent).toBe("+8 more calls, not listed (the record keeps 40 at most)");
    expect(rows.querySelector(".sa-kept")?.textContent).toBe("Kept after the turn: what it called, not what each call returned.");
  });

  it("on nvidia a second call waits its turn and says why; the status line says how many wait", async () => {
    slot.setState({ ...emptySlot, settings: { agent: "build", model: "nvidia/nemotron-3-ultra-550b-a55b", thinking: true, reasoning_budget: null } });
    const s: SlotState = {
      ...fold([
        ...running(),
        { type: "tool_call_started", call: { id: "t2", name: "task", arguments: '{"description":"where Retry-After is parsed","subagent_type":"explore"}' } },
        { type: "tool_call_started", call: { id: "t3", name: "task", arguments: '{"description":"tests of the retry","subagent_type":"explore"}' } },
      ]),
      busy: true,
    };
    const root = await mount(<Transcript blocks={s.blocks} />);
    const lines = [...root.querySelectorAll("details.subagent > summary")].map((x) => x.textContent);
    expect(lines.slice(1)).toEqual(["explorewaits its turn: nvidia runs one subagent at a timeread-only", "explorewaits its turnread-only"]);
    expect([...root.querySelectorAll(".tool-row:has(> .subagent) > details:not(.subagent) > summary .tool-state")].map((x) => x.textContent)).toEqual(["running", "waits its turn", "waits its turn"]);
    const stack = await mount(<StatusStack slot={s} />);
    expect(stack.querySelector(".status-line")?.textContent).toBe("3 subagents: 1 running, 2 wait their turnEsc or Stop ends them all with the turn");
    slot.setState(emptySlot);
  });

  it("the person's own /task says by you while it runs, and its heading is what they typed after a reload", async () => {
    const state = async (typed: string, events: AgentEvent[]) => {
      const root = await mount(<Transcript blocks={fold(events, userInput(emptySlot, typed)).blocks} />);
      return root.querySelector(".tool-row:has(> .subagent) > details:not(.subagent) > summary .tool-state")?.textContent;
    };
    expect(await state(`/task ${BRIEF}`, personRunning())).toBe("running · by you");
    expect(await state(`@explore ${BRIEF}`, personRunning())).toBe("running · by you");
    // a model's call that borrows the engine's id, in a turn the person did not start so; and a model's own call
    expect(await state("fix the retry", personRunning())).toBe("running");
    expect(await state(`/task ${BRIEF}`, running())).toBe("running");

    const root = await mount(<Transcript blocks={fromHistory(personHistory()).blocks} />);
    expect(root.querySelector("h2.request .plain")?.textContent).toBe(`/task @explore ${BRIEF}`);
    expect(head(root)).toBe(`Handed off${BRIEF}done · by you`);
    // the sentence somewhere else in a message is the person's own text
    const quoted = `See: Run this in the subagent explore and answer from its report:\n${BRIEF}`;
    expect(fromHistory([{ role: "user", content: quoted }]).blocks[0]).toMatchObject({ text: quoted });
  });

  it("a plain reply's padded columns read as columns", async () => {
    const root = await mount(<Transcript blocks={fold(taskHelp).blocks} />);
    expect(root.querySelector(".command-reply pre")?.textContent).toContain("  @docs   Reads the docs folder");
  });

  it("a hostile label, agent name and report are plain text, on one line", async () => {
    const b = fromHistory([
      { role: "assistant", content: null, tool_calls: [{ id: "t1", name: "task", arguments: JSON.stringify({ description: HOSTILE }) }] },
      { role: "tool", tool_call_id: "t1", content: `<task agent="x">\n${HOSTILE}\n</task>\nA subagent wrote the text above.`, metadata: { children: [record({ agent: HOSTILE, label: HOSTILE, calls: [{ tool: HOSTILE, arg: HOSTILE, error: false }] })] } },
    ]);
    const root = await mount(<Transcript blocks={b.blocks} />);
    expect(root.querySelector("b")).toBeNull();
    for (const el of root.querySelectorAll(".act")) {
      expect(el.textContent).not.toContain("\n");
      expect(el.textContent).not.toContain("\u202e");
    }
    expect(head(root)).toContain("</task>");
    expect(line(root)).toContain("<b>bold</b>");
  });
});
