// Subagents in the transcript (SUBAGENTS.md §8.4, the approved mock docs/design/ui-mock-3/subagents.html, SA7c): the
// `task` row is the hand-off and opens to what came back (the report's body, then Read / Changed / Cost from the
// record); under it one line per child is its work and opens to its calls (live with their outputs; after a reload
// from the record, without them). Every label, name, argument and report is model or project text: drawn as text,
// through `visible`, one line where it is a line.
import { useEffect, useState } from "react";
import type { PermissionRequest } from "../gen";
import type { Child, ChildRecord, ToolBlock } from "../state/slot";
import { slot, useStore } from "../state/store";
import { app } from "../state/app";
import { findModel, nameOf } from "../state/models";
import { askSummary } from "../dialogs/Cards";
import { Icon } from "../icons/Icon";
import { visible } from "../text/visible";
import { Lines } from "./Lines";
import { ToolRow } from "./ToolRow";
import { wasStopped } from "./batch";

/** Every word a person reads about a subagent (SA7a's words W4 to W17, as approved). */
export const SA = {
  handing: "Handing off",
  handed: "Handed off",
  running: "running",
  queued: "waits its turn",
  queuedWhy: (provider: string) => `${provider} runs one subagent at a time`,
  queuedLimited: "the provider limited requests",
  queuedNext: "It starts when the one before it ends.",
  asks: "waits for you",
  done: "done",
  question: "came back with a question",
  steps: (n: number) => `hit its step limit (${n})`,
  time: (s?: number) => (s === undefined ? "hit its time limit" : `hit its time limit (${s >= 60 && s % 60 === 0 ? `${s / 60} min` : secs(s)})`),
  tokens: (n?: number) => (n === undefined ? "hit this turn's token limit" : `hit this turn's ${kilo(n).replace(".0k", "k")} token limit`),
  failed: "failed",
  stopped: "stopped by you",
  stoppedBody: "Stopped before it reported.",
  readOnly: "read-only",
  byYou: "by you",
  kept: "Kept after the turn: what it called, not what each call returned.",
  report: "What came back. The model read this and answered from it.",
  from: "From subagent",
  always: "for this subagent",
  stopOne: "Esc or Stop ends it with the turn",
  stopAll: "Esc or Stop ends them all with the turn",
} as const;

const STATUS: Record<string, string> = { completed: SA.done, needs_input: SA.question, failed: SA.failed };

/** A finished child's state in words (never colour alone). */
export function statusWords(r: ChildRecord): string {
  if (r.status === "max_steps") return SA.steps(r.limit ?? r.steps);
  if (r.status === "timeout") return SA.time(r.limit);
  if (r.status === "budget") return SA.tokens(r.limit);
  return STATUS[r.status] ?? visible(r.status);
}

export const kilo = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n));
export const secs = (s: number) => (s >= 60 ? `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, "0")} s` : `${s} s`);
const callsWord = (n: number) => (n === 1 ? "1 call" : `${n} calls`);
const filesWord = (n: number) => (n === 0 ? "read nothing" : n === 1 ? "read 1 file" : `read ${n} files`);
const changedWord = (n: number) => (n === 0 ? "changed nothing" : n === 1 ? "changed 1 file" : `changed ${n} files`);
const cut = (t: string, n: number) => (t.length > n ? `${t.slice(0, n - 1)}…` : t);

/** The running verb of a child's call, as the work lines say it. */
const NOW: Record<string, string> = { read: "Reading", grep: "Searching", glob: "Searching", list: "Listing", knowledge: "Looking at the map" };
const DONE: Record<string, string> = { read: "Read", grep: "Searched", glob: "Searched", list: "Listed", knowledge: "Looked at the map" };

function args(block: ToolBlock): Record<string, unknown> {
  try {
    const v = JSON.parse(block.args) as unknown;
    return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

/** What the task row names: the record's label, else the call's `description`, else the brief's first 40 characters
 * (as the engine labels it, `task.rs`). The engine's title prefix `<agent>: ` is dropped: the child's line names it. */
export function taskLabel(block: ToolBlock): string {
  const kept = block.subagents?.find((c) => c.record)?.record?.label;
  if (kept) return kept;
  const a = args(block);
  if (typeof a.description === "string" && a.description.trim()) return a.description.trim();
  if (typeof a.prompt === "string" && a.prompt.trim()) return [...a.prompt.trim()].slice(0, 40).join("");
  return block.title ?? "";
}

/** The agent a call names before its child has sent anything (a call that waits its turn). */
function agentOf(block: ToolBlock): string {
  const a = args(block);
  return typeof a.subagent_type === "string" ? a.subagent_type : "subagent";
}

/** The report's body (SA7a Q-D): the tool output without the lines the harness writes (the opening tag, the
 * `<files/>` line, `</task>` and the closing sentence); the record holds those facts. Null when the output does not
 * have that shape (it is then shown as is). */
export function reportBody(output: string): string | null {
  const lines = output.split("\n");
  if (!lines[0]?.startsWith("<task ")) return null;
  const start = lines[1]?.startsWith("<files ") ? 2 : 1;
  const end = lines.lastIndexOf("</task>");
  return end < start ? null : lines.slice(start, end).join("\n");
}

/** Seconds since this page first saw the child, while it runs (the record has the real figure after). */
const seen = new Map<string, number>();
function useSeconds(id: string, running: boolean): number {
  if (!seen.has(id)) seen.set(id, Date.now());
  const [, tick] = useState(0);
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, [running]);
  return Math.floor((Date.now() - seen.get(id)!) / 1000);
}

/** The open ask of this child, if any: by its typed `child` (SA4) or by the id of one of the child's own calls. */
export function childAsk(callId: string, c: Child | undefined, pending: PermissionRequest[]): PermissionRequest | undefined {
  return pending.find((r) => r.child?.call_id === callId || (!!c && c.blocks.some((b) => b.kind === "tool" && b.id === r.tool_call_id)));
}

/** The state of a `task` row in words, with its tone. */
export function taskState(block: ToolBlock, queued: boolean, asking: boolean, person = false): { word: string; tone: string; spin: boolean } {
  if (block.status === "running") {
    if (asking) return { word: SA.asks, tone: " tool-waiting", spin: false };
    const by = person ? ` · ${SA.byYou}` : "";
    if (queued) return { word: SA.queued + by, tone: "", spin: false };
    return { word: SA.running + by, tone: "", spin: true };
  }
  if (block.status === "error") {
    if (wasStopped(block.output)) return { word: SA.stopped, tone: "", spin: false };
    return { word: SA.failed, tone: " tool-failed", spin: false };
  }
  const records = (block.subagents ?? []).flatMap((c) => (c.record ? [c.record] : []));
  const odd = records.find((r) => r.status !== "completed");
  const word = odd ? statusWords(odd) : SA.done;
  return { word: records.some((r) => r.by === "person") ? `${word} · ${SA.byYou}` : word, tone: "", spin: false };
}

/** The harness's facts about a finished child, from its record. */
function Facts({ r }: { r: ChildRecord }) {
  const list = (paths: string[]) =>
    paths.length ? paths.slice(0, 3).map(visible).join(", ") + (paths.length > 3 ? `, +${paths.length - 3} more` : "") : "nothing";
  const total = r.promptTokens + r.completionTokens;
  const rows: [string, string][] = [
    ["Read", list(r.read)],
    ["Changed", list(r.changed)],
    [
      "Cost",
      `${r.steps} ${r.steps === 1 ? "step" : "steps"} · ${callsWord(r.calls.length + r.moreCalls)} · ${secs(r.seconds)} · ${kilo(total)} tokens (${kilo(r.promptTokens)} in, ${kilo(r.completionTokens)} out)`,
    ],
  ];
  return (
    <dl className="outcome-facts sa-facts">
      {rows.map(([k, v]) => (
        <div key={k} className="outcome-fact">
          <dt>{k}</dt>
          <dd>{v}</dd>
        </div>
      ))}
    </dl>
  );
}

/** What the task row opens to. */
export function TaskBody({ block }: { block: ToolBlock }) {
  if (block.status === "running" || block.output === undefined) return <p className="quiet">no output yet</p>;
  if (block.status === "error") {
    if (wasStopped(block.output)) return <p className="quiet">{SA.stoppedBody}</p>;
    return <Lines text={block.output ?? ""} className="plain tool-output tool-error-output" />;
  }
  const output = block.output ?? "";
  const body = reportBody(output);
  const records = (block.subagents ?? []).flatMap((c) => (c.record ? [c.record] : []));
  return (
    <>
      <p className="quiet sa-caption">{SA.report}</p>
      <Lines text={body ?? output} className="plain tool-output" />
      {records.map((r, i) => (
        <Facts key={i} r={r} />
      ))}
    </>
  );
}

/** One child's own line under its task row: who and on what, what it costs; it opens to its calls. */
export function ChildLine({ c, ask }: { c: Child; ask?: PermissionRequest }) {
  const r = c.record;
  const seconds = useSeconds(c.sessionId, c.running);
  const tools = c.blocks.filter((b): b is ToolBlock => b.kind === "tool");
  // The built-in explore has a fixed read-only tool list (SUBAGENTS.md [B1]); any other agent says so from its record.
  const readOnly = r ? r.readOnly : c.start?.read_only || c.agent === "explore";
  const models = useStore(app, (s) => s.models);
  const model = r?.model ?? c.start?.model;
  // Its name in the catalog; a model the catalog lacks by its id's last part, as Settings names one.
  const on = model ? ` · on ${findModel(models, model) ? nameOf(models, model) : visible(model.slice(model.lastIndexOf("/") + 1) || model)}` : "";
  let obj: React.ReactNode;
  let res: string;
  if (c.running) {
    const last = tools[tools.length - 1];
    const step = c.step ? `step ${c.step}` : "starting";
    if (ask) {
      obj = (
        <>
          {step} · <span className="sa-wait">{SA.asks}</span>
          : {askSummary(ask)}
        </>
      );
    } else obj = last ? `${step} · ${NOW[last.name] ?? `Using ${visible(last.name)}`} ${cut(visible(callArg(last)), 120)}${on}` : step + on;
    res = [readOnly && SA.readOnly, secs(seconds), c.tokens ? `${kilo(c.tokens)} tokens` : null].filter(Boolean).join(" · ");
  } else if (r) {
    obj = `${callsWord(r.calls.length + r.moreCalls)} · ${filesWord(r.read.length)} · ${changedWord(r.changed.length)}${on}`;
    res = `${r.steps} ${r.steps === 1 ? "step" : "steps"} · ${secs(r.seconds)} · ${kilo(r.promptTokens + r.completionTokens)} tokens`;
  } else {
    obj = callsWord(tools.length) + on;
    res = c.tokens ? `${kilo(c.tokens)} tokens` : "";
  }
  // Live rows (with their outputs, until a reload); after a reload the record's calls, opening to nothing.
  const kept = r && !c.blocks.length;
  return (
    <details className="subagent">
      <summary className="act">
        <Icon name="chevron-right" className="icon-sm chev" />
        <span className="verb">{visible(c.agent)}</span>
        <span className="obj sa-now">{obj}</span>
        <span className="res">
          {res}
          {c.running && !ask && <Icon name="loader-circle" className="icon-sm spin" />}
        </span>
      </summary>
      <div className="sub subagent-rows">
        {kept ? (
          <>
            {r.calls.map((call, i) => (
              <div key={i} className={`tool-row tool-done${call.error ? " tool-failed" : ""}`}>
                <div className="act sub-call">
                  <span className="chev-space" aria-hidden="true" />
                  <span className="verb">{DONE[call.tool] ?? "Used"}</span>
                  <span className="obj">
                    {!DONE[call.tool] && <span className="tool-name">{visible(call.tool)} </span>}
                    {visible(quoted(call.tool, call.arg))}
                  </span>
                  <span className="res">
                    <span className="tool-state">{call.error ? SA.failed : ""}</span>
                  </span>
                </div>
              </div>
            ))}
            {r.moreCalls > 0 && <p className="quiet sa-more">+{r.moreCalls} more calls, not listed (the record keeps 40 at most)</p>}
            <p className="quiet sa-kept">{SA.kept}</p>
          </>
        ) : (
          // Each call on its own row, as the mock draws them (no folding: this list is what the child did); the
          // child's ask is drawn once, at the task row, and its text is the report above.
          tools.map((t) => <ToolRow key={t.id} block={t} />)
        )}
      </div>
    </details>
  );
}

/** A call that waits for a place in the gate: no child yet (SA7a Q-A). The first such row says why. */
export function QueuedLine({ block, first }: { block: ToolBlock; first: boolean }) {
  const provider = useStore(slot, (s) => s.settings?.model.split("/")[0] ?? "");
  // The reason holds only on the default of one at a time (`nvidia`, SUBAGENTS.md §6.3); elsewhere it just waits.
  const limited = useStore(slot, (s) => !!s.oneAtATime);
  const reason = limited ? SA.queuedLimited : provider === "nvidia" ? SA.queuedWhy(provider) : null;
  const why = first && reason ? `${SA.queued}: ${reason}` : SA.queued;
  const agent = agentOf(block);
  return (
    <details className="subagent">
      <summary className="act">
        <Icon name="chevron-right" className="icon-sm chev" />
        <span className="verb">{visible(agent)}</span>
        <span className="obj sa-now">{why}</span>
        <span className="res">{agent === "explore" ? SA.readOnly : ""}</span>
      </summary>
      <div className="sub subagent-rows">
        <p className="quiet">{SA.queuedNext}</p>
      </div>
    </details>
  );
}

/** The argument a child's live call shows (as the record's `arg`: the command, path or pattern). */
function callArg(b: ToolBlock): string {
  const a = args(b);
  for (const key of ["pattern", "filePath", "path", "query", "url", "name", "command"]) {
    if (typeof a[key] === "string") return quoted(b.name, (a[key] as string).split("\n")[0]!);
  }
  return b.title ?? "";
}

/** A search pattern is quoted, as the work lines show one. */
const quoted = (tool: string, arg: string) => (tool === "grep" ? `"${arg}"` : arg);
