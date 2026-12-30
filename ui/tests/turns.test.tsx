// The turn as Request → Work → Outcome (UI-DESIGN-2 §6.2, plan W2): grouping read-only calls never hides a failure,
// who decided, the ask at its waiting line, the Steps line, the outcome's facts and links.
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vitest";
import type { AgentEvent, PermissionRequest, Verdict } from "../src/gen";
import { Outcome } from "../src/render/Outcome";
import { foldable, groupWords, stepsWords, turns, isTask } from "../src/render/turns";
import { pages } from "../src/state/dialogs";
import type { ToolBlock } from "../src/state/slot";
import type { AskSlotProps } from "../src/views/places";
import { Transcript } from "../src/views/Transcript";
import { fold, mount } from "./render-helpers";

// AskSlot is W3's: stand in a marker that shows the props this package passes.
vi.mock("../src/views/places", async (original) => ({
  ...(await original<typeof import("../src/views/places")>()),
  AskSlot: (p: AskSlotProps) => createElement("div", { className: "ask-marker" }, `${p.request.id} ${p.index + 1}/${p.total} before=${p.before} offline=${p.offline}`),
}));

const call = (id: string, name: string, args: object): AgentEvent => ({ type: "tool_call_started", call: { id, name, arguments: JSON.stringify(args) } });
const ok = (id: string, title: string): AgentEvent => ({ type: "tool_call_finished", call_id: id, title, output: "…", is_error: false });
const bad = (id: string, title: string): AgentEvent => ({ type: "tool_call_finished", call_id: id, title, output: "no such file", is_error: true });
const ask = (id: string, callId: string | null, permission = "bash"): PermissionRequest => ({
  id,
  session_id: "s",
  tool_call_id: callId,
  permission,
  patterns: ["x"],
  always: [],
  metadata: {},
});

const started: AgentEvent[] = [{ type: "turn_started" }];
const history = (text: string) => ({ ...fold([]), blocks: [{ kind: "user" as const, id: "u1", text }], next: 1 });

describe("grouping read-only calls", () => {
  it("folds consecutive successful reads and searches into one line", async () => {
    const s = fold([call("r1", "read", { filePath: "a.rs" }), ok("r1", "a.rs"), call("r2", "read", { filePath: "b.rs" }), ok("r2", "b.rs"), call("g1", "grep", { pattern: "fn" }), ok("g1", "fn")], history("Look"));
    const [turn] = turns(s.blocks);
    expect(turn!.request?.text).toBe("Look");
    expect(turn!.items.map((i) => i.kind)).toEqual(["group"]);
    const root = await mount(<Transcript blocks={s.blocks} />);
    const group = root.querySelector("details.work-group") as HTMLDetailsElement;
    expect(group.querySelector("summary")?.textContent).toBe("Read 2 files, searched once");
    expect(group.open).toBe(false);
    expect([...group.querySelectorAll(".sub .verb")].map((v) => v.textContent)).toEqual(["Read", "Read", "Searched"]);
    expect(root.querySelector("h2.request")?.textContent).toBe("You: Look");
  });

  it("never hides a failed or refused call inside a group: each is its own visible line", async () => {
    const s = fold([
      call("r1", "read", { filePath: "a.rs" }),
      ok("r1", "a.rs"),
      call("r2", "read", { filePath: "gone.rs" }),
      bad("r2", "gone.rs"),
      call("r3", "read", { filePath: "/etc/passwd" }),
      { type: "permission_requested", request: ask("p3", "r3", "external_directory") },
      { type: "permission_resolved", request_id: "p3", reply: { type: "reject", feedback: null } },
      bad("r3", "/etc/passwd"),
      call("g1", "grep", { pattern: "fn" }),
      ok("g1", "fn"),
      call("g2", "glob", { pattern: "*.rs" }),
      ok("g2", "*.rs"),
    ]);
    expect(turns(s.blocks)[0]!.items.map((i) => (i.kind === "tool" ? i.tool.id : i.kind === "group" ? i.tools.map((t) => t.id).join("+") : i.kind))).toEqual(["r1", "r2", "r3", "g1+g2"]);
    const root = await mount(<Transcript blocks={s.blocks} />);
    const failed = [...root.querySelectorAll(".tool-failed")];
    expect(failed).toHaveLength(2);
    for (const row of failed) expect(row.closest("details:not([open]) .sub")).toBeNull();
    expect(failed[0]!.querySelector(".act")?.textContent).toBe("Readgone.rsfailed");
    expect(failed[1]!.querySelector(".act")?.textContent).toBe("Did not read/etc/passwdrefused");
    expect(root.querySelector(".work-group summary")?.textContent).toBe("Searched twice");
  });

  it("keeps a running, an asked and a subagent call out of a group", () => {
    const done = { kind: "tool", id: "x", name: "read", args: "{}", status: "done", waiting: false } as ToolBlock;
    expect(foldable(done)).toBe(true);
    expect(foldable({ ...done, status: "running" })).toBe(false);
    expect(foldable({ ...done, decision: "allowed once" })).toBe(false);
    expect(foldable({ ...done, isError: true })).toBe(false);
    expect(foldable({ ...done, subagents: [{ agent: "a", sessionId: "s", blocks: [], running: false, step: 0, tokens: 0 }] })).toBe(false);
    expect(foldable({ ...done, name: "bash" })).toBe(false);
    expect(foldable({ ...done, name: "edit" })).toBe(false);
  });

  it("says the counts in words", () => {
    const t = (name: string) => ({ kind: "tool", id: name, name, args: "{}", status: "done", waiting: false }) as ToolBlock;
    expect(groupWords([t("knowledge"), t("knowledge")])).toBe("Looked at the map twice");
    expect(groupWords([t("read"), t("list"), t("grep"), t("grep"), t("grep")])).toBe("Read 1 file, listed 1 folder, searched 3 times");
  });
});

describe("who decided", () => {
  it("says 'by you' only for an ask this window answered", async () => {
    const container = document.createElement("div");
    document.body.append(container);
    const root = createRoot(container);
    const asked = fold([call("b1", "bash", { command: "cargo test" }), { type: "permission_requested", request: ask("p1", "b1") }]);
    await act(async () => root.render(<Transcript blocks={asked.blocks} pending={asked.pending} />));
    pages.setState((s) => ({ ...s, mine: s.mine.concat("p1") }));
    const answered = fold([{ type: "permission_resolved", request_id: "p1", reply: { type: "always" } }, ok("b1", "cargo test")], asked);
    await act(async () => root.render(<Transcript blocks={answered.blocks} pending={answered.pending} />));
    expect(container.querySelector(".tool-row .act")?.textContent).toBe("Rancargo testallowed for this chat by you");
    // another window's answer, or one this tab does not remember, claims nobody
    const elsewhere = fold([call("b2", "bash", { command: "ls" }), { type: "permission_requested", request: ask("p2", "b2") }, { type: "permission_resolved", request_id: "p2", reply: { type: "once" } }, ok("b2", "ls")]);
    const other = await mount(<Transcript blocks={elsewhere.blocks} />);
    expect(other.querySelector(".tool-row .act")?.textContent).toBe("Ranlsallowed once");
  });

  it("puts the decision and a refusal's reason on the line", async () => {
    const s = fold([
      call("b1", "bash", { command: "rm -rf target" }),
      { type: "permission_requested", request: ask("p1", "b1") },
      { type: "permission_resolved", request_id: "p1", reply: { type: "reject", feedback: "keep the cache" } },
      bad("b1", "rm -rf target"),
    ]);
    const root = await mount(<Transcript blocks={s.blocks} />);
    expect(root.querySelector(".tool-failed .act")?.textContent).toBe("Did not runrm -rf targetrefused: keep the cache");
  });
});

describe("the ask in place", () => {
  it("renders AskSlot at its waiting line with the model's text before the call, and a loose ask at the end", async () => {
    const s = fold([
      ...started,
      { type: "text_delta", text: "Checking the lint gate." },
      call("b1", "bash", { command: "cargo clippy" }),
      { type: "permission_requested", request: ask("p1", "b1") },
      { type: "permission_requested", request: ask("p2", null, "doom_loop") },
    ]);
    const root = await mount(<Transcript blocks={s.blocks} pending={s.pending} offline />);
    const markers = [...root.querySelectorAll(".ask-marker")];
    expect(markers.map((m) => m.textContent)).toEqual(["p1 1/2 before=Checking the lint gate. offline=true", "p2 2/2 before= offline=true"]);
    // the first sits right after its call's line, inside the work log
    expect(markers[0]!.closest(".block")?.querySelector(".tool-waiting")).not.toBeNull();
  });
});

describe("Steps and the outcome", () => {
  it("shows the todo list as the last turn's Steps line", async () => {
    const todos = [
      { content: "Read the failing test", status: "completed", priority: "high" },
      { content: "Run clippy", status: "in_progress", priority: "high" },
      { content: "Fix it", status: "pending", priority: "high" },
    ] as const;
    expect(stepsWords([...todos])).toBe("1 of 3 · Run clippy");
    const s = history("Go");
    const root = await mount(<Transcript blocks={s.blocks} todos={[...todos]} />);
    const steps = root.querySelector("details.turn-steps") as HTMLDetailsElement;
    expect(steps.querySelector("summary")?.textContent).toBe("Steps1 of 3 · Run clippy");
    expect(steps.querySelectorAll("li")).toHaveLength(3);
    expect(steps.querySelector(".step-in_progress")?.textContent).toContain("(in progress)");
  });

  it("lists only the facts that exist, and opens a map link through openNode", async () => {
    const verdict: Verdict = {
      evidence: "failing",
      flags: ["outside_effect"],
      gaps: [],
      last_change: { seq: 1, step: 1, path: "src/lib.rs", program: null, exit: null },
      last_run: { seq: 2, step: 2, path: null, program: "cargo test", exit: { code: 101 } },
      check: null,
      changed_files: 2,
      flagged_paths: [],
      backoff_ms: 0,
      tool_timeout_ms: 0,
      wall_ms: 101_000,
      summary: "cargo test failed after the last edit",
    };
    const links = [{ key: "file:src/lib.rs", kind: "File", label: "lib.rs <b>", origin: "files" as const }];
    const root = await mount(<Outcome verdict={verdict} inMap={links} learned={[]} />);
    expect(root.querySelector(".verdict-danger")?.textContent).toBe("Failing: The last run failed.");
    expect(root.querySelector(".verdict")?.getAttribute("title")).toBe("The last run failed.");
    const facts = [...root.querySelectorAll(".outcome-fact")].map((r) => `${r.querySelector("dt")?.textContent}=${r.querySelector("dd")?.textContent}`);
    expect(facts).toEqual(["Changed=2 files, last src/lib.rs", "Last run=cargo test · exit 101", "Flags=outside effect", "Time=1 min 41 s", "In the map=lib.rs <b>"]);
    expect(root.querySelector("dd b")).toBeNull();
    await act(async () => (root.querySelector(".chip-link") as HTMLButtonElement).click());
    expect(pages.getState()).toMatchObject({ page: "knowledge", node: "file:src/lib.rs" });
    expect(root.textContent).not.toContain("Learned");
  });
});

it("isTask matches the engine's `is_task`: ASCII case only", () => {
  for (const name of ["task", "Task", "TASK"]) expect(isTask(name)).toBe(true);
  for (const name of ["tasks", " task", "tas\u212a"]) expect(isTask(name)).toBe(false);
});
