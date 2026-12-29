// What a server needs to sign in (SETTINGS-UI.md §8.5, §9.4, the approved mock's `secrets`, ST7a): the names of its
// headers (an address) or variables (a program), each Set or Not set. A value is typed once, in a password field React
// never holds, sent in one call and cleared before the answer; nothing here can show one. A name the server does not
// have yet is confirmed by the host first (`[A16]`).
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import "./tools.css";
import type { SettingRow } from "../../../gen";
import { useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { changeSecret, notes } from "../save";

const NO_MANAGER = { "data-1p-ignore": "", "data-lpignore": "true", "data-bwignore": "" };
const HIDDEN_MS = 60_000;

export function Secrets({ row, server, blocked }: { row: SettingRow; server: string; blocked: string | null }) {
  const names = Array.isArray(row.value) ? row.value.filter((n): n is string => typeof n === "string") : [];
  const header = row.path[2] === "headers";
  const word = header ? "header" : "variable";
  const note = useStore(notes, (n) => n[row.key]);
  /** The name whose value is being typed; "" is a new one. */
  const [typing, setTyping] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const value = useRef<HTMLInputElement>(null);
  const first = useRef<HTMLInputElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (typing !== null) (typing ? value : first).current?.focus();
    else opener.current?.focus();
  }, [typing]);
  useEffect(() => {
    let hiddenAt = 0;
    const onVisibility = () => {
      if (document.visibilityState === "hidden") hiddenAt = Date.now();
      else if (hiddenAt && Date.now() - hiddenAt > HIDDEN_MS) setTyping(null);
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, []);
  const open = (n: string, from: HTMLElement) => {
    opener.current = from;
    setName("");
    setProblem(null);
    setTyping(n);
  };
  // The person's own click or key. As the provider key's field (R11): no form, nothing a password manager takes for a
  // sign-in, and gone when the tab was hidden for a minute.
  const save = (e: { preventDefault(): void; nativeEvent: MouseEvent["nativeEvent"] | KeyboardEvent["nativeEvent"] }) => {
    e.preventDefault();
    const field = value.current!;
    const n = typing || name.trim();
    if (!n) return setProblem(`Type the ${word}'s name.`);
    if (!field.value.trim()) return setProblem("Type its value.");
    const secret = field.value;
    field.value = "";
    setTyping(null);
    void changeSecret(row, n, secret, e.nativeEvent, "connections");
  };
  // Enter in a field saves. A held key repeats, and one press must not both open the field and save it.
  const enter = (e: KeyboardEvent) => e.key === "Enter" && !e.repeat && !blocked && save(e);
  return (
    <div className="st-list st-secrets">
      {names.length > 0 && (
        <ul className="st-items" aria-label={`What ${visible(server)} needs`}>
          {names.map((n) => {
            const set = !row.unset?.includes(n);
            return (
              <li key={n} className="st-item">
                <span className="st-item-v mono">{visible(n)}</span>
                <span className={set ? "st ok" : "st attn"}>{set ? "Set" : "Not set"}</span>
                <button type="button" className="btn btn-ghost btn-sm" aria-label={`${set ? "Replace the value of" : "Add its value:"} ${visible(n)}`} disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => open(n, e.currentTarget)}>
                  {set ? "Replace" : "Add its value"}
                </button>
                <button type="button" className="btn btn-ghost btn-sm" aria-label={`Remove ${visible(n)}`} disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => void changeSecret(row, n, undefined, e.nativeEvent, "connections")}>
                  Remove
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {typing !== null ? (
        <div className="st-secret">
          {!typing && (
            <label className="st-field">
              <span>The {word}&apos;s name</span>
              <input ref={first} className="field mono st-text" value={name} spellCheck={false} autoComplete="off" {...NO_MANAGER} onKeyDown={enter} placeholder={header ? "for example: Authorization" : "for example: API_TOKEN"} onChange={(e) => setName(e.target.value)} />
            </label>
          )}
          <label className="st-field">
            <span>{typing ? `The value of ${visible(typing)}` : "Its value"}</span>
            <input ref={value} className="field mono st-text" type="password" autoComplete="off" autoCapitalize="off" autoCorrect="off" spellCheck={false} {...NO_MANAGER} onKeyDown={enter} aria-describedby="st-secret-why" />
          </label>
          <p className="fine2" id="st-secret-why">
            Kept as a secret on this computer and {header ? "sent only to" : "given only to"} this server. It is never shown again, here or anywhere.
          </p>
          {problem && (
            <p className="swarn" role="alert">
              {problem}
            </p>
          )}
          <div className="detail-actions">
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setTyping(null)}>
              Cancel
            </button>
            <button type="button" className="btn btn-primary btn-sm" disabled={!!blocked} onClick={save}>
              Save as a secret
            </button>
          </div>
        </div>
      ) : (
        <button type="button" className="btn btn-secondary btn-sm st-self" disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => open("", e.currentTarget)}>
          Add a {word}
        </button>
      )}
      {note && typing === null && (
        <p className={note.kind === "saved" ? "save-note" : "save-note swarn"} role="status">
          {note.text}
        </p>
      )}
    </div>
  );
}
