// Add a server (SETTINGS-UI.md §9.4, the approved mock's screen 11, ST6m): three ways (from the registry, at an
// address, a program on this computer), then a short form. Next sends the whole entry as one change; the host answers
// with its own confirmation (both are confirmed changes: a server receives what the agent asks of its tools, and a
// program runs as you), which Settings shows in place of this sheet. Nothing is written before that confirm, and the
// host writes it to the server list. A token or a sign-in is not typed here: a server's secret is a later step (ST7a).
import { useEffect, useRef, useState } from "react";
import "./tools.css";
import type { JsonValue } from "../../../gen";
import { catalogView } from "../../../state/catalog";
import { useStore } from "../../../state/store";
import { controller } from "../../../start";
import { visible } from "../../../text/visible";
import { loadSettings, settingsData } from "../data";
import { wordsFor, type ControlEnv } from "../Row";
import { change, notes } from "../save";
import { entryRow, hostServers, NAME, openServers, serverView, type Draft } from "./servers";

const Back = ({ to, label }: { to: () => void; label: string }) => (
  <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={to}>
    ‹ {label}
  </button>
);

/** The sheet's heading takes the focus when it opens (the section's body was replaced under the person). */
function Heading({ text }: { text: string }) {
  const h = useRef<HTMLHeadingElement>(null);
  useEffect(() => h.current?.focus({ preventScroll: true }), [text]);
  return (
    <h2 id="set-h" ref={h} tabIndex={-1}>
      {text}
    </h2>
  );
}

function Ways() {
  const ways = [
    ["registry", "From the registry", "Search the public list of servers. Most people start here."],
    ["address", "At an address", "A server someone gave you an address for."],
    ["program", "A program on this computer", "For a server that is a program you installed."],
  ] as const;
  const go = (k: (typeof ways)[number][0]) => {
    if (k === "registry") {
      openServers(null);
      catalogView.setState((s) => ({ ...s, screen: "search" }));
    } else openServers(k);
  };
  return (
    <>
      <Back to={() => openServers(null)} label="Connections" />
      <Heading text="Add a server" />
      <p className="lede">A server gives the agent more tools: your documents, your issues, a database.</p>
      <div className="st-ways3">
        {ways.map(([k, t, d]) => (
          <button key={k} type="button" className="st-way" onClick={() => go(k)}>
            <b>{t}</b>
            <span>{d}</span>
          </button>
        ))}
      </div>
    </>
  );
}

/** The checks the page can make before it asks; the host checks everything again. */
function nameProblem(name: string, taken: string[]): string | null {
  if (!name) return "Give it a name.";
  if (!NAME.test(name)) return "A name of letters, digits, - and _ only.";
  if (taken.some((t) => t.toLowerCase() === name.toLowerCase())) return `Another server is called ${name}. Choose another name.`;
  return null;
}

function addressProblem(url: string): string | null {
  if (!url) return "Type its address.";
  try {
    const u = new URL(url);
    if (u.protocol !== "https:" && u.protocol !== "http:") return "An address starts with https://.";
  } catch {
    return "An address starts with https://.";
  }
  return null;
}

function Field({ label, hint, value, set, mono, placeholder, id, error }: { label: string; hint?: string; value: string; set: (v: string) => void; mono?: boolean; placeholder?: string; id: string; error?: string | null }) {
  return (
    <div className="st-field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className={`field st-text${mono ? " mono" : ""}`}
        value={value}
        placeholder={placeholder}
        spellCheck={false}
        autoComplete="off"
        aria-invalid={error ? true : undefined}
        aria-describedby={hint ? `${id}-hint` : undefined}
        onChange={(e) => set(e.target.value)}
      />
      {hint && (
        <span className="fine2" id={`${id}-hint`}>
          {hint}
        </span>
      )}
    </div>
  );
}

/** At an address, or a program: the form, then the host's confirmation. */
function Form({ how, env }: { how: "address" | "program"; env: ControlEnv }) {
  const data = useStore(settingsData, (s) => s);
  // Typed here at once; kept in the store too, so the form is as typed after the host's confirmation is cancelled.
  const kept = serverView.getState().draft;
  const [name, setName] = useState(kept.name);
  const [url, setUrl] = useState(kept.url);
  const [program, setProgram] = useState(kept.program);
  const [args, setArgs] = useState<string[]>(kept.args);
  const [cwd, setCwd] = useState(kept.cwd);
  const [asked, setAsked] = useState<string | null>(kept.asked);
  useEffect(() => {
    const draft: Draft = { name, url, program, args, cwd, asked };
    serverView.setState((s) => ({ ...s, draft }));
  }, [name, url, program, args, cwd, asked]);
  const [problem, setProblem] = useState<string | null>(null);
  const note = useStore(notes, (n) => (asked ? n[`mcp.${asked}`] : undefined));
  // Saved after the host's confirmation: back to the list, which reads the settings again.
  useEffect(() => {
    if (note?.kind !== "saved") return;
    openServers(null);
    if (controller) void loadSettings(controller);
  }, [note]);
  const taken = [...hostServers(data), ...(data.mcp ?? []).map((r) => r.server)];
  // The Next button's own click: a person's click, or the click a browser makes for Enter in a field. Not the form's
  // submit event, which a script's `requestSubmit()` makes as trusted as a person's.
  const next = (gesture: { isTrusted: boolean }) => {
    const n = name.trim();
    const bad = nameProblem(n, taken) ?? (how === "address" ? addressProblem(url.trim()) : program.trim() ? null : "Type the program's name, or where it is.");
    setProblem(bad);
    if (bad) return;
    const entry: { [k: string]: JsonValue } =
      how === "address" ? { type: "remote", url: url.trim() } : { type: "local", command: [program.trim(), ...args.map((a) => a.trim()).filter(Boolean)], ...(cwd.trim() ? { cwd: cwd.trim() } : {}) };
    const key = `mcp.${n}`;
    notes.setState((all) => {
      const { [key]: _, ...rest } = all;
      return rest;
    });
    setAsked(n);
    void change([{ row: entryRow(data, n), value: entry }], gesture, { from: "connections", ...wordsFor(env) });
  };
  const refused = note?.kind === "refused" ? note.text : null;
  return (
    <form onSubmit={(e) => e.preventDefault()} noValidate>
      <Back to={() => openServers("add")} label="Add a server" />
      <Heading text={how === "address" ? "A server at an address" : "A program on this computer"} />
      <Field id="srv-name" label="Name" placeholder={how === "address" ? "for example: docs" : "for example: files"} hint="How it is shown in your chats." value={name} set={setName} error={problem} />
      {how === "address" ? (
        <>
          <Field id="srv-url" label="Address" placeholder="https://" value={url} set={setUrl} mono />
          <p className="fine2">A server that needs a token, or asks you to sign in, cannot be finished from this page yet.</p>
        </>
      ) : (
        <>
          <Field id="srv-program" label="The program" placeholder="for example: npx" hint="The program's name, or where it is." value={program} set={setProgram} mono />
          <fieldset className="st-field st-args">
            <legend>Its arguments, one per field</legend>
            {args.map((a, i) => (
              <span key={i} className="st-add">
                <input className="field mono st-text" value={a} spellCheck={false} autoComplete="off" aria-label={`Argument ${i + 1}`} onChange={(e) => setArgs(args.map((x, j) => (j === i ? e.target.value : x)))} />
                <button type="button" className="btn btn-ghost btn-sm" aria-label={`Remove argument ${i + 1}`} onClick={() => setArgs(args.filter((_, j) => j !== i))}>
                  Remove
                </button>
              </span>
            ))}
            <button type="button" className="btn btn-secondary btn-sm st-self" onClick={() => setArgs([...args, ""])}>
              Add an argument
            </button>
          </fieldset>
          <Field id="srv-cwd" label="The folder it starts in" placeholder="Empty: the folder Haecceity runs in" value={cwd} set={setCwd} mono />
        </>
      )}
      {(problem || refused) && (
        <p className="page-error" role="alert">
          {visible(problem ?? refused ?? "")}
        </p>
      )}
      <div className="detail-actions">
        <button type="button" className="btn btn-ghost" onClick={() => openServers("add")}>
          Back
        </button>
        <span className="grow" />
        <button
          type="submit"
          className="btn btn-primary"
          onClick={(e) => {
            e.preventDefault();
            next(e.nativeEvent);
          }}
        >
          Next
        </button>
      </div>
    </form>
  );
}

/** The sheets of Add a server, by the screen open. */
export function AddServerSheet({ env }: { env: ControlEnv }) {
  const screen = useStore(serverView, (s) => s.screen);
  if (screen === "address" || screen === "program") return <Form key={screen} how={screen} env={env} />;
  return <Ways />;
}
