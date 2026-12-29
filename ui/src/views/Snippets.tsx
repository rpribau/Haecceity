// Prompt snippets in the page (ATTACH-STEER-IMAGES.md §8.2; the approved mock ui-mock-3/attach.html): the rows in the
// + menu, the list, and the sheet that makes or changes one. Everything goes through the engine's `/snippet … --json`,
// which judges and writes; a snippet's words may be the agent's, so they are drawn as text, through `visible`.
import "./snippets.css";
import { useEffect, useRef, useState } from "react";
import { closeSheet, Frame, openSheet, Refusal } from "../dialogs/ChatSheets";
import { trustedOk } from "../dialogs/gesture";
import { parseSlash } from "../commands";
import { chatCommand } from "../pages/knowledge/chats";
import { attach, fillEditor, note, openPop, type Compose } from "../state/attach";
import { refusalText } from "../state/dialogs";
import { toast } from "../state/app";
import { createStore, useStore } from "../state/store";
import { visible } from "../text/visible";

/** A row of `/snippet --json` (§12.4). */
export interface SnippetRow {
  name: string;
  description: string;
  made_by: "person" | "model";
  /** The command that wins over it. */
  hidden_by?: string;
}

/** `list`: null until the engine has answered once. */
export const snippets = createStore<{ list: SnippetRow[] | null }>({ list: null });

const SHOWN = 5;
const NAME = /^[a-z0-9][a-z0-9-]{0,31}$/;
const MAX_TEXT = 8192; // hae-config/src/snippets.rs MAX_TEXT
const HOLE = /\$(?:ARGUMENTS|[1-9])/;

const SAY = {
  chosen: "Its text is in the message: change it, then send.",
  badName: "Small letters, digits and -, up to 32.",
  noText: "Write the prompt first.",
  none: "No snippets yet. Save a prompt you send often and it is one word away: /its-name.",
  hidden: (by: string) => `hidden: /${by} is also a command, and the command wins`,
} as const;

/** The list as the engine has it now. A failed question keeps what is shown. */
const load = () =>
  chatCommand("snippet", "--json").then((r) => {
    const list = (r.data as { snippets?: unknown } | null)?.snippets;
    snippets.setState({ list: Array.isArray(list) ? (list as SnippetRow[]) : [] });
  });

const read = (name: string) => chatCommand("snippet", `show ${name} --json`).then((r) => r.data as unknown as { name: string; description: string; text: string });

/** What choosing `/name` puts in the editor (D12): its text after what is already written, each `$ARGUMENTS` left empty
 * with the caret in the first. A text that is itself a command line would be run by Enter, so there `/name` stands. */
export function filled(name: string, text: string, draft: string): Compose {
  if (!draft.trim() && parseSlash(text)) return { text: `/${name} ` };
  const before = draft.trim() ? `${draft.trimEnd()}\n\n` : "";
  const hole = text.search(HOLE);
  const body = text.replace(new RegExp(HOLE, "g"), "");
  return { text: before + body, caret: before.length + (hole < 0 ? body.length : hole), note: SAY.chosen };
}

/** The + menu's second group. */
export function Snippets() {
  const list = useStore(snippets, (s) => s.list);
  const asked = useRef(false);
  useEffect(() => void load().catch(() => {}), []);
  const usable = (list ?? []).filter((s) => !s.hidden_by);
  const choose = async (name: string) => {
    if (asked.current) return;
    asked.current = true;
    const opened = attach.getState().opened;
    const answer = await read(name).catch((e: unknown) => refusalText(e));
    asked.current = false;
    // Closed meanwhile, or another chat: the editor is not this menu's any more.
    if (attach.getState().opened !== opened || attach.getState().pop?.kind !== "menu") return;
    openPop(null);
    if (typeof answer === "string") note({ text: visible(answer) });
    else fillEditor(filled(name, answer.text, document.querySelector<HTMLTextAreaElement>(".composer textarea")?.value ?? ""));
  };
  const sheet = (open: () => void) => () => {
    openPop(null);
    open();
  };
  return (
    <>
      <div className="menu-label" role="presentation">
        Prompt snippets
      </div>
      {usable.slice(0, SHOWN).map((s) => (
        <button key={s.name} type="button" role="menuitem" className="att-item" title={visible(s.description)} onClick={() => void choose(s.name)}>
          <code>/{visible(s.name)}</code>
          <span>{visible(s.description)}</span>
        </button>
      ))}
      <button type="button" role="menuitem" className="att-item" onClick={sheet(() => openSheet({ kind: "snippet" }))}>
        <b>New snippet…</b>
        <span>{list && !usable.length ? "a prompt you send often, one word away" : ""}</span>
      </button>
      {!!list?.length && (
        <button type="button" role="menuitem" className="att-item" onClick={sheet(() => openSheet({ kind: "snippets" }))}>
          <b>All snippets…</b>
          <span>change or delete them</span>
        </button>
      )}
    </>
  );
}

/** The person goes back to writing when a sheet closes. */
const useBackToEditor = () => useEffect(() => () => document.querySelector<HTMLElement>(".composer textarea")?.focus(), []);

export function SnippetList() {
  const list = useStore(snippets, (s) => s.list);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const box = useRef<HTMLUListElement>(null);
  useBackToEditor();
  useEffect(() => void load().catch((e) => setError(refusalText(e))), []);
  const remove = async (e: Event, name: string) => {
    if (!trustedOk(e) || busy) return;
    setBusy(true);
    setError(null);
    try {
      await chatCommand("snippet", `delete ${name} --json`);
      await load();
    } catch (x) {
      setError(refusalText(x));
    }
    setBusy(false);
    setDeleting(null);
    document.getElementById("ch-dlg-h")?.focus(); // the row that had the focus is gone
  };
  const keep = (name: string) => {
    setDeleting(null);
    requestAnimationFrame(() => box.current?.querySelector<HTMLElement>(`[data-delete="${name}"]`)?.focus());
  };
  return (
    <Frame
      title="Prompt snippets"
      actions={
        <>
          <button type="button" className="btn btn-primary" onClick={() => openSheet({ kind: "snippet", list: true })}>
            New snippet
          </button>
          <button type="button" className="btn btn-ghost" onClick={() => closeSheet()}>
            Close
          </button>
        </>
      }
    >
      {list?.length === 0 && <p className="ch-plain">{SAY.none}</p>}
      {!!list?.length && (
        <ul ref={box} className="att-snips">
          {list.map((s) => (
            <li key={s.name} className="att-snip">
              <div className={s.hidden_by ? "att-old" : undefined}>
                <span className="att-snip-name">/{visible(s.name)}</span>
                <p>{visible(s.description)}</p>
                <p className="att-by">{[s.made_by === "model" ? "made by the agent" : "made by you", s.hidden_by && SAY.hidden(visible(s.hidden_by))].filter(Boolean).join(" · ")}</p>
              </div>
              <div className="att-snip-acts">
                {/* Keyed: each is a new element, so the one that deletes takes the focus as it comes. */}
                {deleting === s.name ? (
                  <>
                    <button key="yes" type="button" autoFocus className="btn btn-danger btn-sm" aria-busy={busy || undefined} onClick={(e) => void remove(e.nativeEvent, s.name)}>
                      Delete /{visible(s.name)}
                    </button>
                    <button key="no" type="button" className="btn btn-ghost btn-sm" onClick={() => keep(s.name)}>
                      Keep it
                    </button>
                  </>
                ) : (
                  <>
                    <button key="edit" type="button" className="btn btn-ghost btn-sm" aria-label={`Edit /${visible(s.name)}`} onClick={() => openSheet({ kind: "snippet", name: s.name, list: true })}>
                      Edit
                    </button>
                    <button key="delete" type="button" className="btn btn-ghost btn-sm" data-delete={s.name} aria-label={`Delete /${visible(s.name)}`} onClick={() => setDeleting(s.name)}>
                      Delete
                    </button>
                  </>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      <Refusal text={error} />
    </Frame>
  );
}

type Field = "name" | "description" | "text";
/** `exists`: another snippet has the name, and the person may replace it. */
interface Bad {
  field: Field;
  text: string;
  exists?: boolean;
}

/** The field an engine's refusal is about, by its fixed words (hae-core/src/snippets.rs `checked`). */
const fieldOf = (why: string): Field => (/^\/|snippet's name|\.md is there/.test(why) ? "name" : /the description/.test(why) ? "description" : "text");

/** `name`: the snippet to change; `text`: what a new one starts with; `list`: the list is where it came from. */
export function SnippetSheet({ s }: { s: { name?: string; text?: string; list?: boolean } }) {
  const [v, setV] = useState<Record<Field, string> | null>(s.name ? null : { name: "", description: "", text: s.text ?? "" });
  const [bad, setBad] = useState<Bad | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useBackToEditor();
  useEffect(() => {
    if (s.name) read(s.name).then(({ name, description, text }) => setV({ name, description, text }), (e) => setError(refusalText(e)));
  }, [s.name]);
  useEffect(() => bad?.field && document.getElementById(`snip-${bad.field}`)?.focus(), [bad]);
  const done = () => (s.list ? openSheet({ kind: "snippets" }) : closeSheet());
  const save = async (e: Event, replace = false) => {
    if (!trustedOk(e) || !v || busy) return;
    const name = v.name.trim().replace(/^\//, "");
    // Without a name the command would take the text's first word for it; without a text, the last message sent.
    if (!NAME.test(name)) return setBad({ field: "name", text: SAY.badName });
    if (!v.text.trim()) return setBad({ field: "text", text: SAY.noText });
    const bytes = new TextEncoder().encode(v.text.trim()).length;
    if (bytes > MAX_TEXT) return setBad({ field: "text", text: `Not saved: the text is ${bytes} bytes, and a snippet holds at most ${MAX_TEXT}.` });
    setBusy(true);
    setBad(null);
    setError(null);
    try {
      const over = replace || name === s.name ? "--replace " : "";
      const answer = (await chatCommand("snippet", `save ${name} --json ${over}--description ${JSON.stringify(v.description)} -- ${v.text}`)).data as { refused?: string; exists?: boolean } | null;
      if (answer?.refused) {
        setBusy(false);
        return setBad(answer.exists ? { field: "name", text: `You already have /${name}.`, exists: true } : { field: fieldOf(answer.refused), text: answer.refused });
      }
      toast(`Saved as /${name}.`);
      // A new name: the one before goes, and only now that the new one is kept.
      if (s.name && s.name !== name) await chatCommand("snippet", `delete ${s.name} --json`).catch((x: unknown) => toast(refusalText(x), "error"));
      done();
    } catch (x) {
      setBusy(false);
      setError(refusalText(x));
    }
  };
  const field = (key: Field) => ({
    id: `snip-${key}`,
    value: v![key],
    "aria-invalid": bad?.field === key || undefined,
    "aria-describedby": bad?.field === key ? "snip-bad" : key === "description" ? undefined : `snip-${key}-help`,
    onChange: (e: { target: { value: string } }) => {
      setV({ ...v!, [key]: e.target.value });
      if (bad?.field === key) setBad(null);
    },
  });
  const why = (key: Field) =>
    bad?.field === key ? (
      <p className="att-bad" id="snip-bad" role="alert">
        {visible(bad.text)}{" "}
        {bad.exists && (
          <button type="button" className="link" onClick={(e) => void save(e.nativeEvent, true)}>
            Replace it
          </button>
        )}
      </p>
    ) : null;
  return (
    <Frame
      title={s.name ? `Edit /${visible(s.name)}` : "New snippet"}
      actions={
        <>
          <button type="button" className="btn btn-primary" disabled={!v} aria-busy={busy || undefined} onClick={(e) => void save(e.nativeEvent)}>
            Save snippet
          </button>
          <button type="button" className="btn btn-ghost" onClick={done}>
            Cancel
          </button>
        </>
      }
    >
      {v && (
        <div className="att-form">
          <label htmlFor="snip-name">Name</label>
          <div className="att-slash-field">
            <code aria-hidden="true">/</code>
            <input className="field" maxLength={32} spellCheck={false} autoComplete="off" autoCapitalize="none" {...field("name")} />
          </div>
          {why("name") ?? (
            <p className="fine" id="snip-name-help">
              {SAY.badName}
            </p>
          )}
          <label htmlFor="snip-description">Description</label>
          <input className="field" maxLength={120} placeholder="what it does, in one line" autoComplete="off" {...field("description")} />
          {why("description")}
          <label htmlFor="snip-text">Text</label>
          <textarea className="field ch-area" {...field("text")} />
          {why("text")}
          <p className="fine" id="snip-text-help">
            $ARGUMENTS stands for what you type after the name.
          </p>
        </div>
      )}
      <Refusal text={error} />
    </Frame>
  );
}
