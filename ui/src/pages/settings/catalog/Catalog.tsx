// Settings › Connections › Add a server (0.3.1 §4.6, MC4), built from the approved mock (docs/design/ui-mock-3/
// catalog.html, MOCKS-031 decisions 1-9): the flow replaces the section's body, the section list stays. Search asks
// nothing until the person submits; each result reads who published it first, then the registry name, then the
// publisher's words behind a rule. Every registry string is plain text through `visible`: no markdown, no link, no
// image (a letter tile stands for an icon).
import { useEffect, useRef, useState, type FormEvent, type MouseEvent } from "react";
import type { CatalogEntry, CatalogSearchResult } from "../../../gen";
import { trustedOk } from "../../../dialogs/gesture";
import { Icon } from "../../../icons/Icon";
import { CopyButton } from "../../../render/Code";
import { toast } from "../../../state/app";
import { ago, catalogView, DEFAULT_SOURCE, ownerOf, queryProblem, refusalWords, search, showScreen } from "../../../state/catalog";
import { openPage } from "../../../state/dialogs";
import { useStore } from "../../../state/store";
import { controller } from "../../../start";
import { catalogRemove } from "../../../wire/client";
import { visible, visibleLines } from "../../../text/visible";
import { loadSettings } from "../data";
import { Recipe } from "./Recipe";
import "./catalog.css";

/** "‹ Connections", "‹ Results": back one step. */
export function Back({ word, onBack }: { word: string; onBack: () => void }) {
  return (
    <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={onBack}>
      ‹ {word}
    </button>
  );
}

/** The screen's heading: the focus lands on it when the screen opens (as a Settings section's does). */
export function Heading({ text }: { text: string }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    ref.current?.focus({ preventScroll: true });
    ref.current?.closest(".place-body")?.scrollTo?.({ top: 0 });
  }, [text]);
  return (
    <h2 id="set-h" ref={ref} tabIndex={-1}>
      {text}
    </h2>
  );
}

/** A letter tile instead of the publisher's icon (no remote image is ever loaded). */
const Tile = ({ owner }: { owner: string }) => (
  <span className="cat-tile" aria-hidden="true">
    {[...visible(owner)][0]?.toUpperCase() ?? "?"}
  </span>
);

const toConnections = () => showScreen(null);

/** The flow, in place of Connections' body. */
export function Catalog() {
  const screen = useStore(catalogView, (s) => s.screen);
  if (screen === "recipe") return <Recipe />;
  if (screen === "done") return <Done />;
  if (screen === "removed") return <Removed />;
  return <Search />;
}

function Search() {
  const v = useStore(catalogView, (s) => s);
  const [text, setText] = useState(v.query);
  const [slow, setSlow] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const problem = queryProblem(text);
  useEffect(() => {
    if (!v.query) input.current?.focus();
  }, []);
  useEffect(() => {
    setSlow(false);
    if (!v.searching) return;
    const t = setTimeout(() => setSlow(true), 3500);
    return () => clearTimeout(t);
  }, [v.searching, v.query]);
  const ask = (q: string) => controller?.client && void search(controller.client, q);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!problem) ask(text);
  };
  const source = visible(v.source);
  return (
    <>
      <Back word="Connections" onBack={toConnections} />
      <Heading text="Add a server" />
      <p className="lede">From the MCP Registry. Only servers that run elsewhere: nothing is installed or run on this machine.</p>
      <form className="cat-search" role="search" onSubmit={submit}>
        <label className="visually-hidden" htmlFor="cat-q">
          Search server names
        </label>
        <input
          id="cat-q"
          ref={input}
          className="field cat-q"
          type="search"
          placeholder="Search server names"
          autoComplete="off"
          spellCheck={false}
          value={text}
          aria-describedby="cat-q-why"
          onChange={(e) => setText(e.target.value)}
        />
        <span id="cat-q-why" className="visually-hidden">
          {problem ?? ""}
        </span>
        <button type="submit" className="btn btn-primary" disabled={!!problem} title={problem ?? undefined}>
          Search
        </button>
      </form>
      <p className="fine2 cat-standing">
        Searching sends your search words to {source}
        {v.source === DEFAULT_SOURCE ? ", unless mcp_catalog.url in your config names another registry" : ""}. Nothing is asked until you search.
      </p>
      <div className="cat-results" aria-live="polite" aria-busy={v.searching || undefined}>
        {v.searching ? (
          <>
            <p className="working cat-working">
              <Icon name="loader-circle" className="spin" />
              <span>{slow ? `Still waiting for ${source}. It gets 15 s at most.` : `Asking ${source}…`}</span>
            </p>
            <ul className="cat-list" aria-hidden="true">
              {[80, 64, 72].map((w) => (
                <li key={w} className="cat-skel">
                  <span className={`cat-bar w${w}`} />
                  <span className="cat-bar w40" />
                </li>
              ))}
            </ul>
          </>
        ) : v.error ? (
          <p className="page-error" role="alert">
            <Icon name="circle-exclamation-point" />
            <span>
              {visible(v.error.text)}{" "}
              {v.error.retry && (
                <button type="button" className="link cat-link" onClick={() => ask(v.query)}>
                  Try again
                </button>
              )}
            </span>
          </p>
        ) : v.results ? (
          <Results q={v.query} r={v.results} />
        ) : null}
      </div>
    </>
  );
}

const LocalOnly = ({ count }: { count: number }) => (
  <p className="fine2">
    {count} more need a program on this machine (npm, PyPI or a container). Add those in a terminal: <code>hae mcp add &lt;name&gt; -- &lt;command&gt;</code>.
  </p>
);

function Results({ q, r }: { q: string; r: CatalogSearchResult }) {
  const ok = r.entries.filter((e) => e.addable);
  const no = r.entries.filter((e) => !e.addable);
  const shown = visible(q);
  if (!r.entries.length) {
    return (
      <div>
        <p className="empty-line cat-none">No server name contains “{shown}”. The registry searches names only, not descriptions: try a shorter or another word.</p>
        {r.hidden_local > 0 && <LocalOnly count={r.hidden_local} />}
      </div>
    );
  }
  const n = r.entries.length;
  return (
    <div>
      <div className="cat-head">
        <h3>
          {n} {n === 1 ? "server" : "servers"} with “{shown}” in the name
        </h3>
        <span className="cat-meta">
          {visible(r.source)} · {r.cached ? "asked in the last 15 minutes" : "just now"}
        </span>
      </div>
      <p className="fine2 cat-caption">Who published each comes first. The registry checks the GitHub account or the domain in a name; it does not check what a server does.</p>
      <ul className="cat-list" aria-label="Servers you can add">
        {ok.map((e) => (
          <ResultRow key={`${e.name} ${e.version}`} e={e} />
        ))}
      </ul>
      {no.length > 0 && (
        <>
          <h3 className="cat-sub">Not addable from here · {no.length}</h3>
          <ul className="cat-list" aria-label="Not addable from here">
            {no.map((e) => (
              <ResultRow key={`${e.name} ${e.version}`} e={e} />
            ))}
          </ul>
        </>
      )}
      {r.hidden_local > 0 && <LocalOnly count={r.hidden_local} />}
      {n >= 30 && <p className="fine2">A search shows 30 at most: add words to narrow it.</p>}
    </div>
  );
}

function ResultRow({ e }: { e: CatalogEntry }) {
  const { owner, kind } = ownerOf(e.verified_by);
  const when = ago(e.published_at);
  const open = () => catalogView.setState((s) => ({ ...s, screen: "recipe", open: { name: e.name, version: e.version, back: "results" } }));
  return (
    <li>
      <button type="button" className={`cat-row${e.addable ? "" : " cat-row-no"}`} data-name={e.name} onClick={open}>
        <Tile owner={owner} />
        <span className="cat-row-main">
          <span className="cat-row-top">
            <span className="cat-owner">{visible(owner)}</span>
            {kind && <span className="cat-kind"> · {kind}</span>}
            <span className="cat-age">
              {visible(e.version)}
              {when && ` · ${when}`}
            </span>
          </span>
          <span className="cat-name">{visible(e.name)}</span>
          <span className="cat-quote cat-clamp">
            {e.title && <span className="cat-title">{visible(e.title)}</span>} {visible(e.description)}
          </span>
          {e.addable ? <span className="cat-host-s">{e.hosts.map((h) => visible(h)).join(", ")}</span> : <span className="cat-why">{visible(e.why_not ?? "Not addable from here.")}</span>}
        </span>
      </button>
    </li>
  );
}

/** `catalog/remove` on a person's trusted gesture; the settings are read again either way. */
export async function removeAdded(localName: string, e: MouseEvent): Promise<boolean> {
  if (!trustedOk(e.nativeEvent) || !controller?.client) return false;
  try {
    await catalogRemove(controller.client, { local_name: localName });
    catalogView.setState((s) => ({ ...s, fresh: s.fresh.filter((a) => a.local_name !== localName), gone: [...s.gone, localName] }));
    toast(`Removed ${visible(localName)} from your MCP list.`);
    return true;
  } catch (err) {
    toast(visible(refusalWords(err)), "error");
    return false;
  } finally {
    void loadSettings(controller);
  }
}

/** After an add: where it went, what it means for chats, the entry as written, Undo and New chat. */
function Done() {
  const a = useStore(catalogView, (s) => s.added);
  if (!a) return null;
  const local = visible(a.local_name);
  const undo = async (e: MouseEvent) => {
    if (await removeAdded(a.local_name, e)) showScreen("removed");
  };
  const newChat = () => {
    openPage(null);
    void controller?.newChat();
  };
  return (
    <>
      <Back word="Connections" onBack={toConnections} />
      <Heading text={`Added ${local}`} />
      <p className="lede">
        It is in your MCP list, {visible(a.file)}. New chats can use it; this chat goes on without it.
      </p>
      {a.unset.length > 0 && (
        <p className="note">
          <b>{a.unset.map((u) => visible(u)).join(", ")} {a.unset.length === 1 ? "is" : "are"} not set. </b>
          Set {a.unset.length === 1 ? "it" : "them"} where hae serve runs and restart hae serve; until then the server cannot connect.
        </p>
      )}
      {a.signIn && (
        <>
          <p className="panel-note">If it asks you to sign in, do it from a terminal:</p>
          <div className="turn-error-cmd">
            <pre>
              <span className="prompt" aria-hidden="true">
                ${" "}
              </span>
              hae mcp login {local}
            </pre>
            <CopyButton text={`hae mcp login ${a.local_name}`} label="Copy the sign-in command" />
          </div>
        </>
      )}
      <div className="code-block cat-entry">
        <div className="code-head">
          <span className="path">{visible(a.file)}</span>
        </div>
        <pre className="cat-json">{`"${local}": ${visibleLines(a.entry)}`}</pre>
      </div>
      <p className="fine2">
        From the registry: {visible(a.name)} {visible(a.version)}. It is not updated by itself.
      </p>
      <div className="detail-actions">
        <button type="button" className="btn btn-secondary" onClick={(e) => void undo(e)}>
          Undo
        </button>
        <span className="grow" />
        <button type="button" className="btn btn-primary" onClick={newChat}>
          New chat <kbd>↵</kbd>
        </button>
      </div>
    </>
  );
}

function Removed() {
  const a = useStore(catalogView, (s) => s.added);
  const query = useStore(catalogView, (s) => s.query);
  return (
    <>
      <Back word="Connections" onBack={toConnections} />
      <Heading text={`Removed ${visible(a?.local_name ?? "")}`} />
      <p className="lede">Your MCP list is as it was before you added it.</p>
      <div className="detail-actions">
        <button type="button" className="btn btn-secondary" onClick={() => showScreen(query ? "search" : null)}>
          {query ? "Back to the results" : "Back to Connections"}
        </button>
      </div>
    </>
  );
}
