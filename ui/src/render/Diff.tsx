// A unified diff (the `diff` of an edit or write) parsed here line by line and drawn as text with `+`/`−` glyphs and
// colours that are never the only signal.
import { useState } from "react";
import { Icon } from "../icons/Icon";
import { openNode } from "../state/dialogs";
import { visible, visibleLines } from "../text/visible";
import { CopyButton } from "./Code";
import { MAX_LINES } from "./Lines";
import type { useBox } from "../dialogs/whole";

/** `ln`: the line's number in the new file (old file for a removed line), from the hunk headers; absent outside one. */
export type DiffLine = { kind: "add" | "del" | "ctx" | "hunk" | "file"; text: string; ln?: number };

export function parseDiff(diff: string): DiffLine[] {
  let oldLn = 0;
  let newLn = 0;
  let inHunk = false;
  return diff
    .replace(/\n$/, "")
    .split("\n")
    .map((line): DiffLine => {
      if (!inHunk && (line.startsWith("+++") || line.startsWith("---"))) return { kind: "file", text: line };
      const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
      if (hunk) {
        oldLn = Number(hunk[1]);
        newLn = Number(hunk[2]);
        inHunk = true;
        return { kind: "hunk", text: line };
      }
      if (line.startsWith("@@")) return { kind: "hunk", text: line };
      if (line.startsWith("+")) return { kind: "add", text: line.slice(1), ...(inHunk ? { ln: newLn++ } : {}) };
      if (line.startsWith("-")) return { kind: "del", text: line.slice(1), ...(inHunk ? { ln: oldLn++ } : {}) };
      const ln = inHunk ? newLn++ : undefined;
      if (inHunk) oldLn++;
      return { kind: "ctx", text: line.startsWith(" ") ? line.slice(1) : line, ...(ln !== undefined ? { ln } : {}) };
    });
}

const GLYPH = { add: "+", del: "−", ctx: " ", hunk: "", file: "" } as const;

/** `note`: who decided, beside the file name. `mapKey`: the file's node in the map, for **Show in map** (W6 passes it;
 * without it the button is absent). `full`: every line, never cut (an ask: the person approves all of it, T44-001). */
export function Diff({
  diff,
  path,
  note,
  mapKey,
  full,
  box,
}: {
  diff: string;
  path?: string;
  note?: string;
  mapKey?: string;
  full?: boolean;
  /** An ask's: the body is a box read to its end before Allow opens (T44-012). */
  box?: ReturnType<typeof useBox>;
}) {
  const [all, setAll] = useState(!!full);
  const lines = parseDiff(diff);
  const shown = all ? lines : lines.slice(0, MAX_LINES);
  const added = lines.filter((l) => l.kind === "add").length;
  const removed = lines.filter((l) => l.kind === "del").length;
  return (
    <div className="diff" aria-label={`diff: ${added} lines added, ${removed} removed`}>
      {path && (
        <div className="code-head">
          <Icon name="file-diff" className="icon-sm" />
          <span className="path">{path}</span>
          {note && <span className="diff-note">· {visible(note)}</span>}
          <span className="spacer" />
          {mapKey && (
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => openNode(mapKey)}>
              Show in map
            </button>
          )}
          <CopyButton text={diff} label={`Copy the diff of ${path}`} />
        </div>
      )}
      <div className="diff-body" {...box?.props}>
      {shown.map((l, i) => (
        <div key={i} className={`diff-line diff-${l.kind}`}>
          <span className="ln" aria-hidden="true">
            {l.ln ?? ""}
          </span>
          <span className="diff-glyph" aria-hidden="true">
            {GLYPH[l.kind]}
          </span>
          <span className="visually-hidden">{l.kind === "add" ? "added: " : l.kind === "del" ? "removed: " : ""}</span>
          {visibleLines(l.text)}
        </div>
      ))}
      {box?.endMark}
      </div>
      {lines.length > shown.length && (
        <button type="button" className="show-all btn btn-ghost btn-sm" onClick={() => setAll(true)}>
          Show all {lines.length} lines
        </button>
      )}
    </div>
  );
}

export function diffCounts(diff: string): { added: number; removed: number } {
  const lines = parseDiff(diff);
  return { added: lines.filter((l) => l.kind === "add").length, removed: lines.filter((l) => l.kind === "del").length };
}
