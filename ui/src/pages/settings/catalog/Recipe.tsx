// The recipe (MOCKS-031 decisions 4-7): the registry name is the heading; where the requests go is the one important
// thing; the publisher's words stand behind a rule, never where the page speaks; each header's
// value is typed after the add, once, and kept as a secret (ST7a), and the page says, in its own words, that it goes to
// that host with every request (a variable of this computer can stand for it, under its own disclosure); "What will be written" is the host's own entry. The add is at the end, gated as Review's approve
// is (TrustGate: the end on screen, 300 ms still after the last render, a visible focused window, a person's own
// pointer or key). MC3's deviation 1: the entry shown is a `catalog/get` with this remote and these variables, and
// the add sends exactly those; any change of them is a new get, and so a new wait.
import { useEffect, useMemo, useReducer, useRef, useState, type RefObject } from "react";
import type { CatalogGetResult, CatalogInput, CatalogRemote } from "../../../gen";
import { keyArrival, TrustGate } from "../../../dialogs/gesture";
import { Icon } from "../../../icons/Icon";
import { addReason, addressWords, ago, catalogView, localNameFor, localNameProblem, reasonOf, refusalWords, showScreen, unsetVars, VAR_NAME, verifiedOf } from "../../../state/catalog";
import { useStore } from "../../../state/store";
import { controller } from "../../../start";
import { visible, visibleLines } from "../../../text/visible";
import { catalogAdd, catalogGet } from "../../../wire/client";
import { Gated } from "../../Review";
import { loadSettings, settingsData } from "../data";
import { Back, Heading, removeAdded } from "./Catalog";

/** The gate's effects, as Review's detail has them: the end marker seen once, the window's state, a redraw when the
 * wait ends. `key` names the item: a new one starts unseen. */
export function useAddGate(key: string, end: RefObject<HTMLElement | null>, drawn: unknown) {
  const gate = useMemo(() => new TrustGate(), []);
  const [, tick] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    gate.reset();
    tick();
  }, [key, gate]);
  useEffect(() => {
    gate.rendered();
    tick();
  }, [drawn, gate]);
  useEffect(() => {
    const el = end.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const io = new IntersectionObserver((seen) => {
      if (seen.some((s) => s.isIntersecting)) {
        gate.sawEnd();
        tick();
      }
    });
    io.observe(el);
    return () => io.disconnect();
  }, [key, gate, !!end.current]);
  useEffect(() => {
    const update = () => {
      gate.windowState(document.visibilityState === "visible", document.hasFocus());
      tick();
    };
    update();
    const onKey = (e: KeyboardEvent) => keyArrival.key(e);
    window.addEventListener("focus", update);
    window.addEventListener("blur", update);
    document.addEventListener("visibilitychange", update);
    document.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("focus", update);
      window.removeEventListener("blur", update);
      document.removeEventListener("visibilitychange", update);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [gate]);
  const left = gate.waitLeft();
  useEffect(() => {
    if (left <= 0) return;
    const t = setTimeout(tick, left + 10);
    return () => clearTimeout(t);
  }, [left]);
  return gate;
}

/** The variables sent for `remote`: its inputs' named variables, empty ones left out (the host leaves out an optional
 * input without a name and refuses a required one). The same map goes to the preview and to the add. */
const sentVars = (remote: CatalogRemote | undefined, vars: Record<string, string>) =>
  Object.fromEntries((remote?.inputs ?? []).flatMap((i) => (vars[i.key] ? [[i.key, vars[i.key]!]] : [])));

/** What the person still has to do for one input, in words; null when nothing. */
function inputProblem(i: CatalogInput, value: string): string | null {
  if (!value) return i.required ? `Name a variable for ${i.key}` : null;
  if (!VAR_NAME.test(value)) return `${value} is not a variable name`;
  return null;
}

export function Recipe() {
  const open = useStore(catalogView, (s) => s.open)!;
  const query = useStore(catalogView, (s) => s.query);
  const servers = useStore(settingsData, (s) => s.mcp);
  const fresh = useStore(catalogView, (s) => s.fresh);
  const taken = useMemo(() => [...(servers ?? []).map((s) => s.server), ...fresh.map((a) => a.local_name)], [servers, fresh]);
  const [g, setG] = useState<CatalogGetResult | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [remote, setRemote] = useState(0);
  const [vars, setVars] = useState<Record<string, string>>({});
  const [local, setLocal] = useState("");
  const [preview, setPreview] = useState<{ entry: string; set: Record<string, boolean>; hash: string; sent: string } | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [reads, reread] = useReducer((n: number) => n + 1, 0);
  // A changed record (`stale_recipe`) is a new item for the gate: its end must be seen again.
  const [generation, regenerate] = useReducer((n: number) => n + 1, 0);
  const end = useRef<HTMLParagraphElement>(null);
  const id = `${open.name} ${open.version}`;
  const r = g?.recipe.remotes[remote];
  const added = g?.added ?? null;
  const changed = !!added && added.version === open.version && added.recipe_hash !== g?.recipe_hash;
  const addable = !!r?.addable && !added;
  const sent = sentVars(r, vars);
  const sentKey = JSON.stringify([remote, sent]);
  const nameProblem = localNameProblem(local, taken);
  const problems = [...(r?.inputs ?? []).flatMap((i) => inputProblem(i, vars[i.key] ?? "") ?? []), ...(previewError ? ["The entry could not be shown: see above"] : []), ...(nameProblem ? [nameProblem] : [])];
  const shown = preview && preview.sent === sentKey ? preview : null;
  const gate = useAddGate(`${id} ${generation}`, end, shown ?? g);

  // The recipe; with it the proposed variables and name (once per record).
  useEffect(() => {
    const c = controller?.client;
    if (!c) return;
    let live = true;
    setLoadError(null);
    catalogGet(c, { name: open.name, version: open.version }).then(
      (res) => {
        if (!live) return;
        setG(res);
        setVars((v) => (Object.keys(v).length ? v : Object.fromEntries((res.recipe.remotes[0]?.inputs ?? []).map((i) => [i.key, i.suggested_env]))));
        setLocal((l) => l || localNameFor(res.recipe.name, taken));
        if (res.added && res.added.version === open.version && res.added.recipe_hash !== res.recipe_hash) {
          catalogView.setState((s) => ({ ...s, changed: [...new Set([...s.changed, res.added!.local_name])] }));
        }
      },
      (e) => live && setLoadError(refusalWords(e)),
    );
    return () => {
      live = false;
    };
  }, [id, reads]);

  // The preview: the entry the add would write, for exactly this remote and these variables.
  useEffect(() => {
    const c = controller?.client;
    if (!c || !g || !addable || (r?.inputs ?? []).some((i) => inputProblem(i, vars[i.key] ?? ""))) {
      setPreview(null);
      setPreviewError(null);
      return;
    }
    let live = true;
    catalogGet(c, { name: open.name, version: open.version, remote, vars: sent }).then(
      (res) => {
        if (!live) return;
        setPreviewError(null);
        setPreview({ entry: res.entry ?? "", set: res.set, hash: res.recipe_hash, sent: sentKey });
        if (res.recipe_hash !== g.recipe_hash) setG(res);
      },
      (e) => {
        if (!live) return;
        setPreview(null);
        setPreviewError(visible(refusalWords(e)));
      },
    );
    return () => {
      live = false;
    };
  }, [g?.recipe_hash, sentKey, addable, reads]);

  const back = () => showScreen(open.back === "results" && query ? "search" : null);
  const backWord = open.back === "results" && query ? "Results" : "Connections";

  const add = async () => {
    const c = controller?.client;
    if (!c || !shown || busy || problems.length) return;
    setBusy(true);
    setError(null);
    try {
      const res = await catalogAdd(c, { name: open.name, version: open.version, remote, recipe_hash: shown.hash, local_name: local, vars: sent });
      catalogView.setState((s) => ({
        ...s,
        screen: "done",
        added: { ...res, name: g!.recipe.name, version: g!.recipe.version, unset: unsetVars(sent, shown.set), signIn: (r?.inputs.length ?? 0) === 0 },
        fresh: [...s.fresh, { local_name: res.local_name, name: g!.recipe.name, version: g!.recipe.version, file: res.file }],
        gone: s.gone.filter((n) => n !== res.local_name),
      }));
      if (controller) void loadSettings(controller);
    } catch (e) {
      setError(visible(refusalWords(e)));
      const reason = reasonOf(e);
      // A changed record is read again and must be read to its end again; a record not read long enough is read again.
      if (reason === "stale_recipe") regenerate();
      if (reason === "stale_recipe" || reason === "get_required" || reason === "too_soon") {
        setPreview(null);
        reread();
      }
    } finally {
      setBusy(false);
    }
  };

  if (!g) {
    return (
      <>
        <Back word={backWord} onBack={back} />
        <Heading text={visible(open.name)} />
        {loadError ? (
          <p className="page-error" role="alert">
            <Icon name="circle-exclamation-point" />
            <span>
              {visible(loadError)}{" "}
              <button type="button" className="link cat-link" onClick={reread}>
                Try again
              </button>
            </span>
          </p>
        ) : (
          <p className="working cat-working">
            <Icon name="loader-circle" className="spin" />
            <span>Reading the record…</span>
          </p>
        )}
      </>
    );
  }

  const rec = g.recipe;
  const v = verifiedOf(rec.name);
  const when = ago(rec.published_at);
  const host = r ? visible(r.host) : "";
  const reason = addReason(gate.reason(), problems) ?? (shown ? null : "Reading the entry…");
  return (
    <>
      <Back word={backWord} onBack={back} />
      <Heading text={visible(rec.name)} />
      <p className="lede cat-lede">
        {visible(rec.version)} · {when ? `published ${when} by` : "by"} {visible(v.owner)}, a {v.kind} the registry checked
      </p>
      {error && (
        <p className="page-error" role="alert">
          <Icon name="circle-exclamation-point" />
          <span>{error}</span>
        </p>
      )}
      {added && (
        <p className={changed ? "note" : "panel-note"}>
          {changed ? (
            <>
              <b>Changed since you added it. </b>The registry's record for this version no longer matches what you added as {visible(added.local_name)}. To use the new record, remove the server and add it again.
            </>
          ) : (
            `You added this server as ${visible(added.local_name)}. Nothing updates by itself.`
          )}
        </p>
      )}
      {rec.remotes.length > 1 && (
        <div className="seg cat-remotes" role="radiogroup" aria-label="Address">
          {rec.remotes.map((x, i) => (
            <button
              key={x.index}
              type="button"
              role="radio"
              aria-checked={i === remote}
              onClick={() => {
                setRemote(i);
                setVars((old) => ({ ...Object.fromEntries(x.inputs.map((inp) => [inp.key, inp.suggested_env])), ...old }));
              }}
            >
              {visible(x.host)}
            </button>
          ))}
        </div>
      )}
      {r && (
        <section className="cat-dest" aria-label="Where your requests go">
          <p className="cat-dest-k">Your requests go to</p>
          <p className="cat-host">{host}</p>
          <p className="cat-url">{visible(r.url)}</p>
          <p className="cat-dest-s">Nothing runs on your machine. Your requests and what the model sends go to {host}.</p>
        </section>
      )}
      {r?.proxy_host && (
        <p className="note">
          <b>Through a third-party proxy. </b>
          {host} relays this server for its publisher: your requests pass through it first.
        </p>
      )}
      {r && !r.addable && (
        <p className="cat-callout">
          <b>Not addable from here. </b>
          {visible(r.why_not ?? "Version 1 adds only remote servers it can check.")}
        </p>
      )}
      <h3>From the publisher</h3>
      <div className="cat-quote cat-pub">
        {rec.title && <p className="cat-title">{visible(rec.title)}</p>}
        <p>{visible(rec.description)}</p>
        <p>Repository: {rec.repository ? visible(rec.repository) : "none given"}</p>
      </div>
      {r && (
        <dl className="facts cat-facts">
          <dt>Address</dt>
          <dd>{addressWords(host, r.host_in_namespace, rec.name)}</dd>
        </dl>
      )}
      {addable && r && (
        <>
          {r.inputs.length ? (
            <>
              <h3>What it needs from you</h3>
              {r.inputs.map((i) => (
                <InputRow key={i.key} input={i} host={host} value={vars[i.key] ?? ""} set={shown?.set} refused={previewError} onChange={(val) => setVars((old) => ({ ...old, [i.key]: val }))} />
              ))}
              <p className="fine2">You type each value once, on the next page. It is kept as a secret and never shown again.</p>
            </>
          ) : (
            <p className="panel-note cat-noinputs">It needs no key. If it asks you to sign in, do that in its sheet in Connections after you add it.</p>
          )}
          <h3>Name in your MCP list</h3>
          <LocalName value={local} problem={nameProblem} onChange={setLocal} />
          <h3>What will be written</h3>
          <div className="code-block cat-entry">
            <div className="code-head">
              <span className="path">~/.config/hae/mcp.json</span>
            </div>
            <pre className="cat-json">{shown ? `"${visible(local)}": ${visibleLines(shown.entry)}` : previewError ? "Nothing would be written." : "Name the variables above to see the entry."}</pre>
          </div>
          {previewError && <p className="swarn">{previewError}</p>}
        </>
      )}
      <p className="end-rule" ref={end}>
        End of details
      </p>
      <div className="detail-actions">
        <button type="button" className="btn btn-ghost" onClick={back}>
          Back
        </button>
        <span className="grow" />
        {added ? (
          <button type="button" className="btn btn-danger" onClick={(e) => void removeAdded(added.local_name, e).then((ok) => ok && showScreen(null))}>
            Remove {visible(added.local_name)}
          </button>
        ) : addable ? (
          <Gated gate={gate} blocked={!!reason || busy} onAct={() => void add()} className="btn btn-primary" describedBy="cat-why-add">
            {busy ? (
              <>
                <Icon name="loader-circle" className="spin" />
                Adding…
              </>
            ) : (
              <>
                Add this server <kbd>↵</kbd>
              </>
            )}
          </Gated>
        ) : null}
      </div>
      {addable && (
        <p className="reason cat-reason" id="cat-why-add">
          {reason ?? ""}
        </p>
      )}
    </>
  );
}

/** One header: its name, required or optional, secret; the publisher's description behind the rule; the variable's
 * name (committed on Enter or leaving the field, each commit a new preview); Set or Not set; the consequence. */
function InputRow({ input: i, host, value, set, refused, onChange }: { input: CatalogInput; host: string; value: string; set?: Record<string, boolean>; refused: string | null; onChange: (v: string) => void }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const fid = `var-${i.key}`.replace(/[^A-Za-z0-9_-]/g, "_");
  const commit = () => text.trim() !== value && onChange(text.trim());
  const named = !!value && VAR_NAME.test(value);
  // The host's refusal names the variable it refused (a name is [A-Z0-9_] only: safe in a pattern).
  const hostRefused = named && !!refused && new RegExp(`\\b${value}\\b`).test(refused);
  const state = !value ? (
    <span className="cat-state">{i.required ? "Needed" : "Optional: left out when empty"}</span>
  ) : !VAR_NAME.test(value) ? (
    <span className="cat-state swarn">Capital letters, digits and _, starting with MCP_</span>
  ) : hostRefused ? (
    <span className="cat-state cat-bad">
      {value} holds another service's key or Haecceity's own setting: this entry would send it to {host} with every request. Name a variable of this server's own.
    </span>
  ) : set?.[value] ? (
    <span className="cat-state st ok">Set</span>
  ) : set ? (
    <span className="cat-state st attn">Not set</span>
  ) : (
    <span className="cat-state">…</span>
  );
  return (
    <div className="cat-input">
      <p className="cat-input-head">
        <code>{visible(i.key)}</code>
        <span>
          {" "}
          · header · {i.required ? "required" : "optional"}
          {i.secret ? " · secret" : ""}
        </span>
      </p>
      {i.description && <p className="cat-quote">{visible(i.description)}</p>}
      {named && !hostRefused && <p className="cat-consequence">Its value is sent to {host} with every request.</p>}
      <details className="st-more" open={hostRefused || undefined}>
        <summary>Use a variable of this computer</summary>
        <div className="cat-var-row">
          <label htmlFor={fid}>Environment variable</label>
          <input
            id={fid}
            className="field mono cat-var"
            value={text}
            spellCheck={false}
            autoComplete="off"
            placeholder="VARIABLE_NAME"
            aria-describedby={`${fid}-state`}
            onChange={(e) => setText(e.target.value)}
            onBlur={commit}
            onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), commit())}
          />
          <span id={`${fid}-state`}>{state}</span>
        </div>
      </details>
    </div>
  );
}

function LocalName({ value, problem, onChange }: { value: string; problem: string | null; onChange: (v: string) => void }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const commit = () => text.trim() !== value && onChange(text.trim());
  return (
    <div className="cat-var-row">
      <label htmlFor="cat-local">Name</label>
      <input
        id="cat-local"
        className="field mono cat-local"
        value={text}
        spellCheck={false}
        autoComplete="off"
        aria-describedby="cat-local-why"
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), commit())}
      />
      <span id="cat-local-why" className={problem ? "cat-state swarn" : "cat-state"}>
        {problem ?? "Not used yet"}
      </span>
    </div>
  );
}
