// Every event kind of UI.md §6.7 that the transcript or the status stack draws.
import { describe, expect, it } from "vitest";
import type { AgentEvent, Verdict } from "../src/gen";
import { StatusStack } from "../src/views/StatusStack";
import { Transcript } from "../src/views/Transcript";
import { fold, mount } from "./render-helpers";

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
    expect(text).toContain("Subagent explore: 1 call, running");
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
