// Settings › Models (SETTINGS-UI.md §9.1, the approved mock docs/design/ui-mock-3/settings/ `modelSheet`): the model
// for new chats opens the model sheet: left, the providers that are ready, then the ones with no key yet; right, for
// the chosen provider, the models Haecceity measured, then the ones the provider itself lists, asked when the sheet
// shows it (`setup/models`), a search, and "Use a model that is not listed", which takes any well-formed id (ST-A).
// Thinking for new chats writes the two keys of one level together (models/thinking.ts). Every write is `change` of
// save.ts on the person's own click; every name and id a provider sent is shown through `visible`.
import "./models.css";
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import type { JsonValue, ModelChoice, SettingRow, SetupModelsResult, SetupProvider } from "../../../gen";
import { Icon } from "../../../icons/Icon";
import { app } from "../../../state/app";
import { findModel, isFavorite, modelName, providerName, toggleFavorite } from "../../../state/models";
import { useStore } from "../../../state/store";
import { controller } from "../../../start";
import { visible } from "../../../text/visible";
import { setupModels, setupStatus } from "../../../wire/client";
import { openSetup } from "../../setup/Setup";
import { hostOf, refOf } from "../../setup/model";
import { hostRow, hostRowOf, settingsData } from "../data";
import { wordsFor } from "../Row";
import { change, notes, undo } from "../save";
import type { RowControlProps } from "../sections";
import { changesFor, LEVEL_WORDS, levelOf, levelsOf, rowAt, thinkingPath, type Level } from "./thinking";
import { matching, measuredOf, modelForNewChats, offeredOf, providerGroups, typedProblem, windowWords, type SheetModel } from "./sheet";

const NOT_MEASURED = "Haecceity has not measured this model: it uses general settings for it.";
/** At most this many of a provider's own list are drawn; the search finds the rest. */
const CAP = 60;

/** The provider a model reference belongs to: its row's, else its first segment when that is a provider. */
function providerOf(models: ModelChoice[], ref: string, ids: string[]): string {
  const m = findModel(models, ref);
  if (m) return m.provider;
  const first = ref.slice(0, ref.indexOf("/"));
  return ids.includes(first) ? first : "nvidia";
}

type List = { state: "loading" } | { state: "done"; result: SetupModelsResult } | { state: "failed" };

/** The sheet (a modal `<dialog>`: the rest of the page is inert, Escape closes it, focus goes back to the button). */
export function ModelSheet({ host, onClose, onPick }: { host?: SettingRow; onClose: () => void; /** Choosing a model to tune, not the model for new chats: nothing is written. */ onPick?: (ref: string) => void }) {
  const models = useStore(app, (s) => s.models);
  const favorites = useStore(app, (s) => s.favorites);
  const dialog = useRef<HTMLDialogElement>(null);
  const [providers, setProviders] = useState<SetupProvider[] | null>(null);
  const [failed, setFailed] = useState(false);
  const [chosen, setChosen] = useState<string | null>(null);
  const [lists, setLists] = useState<Record<string, List>>({});
  const [query, setQuery] = useState("");
  const [typed, setTyped] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const current = onPick ? "" : modelForNewChats(host);
  const title = onPick ? "Choose a model to change" : "Model for new chats";
  const ids = (providers ?? []).map((p) => p.id);

  useEffect(() => {
    const d = dialog.current;
    const opener = document.activeElement as HTMLElement | null;
    if (d && !d.open) {
      if (d.showModal) d.showModal();
      else d.setAttribute("open", "");
    }
    return () => {
      d?.close?.();
      opener?.focus?.();
    };
  }, []);
  useEffect(() => {
    if (!controller) return setFailed(true);
    setupStatus(controller).then(
      (s) => {
        setProviders(s.providers);
        const { ready } = providerGroups(s.providers);
        const own = providerOf(models, current || modelForNewChats(host), s.providers.map((p) => p.id));
        setChosen(s.providers.some((p) => p.id === own) ? own : (ready[0]?.id ?? s.providers[0]?.id ?? null));
      },
      () => setFailed(true),
    );
  }, []);
  const p = providers?.find((x) => x.id === chosen);
  const ready = !!p && providerGroups([p]).ready.length > 0;
  const ask = (id: string) => {
    if (!controller) return;
    setLists((l) => ({ ...l, [id]: { state: "loading" } }));
    setupModels(controller, { provider: id }).then(
      (result) => setLists((l) => ({ ...l, [id]: result.error ? { state: "failed" } : { state: "done", result } })),
      () => setLists((l) => ({ ...l, [id]: { state: "failed" } })),
    );
  };
  useEffect(() => {
    if (p && ready && !lists[p.id]) ask(p.id);
  }, [p?.id, ready]);

  const pick = async (m: SheetModel, e: MouseEvent) => {
    setProblem(null);
    if (onPick) return onClose(), onPick(m.ref);
    const r = await change([{ row: host!, value: m.ref }], e.nativeEvent, { from: "models", ...wordsFor({ models, agents: app.getState().agents }) });
    if (r === "refused") return setProblem(notes.getState()[host!.key]?.text ?? "Nothing was saved.");
    if (r === "saved" && !m.measured) notes.setState((n) => (n[host!.key] ? { ...n, [host!.key]: { ...n[host!.key]!, text: `${n[host!.key]!.text} ${NOT_MEASURED}` } } : n));
    onClose();
  };
  const useTyped = (e: MouseEvent) => {
    const why = typedProblem(typed);
    if (why || !p) return setProblem(why);
    void pick({ ref: refOf(p.id, typed.trim(), ids), name: typed.trim(), measured: false }, e);
  };
  const star = (m: SheetModel, e: MouseEvent) => {
    const choice: ModelChoice = m.choice ?? { id: m.ref, provider: p?.id ?? "", context_window: 0, reasoning: false, verified_budgets: [] };
    void toggleFavorite(choice, e.nativeEvent);
  };

  const list = p ? lists[p.id] : undefined;
  const measured = p ? matching(measuredOf(models, p.id), query) : [];
  const offered = p ? matching(offeredOf(models, p.id, list?.state === "done" ? list.result : null, ids), query) : [];
  const name = p ? visible(p.label) : "";
  const where = p ? visible(hostOf(p)) : "";

  const row = (m: SheetModel, off: boolean) => {
    const starred = m.choice ? isFavorite(favorites, m.choice) : favorites.includes(m.ref);
    const meta = [m.choice ? windowWords(m.choice.context_window) : "", m.choice ? (m.choice.reasoning ? "thinks" : "does not think") : "", m.measured ? "" : "not measured"].filter(Boolean).join(" · ");
    return (
      <li key={m.ref} className="st-mrow">
        <button type="button" className="st-mpick" aria-pressed={m.ref === current} disabled={off} title={off ? `Add a key for ${name} first` : undefined} onClick={(e) => void pick(m, e)}>
          <span className="st-tick" aria-hidden="true">
            {m.ref === current && <Icon name="check" className="icon-sm" />}
          </span>
          <span className="st-mname">{visible(m.name)}</span>
          <span className="st-mmeta">{meta}</span>
          <code className="st-mid">{visible(m.ref)}</code>
        </button>
        <button type="button" className="icon-btn icon-btn-sm st-star" aria-pressed={starred} aria-label={`${starred ? "Remove" : "Add"} ${visible(m.name)} ${starred ? "from" : "to"} favourites`} title="Favourite" disabled={off} onClick={(e) => star(m, e)}>
          {starred ? "★" : "☆"}
        </button>
      </li>
    );
  };
  const provider = (x: SetupProvider) => (
    <button key={x.id} type="button" className="st-prov" aria-current={x.id === chosen ? "true" : undefined} onClick={() => (setChosen(x.id), setQuery(""), setProblem(null))}>
      <b>{visible(x.label)}</b>
      <span className={x.key === "not_set" ? "st attn" : "st-q"}>{x.cli != null ? "Claude Code on this computer" : x.key === "not_set" ? "No key yet" : x.key === "not_needed" ? "Needs no key" : visible(hostOf(x))}</span>
    </button>
  );
  const groups = providers ? providerGroups(providers) : null;
  const shownOffered = query ? offered : offered.slice(0, CAP);
  return (
    <dialog
      ref={dialog}
      className="st-sheet"
      aria-labelledby="st-sheet-h"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onKeyDown={(e) => {
        // Escape closes the sheet only, not Settings behind it (the place closes on an Escape nobody took).
        if (e.key !== "Escape") return;
        e.preventDefault();
        onClose();
      }}
    >
      <header className="st-sheet-head">
        <h2 id="st-sheet-h">{title}</h2>
        <button type="button" className="icon-btn icon-btn-sm" aria-label="Close" title="Close" onClick={onClose}>
          <Icon name="x" className="icon-sm" />
        </button>
      </header>
      {!groups ? (
        <p className="st-sheet-wait" role="status">
          {failed ? "The providers could not be read. Close this and try again." : "Reading the providers…"}
        </p>
      ) : (
        <div className="st-sheet-body">
          <div className="st-sheet-left" role="group" aria-label="Providers">
            <div className="menu-label">Ready</div>
            {groups.ready.map(provider)}
            {groups.noKey.length > 0 && <div className="menu-label">No key yet</div>}
            {groups.noKey.map(provider)}
          </div>
          {p && (
            <div className="st-sheet-right" role="region" aria-label={`Models of ${name}`}>
              {!ready && (
                <div className="st-nokey">
                  <p>
                    <b>{name} has no key yet. </b>
                    Its models can be used once you add one. The key is kept on this computer and sent only to {where}.
                  </p>
                  <button type="button" className="btn btn-primary btn-sm" onClick={() => (onClose(), openSetup(p.id))}>
                    Add a key
                  </button>
                </div>
              )}
              {ready && <input type="search" className="field st-msearch" placeholder={`Find a model of ${name}`} aria-label="Find a model" autoFocus value={query} onChange={(e) => setQuery(e.target.value)} />}
              {problem && (
                <p className="swarn" role="alert">
                  {visible(problem)}
                </p>
              )}
              {(measured.length > 0 || !query) && (
                <>
                  <div className="menu-label">Measured with Haecceity</div>
                  {measured.length ? <ul className="st-mlist">{measured.map((m) => row(m, !ready))}</ul> : <p className="st-none">Haecceity has measured no model of {name}.</p>}
                </>
              )}
              {ready && (
                <>
                  <div className="menu-label">Also offered by {name}</div>
                  {!list || list.state === "loading" ? (
                    <div className="st-loading" aria-busy="true">
                      <p className="working">
                        <Icon name="loader-circle" className="spin" /> Asking {where} for its list…
                      </p>
                    </div>
                  ) : list.state === "failed" ? (
                    <p className="st-failed">
                      {name} did not answer, so its own list is not here. The measured models above still work.{" "}
                      <button type="button" className="btn btn-secondary btn-sm" onClick={() => ask(p.id)}>
                        Ask again
                      </button>
                    </p>
                  ) : (
                    <>
                      <p className="st-q">Asked {where} for its list just now.</p>
                      {shownOffered.length ? <ul className="st-mlist">{shownOffered.map((m) => row(m, false))}</ul> : <p className="st-none">{query ? `No model of ${name} matches “${visible(query)}”.` : `${name} offers no other model.`}</p>}
                      {shownOffered.length < offered.length && <p className="st-q">{`${offered.length - shownOffered.length} more: type a few letters of a name to find one.`}</p>}
                    </>
                  )}
                  <details className="st-unlisted">
                    <summary>Use a model that is not listed</summary>
                    <p className="fine2">Type its id as the provider writes it. {NOT_MEASURED.replace("this model", "it")}</p>
                    <span className="st-add">
                      <input className="field mono st-text" placeholder="the model's id" spellCheck={false} autoComplete="off" aria-label="The id of a model that is not listed" value={typed} onChange={(e) => setTyped(e.target.value)} />
                      <button type="button" className="btn btn-secondary btn-sm" onClick={useTyped}>
                        Use it
                      </button>
                    </span>
                  </details>
                </>
              )}
            </div>
          )}
        </div>
      )}
    </dialog>
  );
}

/** "Model for new chats": a button with the model's name and its provider; it opens the sheet. */
export function ModelForNewChats({ host, env, blocked }: RowControlProps) {
  const [open, setOpen] = useState(false);
  const ref = modelForNewChats(host);
  if (!host) return <span className="sval">{visible(ref)}</span>;
  const m = findModel(env.models, ref);
  const first = ref.slice(0, ref.indexOf("/"));
  return (
    <>
      <button type="button" className="btn btn-secondary st-modelbtn" disabled={!!blocked} title={blocked ?? undefined} aria-haspopup="dialog" onClick={() => setOpen(true)}>
        <span>{m ? modelName(m) : visible(ref.slice(ref.lastIndexOf("/") + 1) || ref)}</span>
        <span className="st-q">{providerName(m?.provider ?? first ?? "")}</span>
      </button>
      {open && <ModelSheet host={host} onClose={() => setOpen(false)} />}
    </>
  );
}

/** Arrow keys move along the radio group; Enter, Space or a click chooses (WAI-ARIA radio pattern). */
function arrows(e: KeyboardEvent<HTMLButtonElement>) {
  const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
  if (!step) return;
  e.preventDefault();
  const all = [...(e.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>("[role=radio]") ?? [])];
  all[(all.indexOf(e.currentTarget) + step + all.length) % all.length]?.focus();
}

/** "Thinking for new chats": Automatic, then the levels of the model for new chats. */
export function ThinkingForNewChats(props: RowControlProps) {
  const model = hostRowOf(useStore(settingsData, (s) => s), "model");
  return model ? <Thinking {...props} model={modelForNewChats(model)} /> : <span className="sval">Automatic</span>;
}

/** The levels of one model (`models.<it>.enable_thinking` and `.reasoning_budget`); the model's sheet draws it too. */
export function Thinking({ row, env, blocked, section, model: ref }: RowControlProps & { model: string }) {
  const data = useStore(settingsData, (s) => s);
  const m = findModel(env.models, ref);
  const offered = levelsOf(m);
  if (!offered.length) return <span className="sval">This model does not think.</span>;
  const rows = data.host?.rows;
  const enable = rowAt(rows, thinkingPath(ref, "enable_thinking"), { kind: "bool" });
  const budget = rowAt(rows, thinkingPath(ref, "reasoning_budget"), hostRow(data, thinkingPath(ref, "reasoning_budget"))?.kind ?? { kind: "int", min: 0, max: 1_000_000, unit: "tokens" });
  const now = levelOf(enable.value, budget.value);
  const current = offered.includes(now) ? now : "auto";
  const set = (level: Level, e: MouseEvent) => {
    const list = changesFor(level, enable, budget);
    if (!list.length) return;
    notes.setState((n) => {
      const { [enable.key]: _a, [budget.key]: _b, ...rest } = n;
      return rest;
    });
    void change(list as { row: SettingRow; value?: JsonValue }[], e.nativeEvent, { from: section, ...wordsFor(env) });
  };
  return (
    <div className="st-stack">
      <div className="seg st-seg" role="radiogroup" aria-label={row.label}>
        {offered.map((l) => (
          <button key={l} type="button" role="radio" aria-checked={l === current} tabIndex={l === current ? 0 : -1} disabled={!!blocked} title={blocked ?? undefined} onKeyDown={arrows} onClick={(e) => l !== current && set(l, e)}>
            {LEVEL_WORDS[l]}
          </button>
        ))}
      </div>
      <ThinkingNote keys={[enable.key, budget.key]} env={env} />
    </div>
  );
}

/** The note a thinking change leaves (saved with Undo, or why not), as every row's note. */
function ThinkingNote({ keys, env }: { keys: string[]; env: RowControlProps["env"] }) {
  const all = useStore(notes, (n) => n);
  const note = keys.map((k) => all[k]).find(Boolean);
  if (!note) return null;
  return (
    <p className={note.kind === "saved" ? "save-note" : "save-note swarn"} role="status">
      {note.text}
      {note.entry !== undefined && (
        <button type="button" className="btn btn-ghost btn-sm" onClick={(e) => void undo(note.entry!, e.nativeEvent, { from: "models", ...wordsFor(env) })}>
          Undo
        </button>
      )}
    </p>
  );
}
