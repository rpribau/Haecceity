// The slash popup (UI-DECISIONS S7, UI-VISUAL §8.13): built-in, yours, then the project's commands, each with its
// argument hint, summary and a `project` chip for commands a repository defines, and the server's name for a
// prompt of an MCP server; the composer owns the keys (↑ ↓ Tab Enter Esc) and points at the active row.
import { Fragment } from "react";
import type { SlashRow } from "../commands";
import { visible } from "../text/visible";

export const POPUP_ID = "slash-popup";
export const rowId = (name: string) => `slash-${name.replace(/[^A-Za-z0-9_-]/g, "_")}`;

/** The caption of a row's group, in the order `slashRows` sorts them. */
const groupOf = (c: SlashRow) => (c.project ? "This project" : c.snippet ? "Prompt snippets" : c.source === "builtin" ? "Built-in" : "Yours");

/** The typed prefix in the accent ink when the name starts with it (an alias match shows the name plain). */
export function Name({ name, typed, sigil = "/" }: { name: string; typed: string; sigil?: string }) {
  const n = typed && name.toLowerCase().startsWith(typed.toLowerCase()) ? typed.length : 0;
  return (
    <span className="slash-name">
      {sigil}
      {n > 0 && <mark>{visible(name.slice(0, n))}</mark>}
      {visible(name.slice(n))}
    </span>
  );
}

export function SlashPopup({ rows, selected, typed = "", onPick }: { rows: SlashRow[]; selected: number; typed?: string; onPick: (row: SlashRow) => void }) {
  const shown = rows.slice(0, 50);
  return (
    <div className="popover slash-popup">
      <ul className="popover-scroll" id={POPUP_ID} role="listbox" aria-label="Commands">
        {shown.map((row, i) => (
          <Fragment key={row.name}>
            {(i === 0 || groupOf(shown[i - 1]!) !== groupOf(row)) && (
              <li className="menu-label" role="presentation">
                {groupOf(row)}
              </li>
            )}
            <li
              id={rowId(row.name)}
              role="option"
              aria-selected={i === selected}
              className={i === selected ? "slash-row selected" : "slash-row"}
              onMouseDown={(e) => {
                e.preventDefault(); // keep the focus in the editor
                onPick(row);
              }}
            >
              <span className="slash-cmd">
                <Name name={row.name} typed={typed} />
                {row.args && <span className="slash-args"> {visible(row.args)}</span>}
              </span>
              <span className="slash-summary"> {visible(row.summary)}</span>
              {row.project ? <span className="chip chip-warn slash-project">project</span> : row.server ? <span className="chip slash-server">{visible(row.server)}</span> : <span />}
            </li>
          </Fragment>
        ))}
      </ul>
      <div className="popover-foot" aria-hidden="true">
        <span>
          <kbd className="key">↑</kbd>
          <kbd className="key">↓</kbd> move
        </span>
        <span>
          <kbd className="key">↵</kbd> run
        </span>
        <span>
          <kbd className="key">Tab</kbd> complete
        </span>
        <span>
          <kbd className="key">Esc</kbd> close
        </span>
      </div>
    </div>
  );
}
