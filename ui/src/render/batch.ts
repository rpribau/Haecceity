// SUBAGENTS SA5: a batch (`tasks` instead of `prompt`) drawn as one `task` row per item, each with its own child, record
// and part of the result, so every rule of a single call holds for an item (SA7d). Pure.
import type { PermissionRequest } from "../gen";
import type { ToolBlock } from "../state/slot";

/** `hae_protocol::keys::is_task`: the registry resolves names without ASCII case, so the model's `Task` is the same
 * tool (T70-001). A regex without `u`: no non-ASCII letter folds onto these. */
export const isTask = (name: string): boolean => /^task$/i.test(name);

/** `ToolError::Cancelled` as the engine words it (`hae-tools/src/tool.rs`); older transcripts say "Cancelled". */
export const wasStopped = (output: string | undefined): boolean =>
  !!output && (output.trim() === "[Tool execution was interrupted]" || output.startsWith("Cancelled"));

interface Task {
  prompt?: unknown;
  subagent_type?: unknown;
}

function tasksOf(args: string): Task[] | null {
  try {
    const a = JSON.parse(args) as { prompt?: unknown; tasks?: unknown } | null;
    if (!a || !Array.isArray(a.tasks) || !a.tasks.length || (typeof a.prompt === "string" && a.prompt.trim())) return null;
    return a.tasks.map((t: unknown) => (t && typeof t === "object" ? t : {}));
  } catch {
    return null;
  }
}

/** The blocks of a batch's result: a report whole, an error without the lines around it. The engine writes the tags; no
 * child's text holds one (`task.rs`, `escape_body`). */
export function taskBlocks(output: string): { failed: boolean; text: string }[] {
  const blocks: string[][] = [];
  for (const line of output.split("\n")) {
    if (line.startsWith("<task ")) blocks.push([]);
    blocks[blocks.length - 1]?.push(line);
  }
  return blocks.map((lines) => {
    const status = /^<task agent="[^"]*" status="([a-z_]+)"/.exec(lines[0]!)?.[1];
    if (status !== "refused" && status !== "failed") return { failed: false, text: lines.join("\n") };
    const end = lines.indexOf("</task>");
    const body = lines.slice(1, end < 0 ? undefined : end).filter((l) => !l.startsWith("<files "));
    return { failed: true, text: body.join("\n") };
  });
}

/** The items of a batch call as calls of their own; null for any other call, and for a batch that returned something
 * else than one block per item (refused or rejected whole): that is one row. */
export function batchItems(t: ToolBlock): ToolBlock[] | null {
  const tasks = isTask(t.name) ? tasksOf(t.args) : null;
  if (!tasks) return null;
  const stopped = t.status === "error" && wasStopped(t.output);
  const blocks = t.status === "running" || stopped ? [] : taskBlocks(t.output ?? "");
  if (t.status !== "running" && !stopped && blocks.length !== tasks.length) return null;
  return tasks.map((task, index) => {
    const own = (t.subagents ?? []).filter((c) => (c.record?.item ?? c.start?.item) === index);
    const item: ToolBlock = { kind: "tool", id: `${t.id}#${index}`, name: t.name, args: JSON.stringify(task), status: t.status, waiting: false, batch: { of: t, index } };
    if (own.length) item.subagents = own;
    const block = blocks[index];
    if (block) return { ...item, status: block.failed ? "error" : "done", isError: block.failed, output: block.text };
    if (stopped) return { ...item, isError: true, output: t.output };
    // It ended, the call not yet: its report comes with the whole result.
    const child = own[0];
    if (child?.failed !== undefined) return { ...item, status: "error", isError: true, output: child.failed };
    return child && !child.running ? { ...item, status: "done" } : item;
  });
}

/** Whether `r` is asked by, or about, the row `t`. Of a batch: the item whose child asks (its session), else the item
 * the `task` ask is about (its agent and brief), else the first, so no ask is ever left undrawn. */
export function asksHere(t: ToolBlock, r: PermissionRequest): boolean {
  if (!t.batch) return r.tool_call_id === t.id || r.child?.call_id === t.id || (isTask(t.name) && ownCall(t, r));
  const { of, index } = t.batch;
  if (r.tool_call_id !== of.id && r.child?.call_id !== of.id && !ownCall(of, r)) return false;
  const child = of.subagents?.find((c) => c.sessionId === r.session_id)?.start?.item;
  if (child !== undefined) return child === index;
  const { agent, brief } = (r.metadata ?? {}) as { agent?: unknown; brief?: unknown };
  const at = tasksOf(of.args)!.findIndex(
    (k) => typeof brief === "string" && typeof k.prompt === "string" && k.prompt.startsWith(brief) && (k.subagent_type === undefined || k.subagent_type === agent),
  );
  return Math.max(at, 0) === index;
}

/** `r` waits on a call one of `t`'s children made. */
const ownCall = (t: ToolBlock, r: PermissionRequest): boolean =>
  (t.subagents ?? []).some((c) => c.blocks.some((b) => b.kind === "tool" && b.id === r.tool_call_id));
