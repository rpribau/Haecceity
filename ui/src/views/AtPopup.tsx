// The `@` list over the composer (SUBAGENTS.md §8.2; the approved mock's `at-agent` and `at-file`, SA7a Q-C): the
// subagents a message can start with. It only completes the name: the person writes the rest and sends it, and the
// engine decides what an `@name` is. Names, descriptions and models can come from a project's file: text, one line.
// `@server:` lists what a connected MCP server can give (0.3.2 MP2, V0.3.2-PART-B.md §5.3; the mock's `files-*`): its names
// and addresses are the server's text, and choosing one makes a chip.
import { Fragment, useEffect, useState } from "react";
import type { McpStatus, ModelChoice, SubagentInfo } from "../gen";
import { sizeWords } from "../render/Picture";
import { nameOf } from "../state/models";
import { visible } from "../text/visible";
import { askResources, SAY, typedResource, type ResourcesFound, type ServerResource } from "./attach";
import { Name, POPUP_ID } from "./SlashPopup";

export const atRowId = (i: number) => `at-row-${i}`;
export const AT_NOTE_ID = "at-file-note";

/** Where a subagent comes from, as `/task` alone says it. */
function origin(a: SubagentInfo, models: ModelChoice[]): string {
  if (a.built_in) return "built in";
  return a.model ? `configured, on ${nameOf(models, a.model)}` : "configured";
}

/** `selected` is -1 when the list only informs (the draft goes on after a file's name): no key is taken then. */
export function AtPopup({ rows, selected, typed, models, onPick }: { rows: SubagentInfo[]; selected: number; typed: string; models: ModelChoice[]; onPick: (row: SubagentInfo) => void }) {
  const file = rows.find((a) => a.file);
  return (
    <div className="popover slash-popup at-popup">
      <ul className="popover-scroll" id={POPUP_ID} role="listbox" aria-label="Subagents and files">
        {rows.map((a, i) => (
          <Fragment key={a.name}>
            {(i === 0 || rows[i - 1]!.file !== a.file) && (
              <li className="menu-label" role="presentation">
                {a.file ? "Files" : "Subagents: runs your message there"}
              </li>
            )}
            <li
              id={atRowId(i)}
              role="option"
              aria-selected={i === selected}
              className={i === selected ? "slash-row selected" : "slash-row"}
              onMouseDown={(e) => {
                e.preventDefault(); // keep the focus in the editor
                onPick(a);
              }}
            >
              <span className="slash-cmd">
                <Name sigil="@" name={a.name} typed={typed} />
              </span>
              <span className="slash-summary"> {a.file ? "a file in this folder: the message refers to it" : visible(a.description ?? "")}</span>
              {a.file ? <span /> : <span className="chip">{origin(a, models)}</span>}
            </li>
          </Fragment>
        ))}
        {file && (
          <li className="menu-label sa-note" role="presentation" id={AT_NOTE_ID}>
            {visible(file.name)} is a file here, so @{visible(file.name)} points at it. To run the subagent: /task @{visible(file.name)} …
          </li>
        )}
      </ul>
      {selected >= 0 && (
        <div className="popover-foot" aria-hidden="true">
          <span>
            <kbd className="key">↑</kbd>
            <kbd className="key">↓</kbd> move
          </span>
          <span>
            <kbd className="key">↵</kbd> choose
          </span>
          <span>
            <kbd className="key">Esc</kbd> close
          </span>
        </div>
      )}
    </div>
  );
}

const TYPING_MS = 40;
const LOOKING_MS = 300;

export interface ServerFiles {
  server: string;
  rows: ServerResource[];
  /** Said when there is no row. */
  why: string | null;
  /** Said under more rows than the list holds. */
  more: string;
  /** The answer is on its way: Enter waits for it. */
  looking: boolean;
}

/** The list for a draft that ends in `@server:` and part of a name, of a server that is connected; else null. */
export function useServerFiles(draft: string, mcp: Record<string, McpStatus>): ServerFiles | null {
  const typed = typedResource(draft);
  const server = typed && mcp[typed.server]?.type === "connected" ? typed.server : null;
  const filter = typed?.filter ?? "";
  const [found, setFound] = useState<(ResourcesFound & { server: string; filter: string }) | null>(null);
  useEffect(() => {
    if (!server) return setFound(null);
    let on = true;
    let timer: ReturnType<typeof setTimeout>;
    const ask = async () => {
      const answer = await askResources(server, filter);
      if (!on) return;
      setFound({ ...answer, server, filter });
      if (answer.state === "loading") timer = setTimeout(() => void ask(), LOOKING_MS);
    };
    timer = setTimeout(() => void ask(), TYPING_MS);
    return () => {
      on = false;
      clearTimeout(timer);
    };
  }, [server, filter]);
  if (!server) return null;
  const known = found?.server === server ? found : null;
  const answered = known?.filter === filter;
  // Until the answer to a longer name is here, the rows that still hold it: what is drawn is what a key takes.
  const q = filter.toLowerCase();
  const rows = (known?.resources ?? []).filter((r) => answered || r.name.toLowerCase().includes(q) || r.uri.toLowerCase().includes(q));
  const looking = !answered || known?.state === "loading";
  // Words after a name nobody has are the message going on.
  if (!rows.length && /\s/.test(filter)) return null;
  const name = visible(server);
  const why = rows.length ? null : looking ? SAY.resAsking(name) : known?.state === "failed" ? SAY.resFailed(name) : known?.total ? SAY.resNone(name) : SAY.resEmpty(name);
  return { server, rows, why, more: answered && known && known.matches > rows.length ? SAY.resMany(rows.length, known.matches) : "", looking: looking && !rows.length };
}

export function ServerFilesPopup({ files, selected, onPick }: { files: ServerFiles; selected: number; onPick: (row: ServerResource) => void }) {
  const label = `Files of the server ${visible(files.server)}`;
  useEffect(() => {
    // In braces: Chrome's scrollIntoView gives a promise, which React would call as the clean-up.
    document.getElementById(atRowId(selected))?.scrollIntoView?.({ block: "nearest" });
  }, [selected]);
  return (
    <div className="popover att-pop">
      <ul className="att-hits" id={POPUP_ID} role="listbox" aria-label={label}>
        <li className="menu-label" role="presentation">
          From the server {visible(files.server)}
        </li>
        {files.rows.map((r, i) => (
          <li
            key={r.uri}
            id={atRowId(i)}
            role="option"
            aria-selected={i === selected}
            className="att-hit"
            onMouseDown={(e) => e.preventDefault()} // keep the focus in the editor
            onClick={() => onPick(r)}
          >
            <span className="att-res" title={visible(r.uri)}>
              <b>{visible(r.name)}</b> {visible(r.uri)}
            </span>
            <span className="att-2nd">{r.bytes === undefined ? "" : sizeWords(r.bytes)}</span>
          </li>
        ))}
        {files.why && (
          <li className="att-why" role="presentation">
            {files.why}
          </li>
        )}
      </ul>
      <div className="popover-foot att-foot">
        <span>{files.more}</span>
        <span className="hide-narrow" aria-hidden="true">
          <kbd className="key">↵</kbd> attach <kbd className="key">Esc</kbd> close
        </span>
      </div>
    </div>
  );
}
