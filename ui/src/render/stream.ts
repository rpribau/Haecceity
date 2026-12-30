// Reading a streamed answer (DESKTOP-APP.md §5.2): the text is cut where the parser itself closed a top-level block. A
// closed block keeps the elements it was drawn with; only what comes after it is read again when text arrives. The
// drawing is always the one the whole text gives (tests/stream.test.tsx compares them at every prefix).
import type { ReactNode } from "react";
import { revealHidden } from "../text/visible";

/** What the cut needs of the parser's tree (mdast). */
export interface Parsed {
  type: string;
  children?: Parsed[];
  position?: { start: { line: number }; end: { line: number } };
}

/** An answer read so far. `parts` has every top-level block with the line break between two of them. */
export interface Read {
  text: string;
  /** Where the part that can still change starts in `text`, and how many of `parts` stand before it. */
  from: number;
  closed: number;
  parts: ReactNode[];
}

/** Parses `source` and draws its parts, the first with the key `key`. */
export type Reader = (source: string, key: number) => { tree: Parsed; parts: ReactNode[] };

const nothing: Read = { text: "", from: 0, closed: 0, parts: [] };

/** A link or a footnote defined here can change any other paragraph. */
const defines = (node: Parsed): boolean =>
  node.type === "definition" || node.type === "footnoteDefinition" || (node.children?.some(defines) ?? false);

/** Whether the text can be cut between `block` and `next`. Only at a blank line: right under another block, or anywhere
 * under indented code, the parser reads some blocks differently than it does alone ("10)" starts no list there). */
function isClosed(block: Parsed, next: Parsed, lines: string[]): boolean {
  const start = next.position!.start.line;
  if (start - block.position!.end.line < 2) return false;
  if (block.type === "code" && !/^ {0,3}(```|~~~)/.test(lines[block.position!.start.line - 1]!)) return false;
  // A list still goes on after a blank line: the "2" being written can become its item "2.".
  return !(block.type === "list" && start === lines.length && /^\s*\d+$/.test(lines[start - 1]!));
}

/** `text` read, using what `last` (an earlier read, of any text) already has of it. */
export function readOn(last: Read | null, text: string, read: Reader): Read {
  const { from, closed, parts } = last && text.startsWith(last.text) ? last : nothing;
  const open = text.slice(from);
  const fresh = read(revealHidden(open), closed);
  const all = [...parts.slice(0, closed), ...fresh.parts];
  const blocks = fresh.tree.children ?? [];
  if (defines(fresh.tree)) {
    // Read whole: what was closed before the definition arrived may point at it.
    return { text, from: 0, closed: 0, parts: from ? read(revealHidden(text), 0).parts : all };
  }
  const lines = open.split("\n");
  let at = blocks.length - 1;
  while (at > 0 && !isClosed(blocks[at - 1]!, blocks[at]!, lines)) at--;
  if (at <= 0) return { text, from, closed, parts: all };
  const before = lines.slice(0, blocks[at]!.position!.start.line - 1);
  return { text, from: from + before.join("\n").length + 1, closed: closed + 2 * at, parts: all };
}
