// The guided first run in the page (V0.3.1.md §5.1, §5.6; the approved mock docs/design/ui-mock-3/setup.html): the
// terminal's five steps. Choose a provider (ready now first); type or paste its key into a masked field; answer the
// question that names the host before the one check request; choose a model from the provider's own list (measured
// first, any id typed); start the first chat. Opened by itself when `initialize` says `setup_needed`, and from
// Settings › Providers and keys. Skippable (Not now), re-runnable, never in the way of a working environment.
//
// The key (R11, §5.9 "The page itself"): typed into an uncontrolled password field outside any form, with no name and
// the password managers told to stay away. Its value is held in one ref of this component, never in React state, a
// store, `localStorage`, a URL, a toast or the console; it crosses the paired connection once, in `setup/key_set`,
// from a person's own click or key, and is never sent back. It is dropped on a save, when the step is left, when the
// set-up closes and after the tab was hidden for a minute.
import "../pages.css";
import "./setup.css";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import type { SetupModelsResult, SetupProvider, SetupStatusResult } from "../../gen";
import { trustedOk } from "../../dialogs/gesture";
import { Icon } from "../../icons/Icon";
import { CopyButton } from "../../render/Code";
import { app, commandFor } from "../../state/app";
import { openPage, refusalText } from "../../state/dialogs";
import { connection, useStore } from "../../state/store";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import { ErrorCode, RpcError, setupKeySet, setupLocal, setupModels, setupStatus } from "../../wire/client";
import { saveSetting } from "../settings/save";
import {
  builtinList,
  failure,
  filtered,
  grouped,
  hostOf,
  looksLike,
  PHASE_WORDS,
  reading,
  refOf,
  SAVE_ANYWAY,
  stateWords,
  varsOf,
  type ModelList,
  type Row,
} from "./model";

type Note = "saved" | "accepted" | "unproved" | "unchecked" | null;
type Step =
  | { s: "providers" }
  | { s: "look" }
  | { s: "local" }
  | { s: "key"; id: string; error?: string }
  | { s: "question"; id: string; error?: string }
  | { s: "failed"; id: string; result: SetupModelsResult | null }
  | { s: "models"; id: string; list: ModelList; note: Note }
  | { s: "ready"; ref: string };

/** The steps that keep the key field's content (the key, its question, a failed check of it). */
const KEEPS_KEY = new Set(["key", "question", "failed"]);
/** A hidden tab clears the field after this long (§5.6). */
const HIDDEN_MS = 60_000;
/** After a step appears, its main button waits this long: an Enter that ended the key field (or a key held down)
 * never answers the question that follows (the terminal's 300 ms of [P7]). */
const SETTLE_MS = 300;
const n = (v: number) => v.toLocaleString("en-US");

function Err({ children }: { children: ReactNode }) {
  return (
    <p className="page-error" role="alert">
      <Icon name="circle-exclamation-point" />
      <span>{children}</span>
    </p>
  );
}

/** The reading line (FR1): a number only where both parts were counted; a meter only in a counted phase. */
function Line({ r, project }: { r: SetupStatusResult["reading"]; project: string }) {
  const bar = useRef<HTMLSpanElement>(null);
  const counted = r.total > 0;
  useEffect(() => {
    // CSSOM, as the product's meters (no style attribute: the CSP's `style-src 'self'`)
    if (bar.current) bar.current.style.width = `${((r.done / Math.max(1, r.total)) * 100).toFixed(1)}%`;
  }, [r.done, r.total]);
  const word = PHASE_WORDS[r.phase];
  if (!word) return null;
  return (
    <div className="reading" role="status" aria-label={`Reading ${project}`}>
      <span>
        Reading {project} · {word}
      </span>
      {counted ? <span className="reading-n">{`${n(r.done)} of ${n(r.total)}`}</span> : <span />}
      {counted && (
        <span className="reading-meter" aria-hidden="true">
          <span ref={bar} />
        </span>
      )}
    </div>
  );
}

export function Setup() {
  const project = visible(useStore(connection, (s) => s.project?.name) ?? "this project");
  const [status, setStatus] = useState<SetupStatusResult | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [step, setStep] = useState<Step>(() => {
    const id = startAt;
    startAt = null;
    return id ? { s: "key", id } : { s: "providers" };
  });
  const [things, setThings] = useState<number | null>(null);
  // The key: a ref, never state (R11). `count` is all the page draws of it.
  const key = useRef("");
  const field = useRef<HTMLInputElement>(null);
  const [count, setCount] = useState(0);
  const [busy, setBusy] = useState<string | null>(null);
  const shownAt = useRef(0);
  const root = useRef<HTMLDivElement>(null);
  // a pending request whose step was left answers into nothing
  const token = useRef(0);

  const dropKey = useCallback(() => {
    key.current = "";
    if (field.current) field.current.value = "";
    setCount(0);
  }, []);

  const go = useCallback(
    (next: Step) => {
      token.current += 1;
      setBusy(null);
      if (!KEEPS_KEY.has(next.s)) dropKey();
      setStep(next);
    },
    [dropKey],
  );

  const load = useCallback(async () => {
    if (!controller) return;
    try {
      setStatus(await setupStatus(controller));
      setLoadError(null);
    } catch (e) {
      setLoadError(refusalText(e));
    }
  }, []);

  // The rows' states: read on open, when the tab regains focus, and every 2 s while the project is being read.
  useEffect(() => {
    void load();
    const onFocus = () => void load();
    addEventListener("focus", onFocus);
    return () => removeEventListener("focus", onFocus);
  }, [load]);
  const stillReading = reading(status?.reading);
  useEffect(() => {
    if (!stillReading) return;
    const t = setInterval(() => void load(), 2000);
    return () => clearInterval(t);
  }, [stillReading, load]);
  // What the map holds once the reading is done (`/knowledge`, once).
  const done = status?.reading.phase === "done";
  useEffect(() => {
    if (!done || !controller || things !== null) return;
    commandFor(controller, "knowledge")
      .then((reply) => {
        const nodes = (reply.data as { map?: { nodes?: unknown } } | null | undefined)?.map?.nodes;
        if (!reply.is_error && typeof nodes === "number" && nodes > 0) setThings(nodes);
      })
      .catch(() => {});
  }, [done, things]);

  // A tab hidden for more than a minute clears the field (§5.6); a step that holds the key goes back to the field.
  useEffect(() => {
    let hiddenAt = 0;
    const onVisibility = () => {
      if (document.hidden) hiddenAt = Date.now();
      else if (hiddenAt && Date.now() - hiddenAt > HIDDEN_MS && key.current) {
        dropKey();
        setStep((s) => (KEEPS_KEY.has(s.s) && "id" in s ? { s: "key", id: s.id } : s));
      }
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, [dropKey]);
  // Closing the set-up drops the key.
  useEffect(() => () => void (key.current = ""), []);

  // Each step: the focus on its autofocus control, else its heading; its main button waits SETTLE_MS.
  // before paint, so a key pressed at once (Esc, Enter) already lands in the new step
  useLayoutEffect(() => {
    shownAt.current = performance.now();
    const el = root.current;
    (el?.querySelector<HTMLElement>("[data-autofocus]") ?? el?.querySelector<HTMLElement>("h2"))?.focus({ preventScroll: true });
    el?.closest(".place-body")?.scrollTo?.({ top: 0 });
  }, [step, status === null]);

  const provider = (id: string): SetupProvider =>
    status?.providers.find((p) => p.id === id) ?? { id, label: id, key_vars: [], key: "not_needed", local: false, main: false };
  const settled = () => performance.now() - shownAt.current >= SETTLE_MS;
  const back = (to: Step) => (
    <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={() => go(to)}>
      ‹ Back
    </button>
  );
  const foot = status && <div className="setup-foot">{<Line r={status.reading} project={project} />}</div>;
  const onKeyDown = (e: KeyboardEvent) => {
    // Esc goes one step back; on the first step it leaves (the place's own Esc: the chat, as Not now).
    if (e.key !== "Escape" || step.s === "providers") return;
    e.preventDefault();
    if (step.s === "question" || step.s === "failed") go(key.current ? { s: "key", id: step.id } : { s: "providers" });
    else if (step.s === "local") go({ s: "look" });
    else go({ s: "providers" });
  };

  /** setup/key_set with the field's key: the one request that carries it. */
  async function sendKey(id: string, check: boolean): Promise<void> {
    if (!controller || !key.current) return;
    const mine = ++token.current;
    setBusy(check ? `Asking ${hostOf(provider(id))}…` : "Saving…");
    try {
      const r = await setupKeySet(controller, { provider: id, key: key.current, check });
      if (mine !== token.current) return;
      if (r.saved) {
        dropKey();
        void load();
        const list: ModelList = r.check && !r.check.error ? { models: r.check.models, measured: r.check.measured ?? 0, from: "provider" } : builtinList(id, appModels(), status?.providers.map((x) => x.id) ?? []);
        go({ s: "models", id, list, note: !check ? "unchecked" : r.check?.key_verified === false ? "unproved" : "saved" });
      } else go({ s: "failed", id, result: r.check ?? null });
    } catch (e) {
      if (mine !== token.current) return;
      setBusy(null);
      const reason = e instanceof RpcError && e.code === ErrorCode.SetupRefused ? (e.data as { reason?: string } | undefined)?.reason : null;
      if (reason === "bad_key") go({ s: "key", id, error: refusalText(e) });
      else setStep({ s: "question", id, error: refusalText(e) });
    }
  }

  /** setup/models: the provider's live list with the key it already has (or `claude auth status`). */
  async function checkReady(id: string): Promise<void> {
    if (!controller) return;
    const mine = ++token.current;
    setBusy(`Asking ${id === "claude-subscription" ? "claude" : hostOf(provider(id))}…`);
    try {
      const r = await setupModels(controller, { provider: id });
      if (mine !== token.current) return;
      if (r.error) go({ s: "failed", id, result: r });
      else go({ s: "models", id, list: { models: r.models, measured: r.measured ?? 0, from: "provider" }, note: r.key_verified === false ? "unproved" : "accepted" });
    } catch (e) {
      if (mine !== token.current) return;
      setBusy(null);
      setStep({ s: "question", id, error: refusalText(e) });
    }
  }

  let body: ReactNode;
  if (!status) {
    body = loadError ? (
      <>
        <h2 tabIndex={-1}>Set up a model</h2>
        <Err>{visible(loadError)}</Err>
      </>
    ) : (
      <p className="working">
        <Icon name="loader-circle" className="spin" />
        <span>Reading what is set up…</span>
      </p>
    );
  } else if (step.s === "providers") body = <Providers status={status} project={project} things={things} go={go} />;
  else if (step.s === "look") {
    const locals = status.providers.filter((p) => p.local);
    const ports = locals.map((p) => `${p.label} (${/:(\d+)/.exec(p.host ?? "")?.[1] ?? "?"})`);
    body = (
      <>
        {back({ s: "providers" })}
        <h2 tabIndex={-1}>Look for a server on this machine?</h2>
        <p className="lede">
          Haecceity asks the usual ports of {ports.join(", ").replace(/, ([^,]*)$/, " and $1")} on localhost for their models: one second each, no
          key, nothing else contacted. A server elsewhere is set in your config.
        </p>
        <div className="setup-actions">
          <button type="button" className="btn btn-ghost" onClick={() => go({ s: "providers" })}>
            Back
          </button>
          <span className="grow" />
          <button type="button" className="btn btn-primary" data-autofocus onClick={(e) => trustedOk(e.nativeEvent) && go({ s: "local" })}>
            Look <kbd>↵</kbd>
          </button>
        </div>
        {foot}
      </>
    );
  } else if (step.s === "local") body = <Local status={status} go={go} />;
  else if (step.s === "key") {
    const p = provider(step.id);
    const sync = () => {
      key.current = field.current?.value.trim() ?? "";
      setCount(key.current.length);
    };
    const next = () => key.current && go({ s: "question", id: p.id });
    body = (
      <>
        {back({ s: "providers" })}
        <h2 tabIndex={-1}>A key for {visible(p.label)}</h2>
        {p.where_key && <p className="lede">{visible(p.where_key)}</p>}
        {step.error && <Err>{visible(step.error)}</Err>}
        <label htmlFor="setup-key" className="setup-label">
          <span>Key</span>
          <span className="reading-n" aria-live="polite">
            {count ? `${n(count)} characters` : "empty"}
          </span>
        </label>
        <input
          id="setup-key"
          ref={(el) => {
            field.current = el;
            // the field is new on each visit: it shows what the ref still holds (a key kept for "back")
            if (el && !el.value && key.current) el.value = key.current;
          }}
          className="field setup-filter setup-key"
          type="password"
          autoComplete="off"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          data-1p-ignore=""
          data-lpignore="true"
          data-bwignore=""
          data-autofocus
          aria-describedby="setup-key-kept"
          onInput={sync}
          onKeyDown={(e) => e.key === "Enter" && next()}
        />
        <p className="fine2" id="setup-key-kept">
          It is not shown. It is kept in <code>{visible(status.key_file ?? "your key file")}</code>, readable by you only
          {p.key_vars.length > 0 && (
            <>
              ; <code>{visible(varsOf(p))}</code>, when set where hae serve runs, wins
            </>
          )}
          .
        </p>
        <div className="setup-actions">
          <span className="grow" />
          <button type="button" className="btn btn-primary" disabled={!count} title={count ? undefined : "Type or paste the key first"} onClick={next}>
            Next <kbd>↵</kbd>
          </button>
        </div>
        {foot}
      </>
    );
  } else if (step.s === "question") {
    const p = provider(step.id);
    const typed = !!key.current;
    const claude = p.cli != null;
    const host = hostOf(p);
    const other = typed ? looksLike(key.current, p.id) : null;
    const words = stateWords(p);
    const check = (e: MouseEvent) => {
      if (!trustedOk(e.nativeEvent) || !settled() || busy) return;
      void (typed ? sendKey(p.id, true) : checkReady(p.id));
    };
    const skip = (e: MouseEvent) => {
      if (!trustedOk(e.nativeEvent) || !settled() || busy) return;
      if (typed) void sendKey(p.id, false);
      else go({ s: "models", id: p.id, list: builtinList(p.id, appModels(), status.providers.map((x) => x.id)), note: null });
    };
    body = (
      <>
        {back(typed ? { s: "key", id: p.id } : { s: "providers" })}
        <h2 tabIndex={-1}>{claude ? "Check the claude program's sign-in?" : `Check this key with ${visible(host)}?`}</h2>
        <p className="lede">{claude ? "This starts claude once, to ask whether it is signed in. No prompt is sent." : "It asks for the model list; no prompt is sent."}</p>
        {p.host_note && !claude && (
          <p className="note">
            <b>{visible(host)}: </b>
            {visible(p.host_note)}.
          </p>
        )}
        {other && (
          <p className="note">
            <b>This looks like a key of {other}, </b>
            not of {visible(p.label)}. Checking it sends it to {visible(host)}.
          </p>
        )}
        {step.error && <Err>{visible(step.error)}</Err>}
        {typed ? (
          <p className="fine2">The key: {n(key.current.length)} characters.</p>
        ) : (
          !claude && (
            <p className="fine2">
              The key: {words.text}
              {words.code && <code>{visible(words.code)}</code>}
              {words.after}.
            </p>
          )
        )}
        <div className="setup-actions">
          <span className="grow" />
          <button type="button" className="btn btn-secondary" disabled={!!busy} onClick={skip}>
            {typed ? "Save without checking" : "Skip the check"}
          </button>
          <button type="button" className="btn btn-primary" data-autofocus aria-busy={!!busy} onClick={check}>
            {busy ? (
              <>
                <Icon name="loader-circle" className="spin" />
                {visible(busy)}
              </>
            ) : (
              <>
                Check <kbd>↵</kbd>
              </>
            )}
          </button>
        </div>
        {foot}
      </>
    );
  } else if (step.s === "failed") {
    const p = provider(step.id);
    const typed = !!key.current;
    if (!step.result) {
      body = (
        <>
          {back({ s: "providers" })}
          <h2 tabIndex={-1}>The Claude plan needs claude</h2>
          <p className="lede">claude was not found on PATH. Install Claude Code, sign in with it, then open the set-up again.</p>
          <div className="setup-actions">
            <button type="button" className="btn btn-secondary" data-autofocus onClick={() => go({ s: "providers" })}>
              Back
            </button>
          </div>
          {foot}
        </>
      );
    } else {
      const { words, said } = failure(step.result);
      const anyway = typed && SAVE_ANYWAY.has(step.result.error_kind ?? "");
      body = (
        <>
          {back(typed ? { s: "key", id: p.id } : { s: "providers" })}
          <h2 tabIndex={-1}>{visible(p.label)} did not answer yes</h2>
          <Err>{visible(words)}</Err>
          {said && (
            <>
              <h3>It said</h3>
              <p className="cat-quote">{visible(said)}</p>
            </>
          )}
          <p className="fine2">{anyway ? "Nothing was saved. Save anyway keeps the key without a check." : "Nothing was saved."}</p>
          <div className="setup-actions">
            {typed && (
              <button
                type="button"
                className="btn btn-ghost"
                onClick={() => {
                  dropKey();
                  go({ s: "key", id: p.id });
                }}
              >
                Type another key
              </button>
            )}
            <span className="grow" />
            {anyway && (
              <button type="button" className="btn btn-secondary" disabled={!!busy} onClick={(e) => trustedOk(e.nativeEvent) && settled() && void sendKey(p.id, false)}>
                Save anyway
              </button>
            )}
            <button type="button" className="btn btn-primary" data-autofocus onClick={() => go({ s: "question", id: p.id })}>
              Try again <kbd>↵</kbd>
            </button>
          </div>
          {foot}
        </>
      );
    }
  } else if (step.s === "models") body = <Models status={status} p={provider(step.id)} list={step.list} note={step.note} back={back({ s: "providers" })} foot={foot} go={go} />;
  else {
    body = (
      <>
        <h2 tabIndex={-1}>Ready</h2>
        <p className="lede">
          New chats use <code>{visible(step.ref)}</code>, saved in {visible(status.config_file || "your config")}.
        </p>
        <div className="setup-actions">
          <span className="grow" />
          <button
            type="button"
            className="btn btn-primary"
            data-autofocus
            onClick={async () => {
              // the chat shows once its new slot is open: a prompt typed at once never goes to the old one
              await controller?.newChat();
              openPage(null);
            }}
          >
            Start the first chat <kbd>↵</kbd>
          </button>
        </div>
      </>
    );
  }
  return (
    // one element per step: a control is never reused across steps (no state or transition carried over)
    <div className="setup" key={`${step.s}:${"id" in step ? step.id : ""}`} ref={root} onKeyDown={onKeyDown}>
      {body}
    </div>
  );
}

/** The picker's built-in list (`models/list`), read when it is needed. */
const appModels = () => app.getState().models;

/** Step 1: the rows of §5.1 in their order, ready now first; the Claude plan last and never the first choice. */
function Providers({ status, project, things, go }: { status: SetupStatusResult; project: string; things: number | null; go: (s: Step) => void }) {
  const { now, rest } = grouped(status.providers);
  const r = status.reading;
  const failing = status.checks.filter((c) => c.level === "fail");
  const row = (x: Row) => {
    if (x.kind === "local") {
      return (
        <li key="local">
          <button type="button" className="setup-row" onClick={() => go({ s: "look" })}>
            <span>
              <b>A local server</b>
            </span>
            <span className="setup-how">Not looked for</span>
            <span className="setup-go">Look ›</span>
          </button>
        </li>
      );
    }
    const p = x.p;
    const ready = now.includes(x);
    const words = stateWords(p);
    const open = () => go(p.cli === "not_found" ? { s: "failed", id: p.id, result: null } : ready ? { s: "question", id: p.id } : { s: "key", id: p.id });
    return (
      <li key={p.id}>
        <button type="button" className={`setup-row${ready ? " ready" : ""}`} onClick={open}>
          <span>
            <b>{visible(p.label)}</b>
            {p.experimental && <span className="setup-main"> · experimental</span>}
            {p.main && ready && p.cli == null && <span className="setup-main"> · in use</span>}
          </span>
          <span className="setup-how">
            {words.text}
            {words.code && <code>{visible(words.code)}</code>}
            {words.after}
          </span>
          <span className="setup-go">{ready ? "Check and choose a model ›" : p.key_vars.length ? "Add a key ›" : "›"}</span>
        </button>
      </li>
    );
  };
  const lede =
    r.phase === "off" ? (
      <>To talk about {project}, Haecceity needs a model.</>
    ) : r.phase === "done" ? (
      <>
        Haecceity has read {project}
        {things !== null && (
          <>
            :{" "}
            <a
              href="#knowledge"
              className="link"
              onClick={(e) => {
                e.preventDefault();
                openPage("knowledge");
              }}
            >
              {n(things)} things
            </a>
          </>
        )}
        . To talk about it, it needs a model.
      </>
    ) : (
      <>It is reading {project} now; that needs no model. To talk about it, Haecceity needs one.</>
    );
  return (
    <>
      <h2 tabIndex={-1}>Choose how to talk to a model</h2>
      <p className="lede">{lede}</p>
      <Line r={r} project={project} />
      {failing.length > 0 && (
        <div className="page-error setup-checks" role="alert">
          <Icon name="circle-exclamation-point" />
          <div>
            <b>{failing.length === 1 ? "1 check failed" : `${failing.length} checks failed`}</b>
            <ul>
              {failing.map((c, i) => (
                <li key={i}>
                  {visible(c.what)}: {visible(c.detail)} {c.fix && <span>{visible(c.fix)}</span>}
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
      {now.length > 0 && (
        <>
          <h3 id="setup-now">Ready now</h3>
          <ul className="setup-list" aria-labelledby="setup-now">
            {now.map(row)}
          </ul>
        </>
      )}
      <ul className={`setup-list${now.length ? " setup-rest" : ""}`} aria-label={now.length ? "Other providers" : "Providers"}>
        {rest.map(row)}
      </ul>
      <p className="fine2">Keys stay out of the project: in the environment of hae serve, or in Haecceity's own key file.</p>
      <div className="setup-actions">
        <button type="button" className="btn btn-ghost" onClick={() => openPage(null)}>
          Not now
        </button>
        <span className="grow" />
      </div>
    </>
  );
}

/** The local servers, asked once on entering (setup/local: the usual ports, one second each). */
function Local({ status, go }: { status: SetupStatusResult; go: (s: Step) => void }) {
  const [found, setFound] = useState<Map<string, string[]> | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    if (controller)
      setupLocal(controller).then(
        (r) => live && setFound(new Map(r.servers.map((s) => [s.provider, s.models]))),
        (e) => live && setError(refusalText(e)),
      );
    return () => void (live = false);
  }, []);
  const locals = status.providers.filter((p) => p.local);
  const any = found && locals.some((p) => found.has(p.id));
  return (
    <>
      <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={() => go({ s: "look" })}>
        ‹ Back
      </button>
      <h2 tabIndex={-1}>This machine</h2>
      {error && <Err>{visible(error)}</Err>}
      <div className="setup-locals" aria-live="polite">
        {locals.map((p) => {
          const models = found?.get(p.id);
          const where = visible(hostOf(p).replace(/^http:\/\//, ""));
          return models ? (
            <button key={p.id} type="button" className="setup-local setup-row" onClick={() => go({ s: "models", id: p.id, list: { models, measured: 0, from: "local" }, note: null })}>
              <b>{visible(p.label)}</b>
              <span className="mono">{where}</span>
              <span className="ok">{`${n(models.length)} models ›`}</span>
            </button>
          ) : (
            <div key={p.id} className="setup-local">
              <span>{visible(p.label)}</span>
              <span className="mono">{where}</span>
              <span className="off">{found || error ? "no answer" : "asking…"}</span>
            </div>
          );
        })}
      </div>
      {found && !any && (
        <p className="panel-note setup-none">
          Nothing answered. Start one of them and look again, or set its address under <code>providers</code> in {visible(status.config_file || "your config")}.
        </p>
      )}
    </>
  );
}

/** Step 4: the provider's own list; the measured group, a rule, the rest; any id may be typed. */
function Models({ status, p, list, note, back, foot, go }: { status: SetupStatusResult; p: SetupProvider; list: ModelList; note: Note; back: ReactNode; foot: ReactNode; go: (s: Step) => void }) {
  const ids = status.providers.map((x) => x.id);
  const [filter, setFilter] = useState("");
  const [chosen, setChosen] = useState<string | null>(() => list.models.map((m) => refOf(p.id, m, ids)).find((r) => r === status.model) ?? null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<{ text: string; line: string } | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const { shown, more, total, typed } = filtered(list, filter);
  const host = visible(hostOf(p));
  const label = visible(p.label);
  const save = async (e: { isTrusted: boolean }) => {
    if (!chosen || saving) return;
    setSaving(true);
    const r = await saveSetting("model", chosen, e, status.config_file || undefined);
    setSaving(false);
    if (r.saved) go({ s: "ready", ref: chosen });
    else setError({ text: r.text, line: `"model": ${JSON.stringify(chosen)}` });
  };
  const radios = () => [...(box.current?.querySelectorAll<HTMLElement>('[role="radio"]') ?? [])];
  const onArrow = (e: KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const all = radios();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const next = all[Math.min(all.length - 1, Math.max(0, at + (e.key === "ArrowDown" ? 1 : -1)))];
    next?.focus();
    next?.click();
  };
  const NOTES: Record<Exclude<Note, null>, ReactNode> = {
    saved: (
      <p className="panel-note">
        {host} accepted the key. It is saved in {visible(status.key_file ?? "your key file")}.
      </p>
    ),
    accepted: <p className="panel-note">{p.cli != null ? "claude is signed in." : `${host} accepted the key.`}</p>,
    unproved: (
      <p className="note">
        <b>Not proved. </b>
        {host} answered, but it gives its model list to anyone, so this does not prove the key. Your first message will.
      </p>
    ),
    unchecked: (
      <p className="note">
        <b>Saved without a check. </b>If {label} refuses it, the first chat says so, with a button back here.
      </p>
    ),
  };
  const focusable = shown.some((m) => refOf(p.id, m.id, ids) === chosen) ? chosen : shown[0] ? refOf(p.id, shown[0].id, ids) : null;
  const radio = (id: string, children: ReactNode, tag: string | null, title?: string) => {
    const ref = refOf(p.id, id, ids);
    return (
      <button
        key={ref}
        type="button"
        role="radio"
        className="setup-model"
        aria-checked={chosen === ref}
        tabIndex={ref === focusable || (typed && ref === refOf(p.id, typed, ids)) ? 0 : -1}
        onClick={() => setChosen(ref)}
        onDoubleClick={(e) => e.nativeEvent.isTrusted && void save(e.nativeEvent)}
      >
        <span className="grow">{children}</span>
        {tag && (
          <span className="setup-tag" title={title}>
            {tag}
          </span>
        )}
      </button>
    );
  };
  const rows: ReactNode[] = [];
  shown.forEach((m, i) => {
    if (!filter.trim() && i === list.measured && list.measured > 0) rows.push(<hr key="rule" className="setup-rule" aria-hidden="true" />);
    rows.push(radio(m.id, visible(m.id), m.measured ? "measured" : null, "Haecceity's built-in tuning was measured on this model"));
  });
  if (more) rows.push(<p key="more" className="empty-line">{`${n(more)} more: type to narrow the list.`}</p>);
  if (typed) rows.push(radio(typed, `Use “${visible(typed)}”`, "not in the list"));
  if (!list.models.length && !typed) rows.push(<p key="none" className="empty-line">No models listed. Type a model id to use it.</p>);
  const countLine = filter.trim()
    ? `${n(total)} of ${n(list.models.length)} models`
    : list.from === "provider"
      ? `${n(list.models.length)} models, listed by ${label} now${list.measured ? "; the measured ones first" : ""}`
      : list.from === "local"
        ? `${n(list.models.length)} models on this machine`
        : `${n(list.models.length)} models Haecceity knows for ${label}`;
  return (
    <>
      {back}
      <h2 tabIndex={-1}>Choose a model · {label}</h2>
      {note && NOTES[note]}
      <p className="lede">
        Any model id is accepted. It is saved as "model" in {visible(status.config_file || "your config")}; /model changes it later.
      </p>
      {error && (
        <>
          <Err>{visible(error.text)} Put this line in the file it points to:</Err>
          <div className="turn-error-cmd">
            <pre>{visible(error.line)}</pre>
            <CopyButton text={error.line} label="Copy the line" />
          </div>
        </>
      )}
      <input
        className="field setup-filter"
        type="search"
        placeholder="Filter, or type a model id"
        spellCheck={false}
        autoComplete="off"
        aria-label="Filter the models, or type a model id"
        data-autofocus
        value={filter}
        onChange={(e) => {
          setFilter(e.target.value);
          const t = e.target.value.trim();
          const hit = list.models.some((m) => m.toLowerCase().includes(t.toLowerCase()));
          if (t && !hit) setChosen(refOf(p.id, t, ids));
        }}
        onKeyDown={(e) => e.key === "Enter" && chosen && void save(e.nativeEvent)}
      />
      <div ref={box} className="setup-models" role="radiogroup" aria-label={`${label}'s models`} onKeyDown={onArrow}>
        {rows}
      </div>
      <p className="fine2" aria-live="polite">
        {countLine}
      </p>
      <div className="setup-actions">
        <span className="grow" />
        <button type="button" className="btn btn-primary" disabled={!chosen || saving} title={chosen ? undefined : "Choose a model first"} onClick={(e) => void save(e.nativeEvent)}>
          {saving ? (
            <>
              <Icon name="loader-circle" className="spin" />
              Saving…
            </>
          ) : (
            <>
              Use for new chats <kbd>↵</kbd>
            </>
          )}
        </button>
      </div>
      {foot}
    </>
  );
}

/** Where the next set-up starts: a provider's key step (Settings › Providers › Replace), else step 1. */
let startAt: string | null = null;

/** Opens the set-up, at `provider`'s key step when given. A person's action only. */
export function openSetup(provider?: string): void {
  startAt = provider ?? null;
  openPage("setup");
}
