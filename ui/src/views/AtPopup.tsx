// The `@` list over the composer (SUBAGENTS.md §8.2; the approved mock's `at-agent` and `at-file`, SA7a Q-C): the
// subagents a message can start with. It only completes the name: the person writes the rest and sends it, and the
// engine decides what an `@name` is. Names, descriptions and models can come from a project's file: text, one line.
import { Fragment } from "react";
import type { ModelChoice, SubagentInfo } from "../gen";
import { nameOf } from "../state/models";
import { visible } from "../text/visible";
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
