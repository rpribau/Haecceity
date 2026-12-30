// Terminal › Keys (map-SETTINGS §3 N5, the mock's keys table): each action of the terminal UI, its keys, Change and
// Reset. The wire serves only what a file holds, so the page keeps the actions and their built-in keys (a test reads
// crates/hae-tui/src/keymap.rs). A change writes the whole map (F11), one name at a time. Esc, Ctrl+C and Ctrl+D
// always stop, clear and leave, whatever is saved (LOCKED in the program).
import { useState, type KeyboardEvent } from "react";
import "./keys.css";
import type { JsonValue, SettingRow } from "../../../gen";
import { visible } from "../../../text/visible";
import { wordsFor } from "../Row";
import { change, notes } from "../save";
import type { RowControlProps } from "../sections";

/** `[name, words, built-in keys]`. The two "first and last message" defaults hold the same keys everywhere; macOS only
 * names Alt first. */
export const ACTIONS: [string, string, string][] = [
  ["input_submit", "Send", "enter"],
  ["input_steer", "Steer the running turn", "ctrl+s,ctrl+enter"],
  ["input_newline", "New line", "shift+enter,alt+enter,ctrl+j"],
  ["session_interrupt", "Stop the turn", "esc"],
  ["agent_cycle", "Next agent", "tab"],
  ["mode_cycle", "Next permission mode", "shift+tab"],
  ["thinking_toggle", "Thinking level", "ctrl+t"],
  ["display_thinking", "Show or hide thinking", "ctrl+o"],
  ["messages_page_up", "Page up", "pageup"],
  ["messages_page_down", "Page down", "pagedown"],
  ["messages_first", "First message", "ctrl+home,alt+pageup"],
  ["messages_last", "Last message", "ctrl+end,alt+pagedown"],
  ["input_clear", "Clear the line", "ctrl+c"],
  ["evidence", "What was checked", "ctrl+g"],
  ["app_exit", "Leave", "ctrl+d"],
];
const LOCKED: [string, string][] = [
  ["session_interrupt", "esc"],
  ["input_clear", "ctrl+c"],
  ["app_exit", "ctrl+d"],
];

const NAMED = "enter|return|esc|escape|tab|backspace|delete|del|up|down|left|right|home|end|pageup|pgup|pagedown|pgdn|space|f\\d{1,2}";
const ONE = new RegExp(`^(?:(?:ctrl|control|alt|meta|option|shift)\\+)*(?:${NAMED}|[^+,\\s])$`, "i");

/** What `parse_key` of the terminal takes: the terminal drops a word it does not know, so the page refuses it here. */
export const knownKeys = (text: string) => text.trim() === "none" || (text.trim() !== "" && text.split(",").every((k) => ONE.test(k.trim())));

const PRESSED: Record<string, string> = { Enter: "enter", Tab: "tab", Backspace: "backspace", Delete: "delete", ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Home: "home", End: "end", PageUp: "pageup", PageDown: "pagedown", " ": "space" };

/** A key press as the file writes it, or null for one it has no word for. */
export function pressed(e: { key: string; code: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }): string | null {
  // With Ctrl or Alt the character may be composed (Alt on macOS): the physical letter or digit is what was meant.
  const physical = (e.ctrlKey || e.altKey) && /^(?:Key|Digit)(.)$/.exec(e.code)?.[1];
  const name = physical ? physical.toLowerCase() : (PRESSED[e.key] ?? (/^F\d{1,2}$/.test(e.key) ? e.key.toLowerCase() : [...e.key].length === 1 && !"+,".includes(e.key) ? e.key.toLowerCase() : null));
  if (!name) return null;
  const printable = [...name].length === 1;
  const mods = [e.ctrlKey && "ctrl", e.altKey && "alt", e.shiftKey && !(printable && !e.ctrlKey && !e.altKey) && "shift"].filter(Boolean);
  return [...mods, name].join("+");
}

const Keys = ({ spec }: { spec: string }) =>
  spec === "none" ? (
    <span>None</span>
  ) : (
    <>
      {spec.split(",").map((k, i) => (
        <kbd key={i}>{visible(k.trim())}</kbd>
      ))}
    </>
  );

const mapOf = (v: JsonValue | null | undefined) => Object.fromEntries(Object.entries((v ?? {}) as Record<string, JsonValue>).filter((x): x is [string, string] => typeof x[1] === "string"));

export function KeysTable({ host, env, blocked }: RowControlProps) {
  const [asking, setAsking] = useState<{ name: string; typed: string | null } | null>(null);
  const [problem, setProblem] = useState("");
  if (!host) return null;
  const effective = mapOf(host.value);
  const mine = mapOf(host.mine);
  const keysOf = (name: string, built: string) => effective[name] ?? built;

  const save = (name: string, spec: string | undefined, gesture: { isTrusted: boolean }) => {
    const next: Record<string, string> = { ...mine };
    if (spec === undefined) delete next[name];
    else next[name] = spec;
    const row: SettingRow = host;
    setAsking(null);
    setProblem("");
    void change([{ row, ...(Object.keys(next).length ? { value: next } : {}) }], gesture, { from: "terminal", ...wordsFor(env), label: () => "Keys" });
  };
  const take = (name: string, spec: string, gesture: { isTrusted: boolean }) => {
    if (!knownKeys(spec)) return setProblem("The terminal does not know that key. Write it like ctrl+s, shift+enter, f2 or none.");
    if (name === "input_submit" && spec.trim() === "none") return setProblem("Send keeps a key: without one nothing could be sent.");
    save(name, spec.trim().toLowerCase(), gesture);
  };
  const capture = (name: string, e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation(); // Escape here cancels the change, not Settings
    if (e.key === "Escape") return setAsking(null);
    if (e.repeat || ["Shift", "Control", "Alt", "Meta", "CapsLock"].includes(e.key)) return;
    const spec = pressed(e);
    if (!spec) return setProblem("The terminal has no name for that key. Type it instead.");
    take(name, spec, e.nativeEvent);
  };

  return (
    <div className="st-keys">
      <table>
        <caption className="visually-hidden">Keys of the terminal</caption>
        <thead>
          <tr>
            <th scope="col">Action</th>
            <th scope="col">Keys</th>
            <th scope="col">
              <span className="visually-hidden">Change</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {ACTIONS.map(([name, words, built]) => {
            const spec = keysOf(name, built);
            const locked = LOCKED.find(([n]) => n === name)?.[1];
            const others = ACTIONS.filter(([n, , d]) => n !== name && keysOf(n, d) !== "none" && keysOf(n, d).split(",").some((k) => spec.split(",").includes(k))).map(([, w]) => w);
            return (
              <tr key={name}>
                <th scope="row">{words}</th>
                <td>
                  <Keys spec={spec} />
                  {locked && <span className="d"> {locked} always works</span>}
                  {others.length > 0 && <p className="swarn">Also used by {others.join(", ")}.</p>}
                </td>
                <td>
                  {asking?.name === name ? (
                    <span className="st-add">
                      {asking.typed === null ? (
                        <button type="button" className="btn btn-secondary btn-sm" ref={(el) => el?.focus()} onKeyDown={(e) => capture(name, e)}>
                          Press a key…
                        </button>
                      ) : (
                        <input
                          className="field st-text mono"
                          aria-label={`Keys for ${words}`}
                          value={asking.typed}
                          spellCheck={false}
                          autoComplete="off"
                          ref={(el) => el?.focus()}
                          onChange={(e) => setAsking({ name, typed: e.target.value })}
                          onKeyDown={(e) => {
                            if (e.key === "Escape") (e.preventDefault(), e.stopPropagation(), setAsking(null));
                            else if (e.key === "Enter") take(name, asking.typed!, e.nativeEvent);
                          }}
                        />
                      )}
                      {asking.typed === null ? (
                        <button type="button" className="btn btn-ghost btn-sm" onClick={() => setAsking({ name, typed: spec })}>
                          Type it instead
                        </button>
                      ) : (
                        <button type="button" className="btn btn-secondary btn-sm" onClick={(e) => take(name, asking.typed!, e.nativeEvent)}>
                          Save
                        </button>
                      )}
                      <button type="button" className="btn btn-ghost btn-sm" onClick={() => (setAsking(null), setProblem(""))}>
                        Cancel
                      </button>
                    </span>
                  ) : (
                    <span className="st-add">
                      <button
                        type="button"
                        className="btn btn-ghost btn-sm"
                        aria-label={`Change the keys for ${words}`}
                        disabled={!!blocked}
                        title={blocked ?? undefined}
                        onClick={() => {
                          setProblem("");
                          notes.setState((n) => {
                            const { [host.key]: _, ...rest } = n;
                            return rest;
                          });
                          setAsking({ name, typed: null });
                        }}
                      >
                        Change
                      </button>
                      {mine[name] !== undefined && (
                        <button type="button" className="btn btn-ghost btn-sm" aria-label={`Reset the keys for ${words}`} disabled={!!blocked} onClick={(e) => save(name, undefined, e.nativeEvent)}>
                          Reset
                        </button>
                      )}
                    </span>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {problem && (
        <p className="page-error" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}
