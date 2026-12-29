// One work line (UI-DESIGN-2 §4.6): verb · object (mono) · result (meta, right), opening in place to the call's output
// and diff. The state is always in words ("failed", "waits for you", "running"), never colour alone; a call someone
// was asked about says who decided.
import { createContext, memo, useContext } from "react";
import type { PermissionRequest } from "../gen";
import { NOT_RUN, type ToolBlock } from "../state/slot";
import { Icon } from "../icons/Icon";
import { visible } from "../text/visible";
import { PutButton } from "./Code";
import { mapKeyOf } from "../pages/knowledge/links";
import { Diff, diffCounts } from "./Diff";
import { Lines } from "./Lines";
import { ChildLine, childAsk, QueuedLine, TaskBody, taskLabel, taskState } from "./Subagent";
import { asksHere } from "./batch";
import { factWords, pictureOf } from "./Picture";
import { openSheet } from "../dialogs/ChatSheets";
import { cutWords, failedWord, refused, savedSnippet, verb, whoDecided, isTask } from "./turns";

/** What the transcript knows beyond the blocks: the open asks, whether the connection is down, and which calls this
 * window answered (`pages.mine` through the ask ids). */
export interface Asks {
  pending: PermissionRequest[];
  offline: boolean;
  byYou: (callId: string) => boolean;
}

export const AsksContext = createContext<Asks>({ pending: [], offline: false, byYou: () => false });

/** A one-line title: the finished call's title, else the arguments' command, path or pattern, else the raw arguments. */
export function toolTitle(block: ToolBlock): string {
  // The engine titles a call it did not start with the tool's name alone.
  if (block.title && block.output !== NOT_RUN) return block.title;
  try {
    const args = JSON.parse(block.args) as Record<string, unknown>;
    if (block.name === "snippet" && typeof args.name === "string") return `/${args.name.replace(/^\//, "")}`;
    for (const key of ["command", "description", "filePath", "file_path", "path", "pattern", "query", "url", "name"]) {
      if (typeof args[key] === "string") return args[key] as string;
    }
  } catch {
    // not JSON: shown as sent
  }
  return block.args;
}

function diffOf(block: ToolBlock): string | null {
  const meta = block.metadata as { diff?: unknown } | null | undefined;
  return typeof meta?.diff === "string" && meta.diff ? meta.diff : null;
}

/** The result's facts that exist: an exit code, a match count. */
function facts(block: ToolBlock): string | null {
  const meta = block.metadata as { exit?: unknown; matches?: unknown } | null | undefined;
  if (typeof meta?.exit === "number" && meta.exit !== 0) return `exit ${meta.exit}`;
  if (block.name === "grep" && typeof meta?.matches === "number") return meta.matches === 1 ? "1 match" : `${meta.matches} matches`;
  return null;
}

/** The command of a `bash` call that ran to its end. Null for any other: one that was refused, denied or cut is never
 * handed to the person for one Enter (TERMINAL-PANE.md §7.2). Only a command that ran has an exit code. */
function ranCommand(block: ToolBlock): string | null {
  const meta = block.metadata as { exit?: unknown } | null | undefined;
  if (block.name !== "bash" || refused(block) || typeof meta?.exit !== "number") return null;
  try {
    const { command } = JSON.parse(block.args) as { command?: unknown };
    return typeof command === "string" ? command : null;
  } catch {
    return null;
  }
}

/** `PNG`, from `image/png`. */
const kindWord = (mediaType: string) => visible(mediaType.replace(/^image\//, "").toUpperCase());

/** `queued`: a `task` call waiting for a place in the gate ("first": the first such row of its turn, which says why);
 * `person`: the person started it (`/task`, `@agent`); `child`: a subagent's own call. */
export const ToolRow = memo(function ToolRow({ block, open = false, queued, person = false, child = false }: { block: ToolBlock; open?: boolean; queued?: "first" | "next"; person?: boolean; child?: boolean }) {
  const { byYou, pending: all } = useContext(AsksContext);
  const task = isTask(block.name);
  // An item of a batch: only the asks that are its own.
  const pending = block.batch ? all.filter((r) => asksHere(block, r)) : all;
  const callId = block.batch?.of.id ?? block.id;
  const asks = task && block.status === "running" ? (block.subagents ?? []).map((c) => childAsk(callId, c, pending)) : [];
  const childAsking = asks.some(Boolean) || (task && block.status === "running" && (block.batch ? pending.length > 0 : pending.some((r) => r.child?.call_id === block.id)));
  const waiting = block.status === "running" && (block.waiting || childAsking);
  const no = refused(block);
  const cut = cutWords(block, child);
  const picture = pictureOf(block);
  const kept = savedSnippet(block);
  const command = ranCommand(block);
  const { word, named } = verb(block);
  const diff = diffOf(block);
  const counts = diff ? diffCounts(diff) : null;
  const title = visible(task ? taskLabel(block) : toolTitle(block)).slice(0, 200);
  const said = whoDecided(block, byYou(block.id));
  const who = said === cut?.word ? null : said;
  const hand = task && !no && cut?.ran !== false ? taskState(block, !!queued, waiting, person) : null;
  const state = hand ? hand.word : waiting ? "waits for you" : block.status === "running" ? "running" : cut ? cut.word : block.status === "error" && !no ? failedWord(block) : null;
  const result = [state, facts(block), who].filter(Boolean).join(" · ");
  const tone = hand ? hand.tone : waiting ? " tool-waiting" : cut ? " tool-cut" : no || block.status === "error" ? " tool-failed" : "";
  const spin = hand ? hand.spin : block.status === "running" && !waiting;
  return (
    <div className={`tool-row tool-${block.status}${tone}`}>
      <details open={open}>
        <summary className="act">
          <Icon name="chevron-right" className="icon-sm chev" />
          <span className="verb">{word}</span>
          <span className="obj">
            {named && <span className="tool-name">{visible(block.name)} </span>}
            {title}
          </span>
          <span className="res">
            {spin && <Icon name="loader-circle" className="icon-sm spin" />}
            {counts && (
              <span className="tool-counts">
                <span className="add">+{counts.added}</span> <span className="del">−{counts.removed}</span>
              </span>
            )}
            {counts && result && " · "}
            <span className="tool-state">{result}</span>
          </span>
        </summary>
        {hand ? (
          <div className="tool-body">
            <TaskBody block={block} />
          </div>
        ) : cut ? (
          <div className="tool-body">
            <p className="quiet">{cut.ran ? "Cut here: it may have finished, or stopped half-way." : "It did not run."}</p>
          </div>
        ) : picture ? (
          <div className="tool-body">
            <p className="quiet">{[factWords(picture.picture), kindWord(picture.picture.media_type)].filter(Boolean).join(" · ")}</p>
          </div>
        ) : (
        <div className="tool-body">
          {diff && <Diff diff={diff} path={title.split("/").pop() || title} note={who ?? undefined} mapKey={mapKeyOf(block)} />}
          {/* an edit's "edited" says what the diff shows */}
          {block.output !== undefined && block.output !== "" && (!diff || block.isError) && (
            <Lines text={block.output} className={block.isError ? "plain tool-output tool-error-output" : "plain tool-output"} />
          )}
          {block.output === undefined && !diff && <p className="quiet">no output yet</p>}
          {command !== null && <PutButton command={command} row={title} />}
        </div>
        )}
      </details>
      {kept && !child && (
        <p className="att-was att-edit">
          <button type="button" className="link" onClick={() => openSheet({ kind: "snippet", name: kept.name })}>
            Edit it
          </button>
        </p>
      )}
      {block.subagents?.map((c, i) => <ChildLine key={c.sessionId} c={c} ask={asks[i]} />)}
      {queued && !childAsking && !block.subagents?.length && <QueuedLine block={block} first={queued === "first"} />}
    </div>
  );
});
