// The inspector (UI-DESIGN-2 §9.4): for the selected thing, what it is and where it is; where it came from (the files,
// git, a conversation, the model) with the lines it cites and Reject for what the model named; what is inside it;
// a package's dependencies both ways; its connections by relation with the store's real totals, paged; the sessions
// that talked about it; Path to… and Ask about it. With nothing selected it describes the map; on a path, each hop.
import { useEffect, useState, type ReactNode } from "react";
import { visible, visibleLines } from "../../text/visible";
import { count, kindName, plural, PROV_NAME, provOf, relWords, when, whereText, type Group, type Ref } from "./data";
import { linesTitle, type ExplorerApi } from "./Explorer";
import { MAXK } from "./layout";
import { CardCameFrom, ChatPlace, isNote, KEEPABLE, KeepButton, MadeBlock, NoteView } from "./Chat";

/** The kinds a chat can have made (`/knowledge made`, §4.3). */
const MADE_KINDS = new Set(["file", "symbol", "commit", "card"]);

const SHOWN = 8;

/** A `links` member that is not a link (T100-004), as `hae knowledge` says it. */
const LINK_MARK: Record<string, string> = { proposed: "proposed, not confirmed", unlinked: "taken back", rejected: "refused" };

export function Inspector({ api }: { api: ExplorerApi }) {
  const { tree, sel, path } = api;
  let body: ReactNode;
  if (path) body = <PathView api={api} />;
  else if (sel === null) body = <MapView api={api} />;
  else if (sel.startsWith("more:")) body = <MoreView api={api} owner={sel.slice(5)} />;
  else if (api.tree.isConcept(sel)) body = <ConceptView api={api} k={sel} />;
  else if (tree.get(sel)?.kind === "bucket") body = <ConceptView api={api} k={sel} />;
  // CH5: a chat's place and a note's own view (this machine's map only).
  else if (!api.team && tree.get(sel)?.kind === "session") body = <ChatPlace api={api} k={sel} />;
  else if (!api.team && isNote(sel)) body = <NoteView api={api} k={sel} />;
  else body = <NodeView api={api} k={sel} />;
  return (
    <aside className="kg-inspect" aria-label="Selected">
      {body}
    </aside>
  );
}

function Ref_({ api, k, kind }: { api: ExplorerApi; k: string; kind?: string }) {
  const n = api.tree.get(k);
  return (
    <button type="button" className="ref" onClick={() => api.select(k)}>
      <span className={`dot p-${api.prov(k)}`} aria-hidden="true" />
      <span className="rl">{api.name(k)}</span>
      <span className="rk">{kind ?? kindName(n?.kind ?? "")}</span>
    </button>
  );
}

function Section({ title, children, foot }: { title: string; children: ReactNode; foot?: string | null }) {
  return (
    <section className="sec" aria-label={title}>
      <h3>{title}</h3>
      {children}
      {foot && <p className="fine">{foot}</p>}
    </section>
  );
}

function MapView({ api }: { api: ExplorerApi }) {
  const { tree } = api;
  const s = tree.stats;
  const fresh = [...tree.nodes.values()].filter((n) => n.level >= 0 && n.kind !== "span" && !tree.rejected.has(n.key) && api.isNew(n.key)).slice(0, 10);
  return (
    <>
      <header>
        <div className="kind">{api.team ? "The team's map" : "The map"}</div>
        <h2>{api.team ? "The team" : visible(api.project)}</h2>
      </header>
      {/* T107-005: the team's map is read from its records and the forge; it has no files, no sessions and no build of its own. */}
      <p className="txt">
        {count(s.nodes)} things and {count(s.edges)} connections
        {api.team ? (
          ", from the work the team published, its cards and what its leads wrote."
        ) : (
          <>
            , read from {count(s.files)} files, git and {count(s.sessions)} {plural("session", s.sessions)}.
            {s.last_build_at !== null ? ` Built ${when(s.last_build_at).slice(0, 10)}.` : " Not built yet."}
          </>
        )}
      </p>
      <p className="fine">Open a {api.team ? "group" : "concept"} to see what is inside it; select anything to see where it came from.</p>
      <Section title={api.team ? "Groups" : "Concepts"}>
        {api.tree.concepts.map((c) => {
          const n = tree.get(c.key)!;
          const members = n.loaded ? tree.total(c.key) : 0;
          return <Ref_ key={c.key} api={api} k={c.key} kind={members ? `${count(members)} · ${count(n.size)} inside` : `${count(n.size)} inside`} />;
        })}
      </Section>
      {fresh.length > 0 && (
        <Section title="From your sessions" foot="What Haecceity observed in your sessions and what the model named, loaded so far.">
          {fresh.map((n) => (
            <Ref_ key={n.key} api={api} k={n.key} />
          ))}
        </Section>
      )}
    </>
  );
}

function ConceptView({ api, k }: { api: ExplorerApi; k: string }) {
  const { tree } = api;
  const n = tree.get(k)!;
  const kids = tree.children(k);
  const c = api.tree.concepts.find((x) => x.key === k);
  return (
    <>
      <header>
        <div className="kind">{n.kind === "bucket" ? `Dependencies of ${api.name(tree.parent.get(k) ?? "")}` : api.team ? "The team's map" : "Concept"}</div>
        <h2>{api.name(k)}</h2>
      </header>
      <p className="txt">{c ? c.text : "What the manifest depends on."}</p>
      <Section title="Inside" foot={tree.total(k) > 12 ? `${count(tree.total(k) - Math.min(12, kids.length))} more in the outline` : null}>
        {kids.length ? kids.slice(0, 12).map((x) => <Ref_ key={x} api={api} k={x} />) : <p className="fine">Nothing here yet.</p>}
      </Section>
    </>
  );
}

function MoreView({ api, owner }: { api: ExplorerApi; owner: string }) {
  const { tree } = api;
  const rest = tree.children(owner).slice(MAXK);
  const total = tree.total(owner);
  const left = total - tree.children(owner).length;
  return (
    <>
      <header>
        <div className="kind">More inside {api.name(owner)}</div>
        <h2>{count(Math.max(0, total - MAXK))} more</h2>
      </header>
      <p className="txt">The map draws {MAXK} at a time so it stays readable. The rest are listed here; select one to show it in place.</p>
      {rest.length > 0 && (
        <Section title="Loaded">
          {rest.map((x) => (
            <Ref_ key={x} api={api} k={x} />
          ))}
        </Section>
      )}
      {left > 0 && (
        <p className="ins-acts">
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => api.page(owner)}>
            Show {count(Math.min(MAXK, left))} more
          </button>
          <span className="fine">{count(left)} not loaded</span>
        </p>
      )}
    </>
  );
}

function PathView({ api }: { api: ExplorerApi }) {
  const p = api.path!;
  const first = p.nodes[0]!;
  const last = p.nodes[p.nodes.length - 1]!;
  return (
    <>
      <header>
        <div className="kind">Path</div>
        <h2>
          {api.name(first)} → {api.name(last)}
        </h2>
      </header>
      <p className="txt">
        {p.rels.length} link{p.rels.length === 1 ? "" : "s"}, the shortest in the store. Esc goes back.
      </p>
      <ol className="hops">
        {p.nodes.map((k, i) => (
          <li key={`${k}-${i}`}>
            <Ref_ api={api} k={k} />
            {i < p.rels.length && <div className="via">{p.rels[i]}</div>}
          </li>
        ))}
      </ol>
    </>
  );
}

const structural = (g: Group) => g.relation === "contains" || g.relation === "defines";

function NodeView({ api, k }: { api: ExplorerApi; k: string }) {
  const { tree } = api;
  const t = tree.get(k);
  if (!t) return null;
  const node = t.node;
  const o = t.opened;
  const pv = provOf({ kind: t.kind, origin: t.origin, evidence: t.evidence, source: node?.source });
  const ev = t.evidence;
  const where = whereText(ev);
  const kindLine = [kindName(t.kind), node?.symbolKind, node?.language].filter(Boolean).join(" · ");
  const groups = (o?.groups ?? []).filter((g) => !structural(g) && !(g.relation === "contains" && g.kind === "dependency"));
  const cites = (o?.groups ?? []).filter((g) => g.relation === "supports" && g.outgoing).flatMap((g) => g.nodes);
  const pkg = t.kind === "package";
  const deps = pkg ? tree.mapLinks.filter(([a]) => a === k).map(([, b]) => b) : [];
  const users = pkg ? tree.mapLinks.filter(([, b]) => b === k).map(([a]) => a) : [];
  const linked = tree.mapLinks.flatMap(([a, b]) => {
    const words = tree.linkWords.get(`${a} ${b}`);
    return words && (a === k || b === k) ? [{ a, b, words }] : [];
  });
  const talks = talkedAbout(t.key, t.kind, ev, o?.groups ?? []);
  return (
    <>
      <header>
        <div className="kind">{kindLine}</div>
        <h2>{api.name(k)}</h2>
        {where && <div className="path mono">{visible(where)}</div>}
        {node?.state && <p className="fine">{visible(node.state)}</p>}
      </header>
      {node?.text && <p className={t.kind === "symbol" ? "sig mono" : "txt"}>{t.kind === "symbol" ? visibleLines(node.text) : visible(node.text)}</p>}
      <div className={`prov p-${pv}`}>
        <div className="pv-head">
          {api.team ? "Published to the team" : PROV_NAME[pv]}
          {node?.source && pv !== "model" && !api.team ? ` (${visible(node.source)})` : ""}
        </div>
        {!api.team && ev.path && (
          <button type="button" className="ev" onClick={() => api.openLines(k, linesTitle(ev))}>
            <span className="mono">{ev.start !== null ? visible(linesTitle(ev)) : t.kind === "file" ? "The whole file" : visible(ev.path)}</span>
            <span className="go">{ev.start !== null ? "Open lines" : "Open file"}</span>
          </button>
        )}
        {!api.team && ev.session && (
          <button type="button" className="ev" onClick={() => api.openSession(ev.session!)}>
            <span>
              {visible(sessionName(api, ev.session))}
              {ev.turn !== null ? `, turn ${ev.turn}` : ""}
            </span>
            <span className="go">Open chat</span>
          </button>
        )}
        {ev.commit && <div className="ev mono">commit {visible(ev.commit.slice(0, 10))}</div>}
        {!api.team && t.origin === "model" && (
          <>
            {cites.map((c) => (
              <button key={c.key} type="button" className="ev" onClick={() => (c.evidence.path ? api.openLines(c.key, linesTitle(c.evidence)) : api.select(c.key))}>
                <span>Cites </span>
                <span className="mono">{c.evidence.path ? visible(linesTitle(c.evidence)) : visible(c.display ?? c.label)}</span>
                <span className="go">{c.evidence.path ? "Open lines" : "Show"}</span>
              </button>
            ))}
            <p className="fine">
              {node ? `Confidence ${Math.round(node.confidence * 100)} %. ` : ""}Named by the model from the turn; not an instruction to it. Reject it if
              it is wrong.
            </p>
            <div className="pv-acts">
              {KEEPABLE.has(t.kind) && <KeepButton api={api} k={k} />}
              <button type="button" className="btn btn-secondary btn-sm" onClick={(e) => api.reject(k, e.nativeEvent)}>
                Reject
              </button>
            </div>
          </>
        )}
        {node && (
          <p className="fine">
            Last read {when(node.observed_at)}
            {node.added_session ? ` · added in session ${visible(sessionName(api, node.added_session))}` : ""}
          </p>
        )}
      </div>
      {!api.team && t.kind === "card" && <CardCameFrom api={api} k={k} />}
      {!api.team && MADE_KINDS.has(t.kind) && <MadeBlock api={api} k={k} />}
      <Inside api={api} k={k} />
      {deps.length > 0 && (
        <Section title={`Depends on ${deps.length}`}>
          {deps.map((x) => (
            <Ref_ key={x} api={api} k={x} />
          ))}
        </Section>
      )}
      {users.length > 0 && (
        <Section title={`Used by ${users.length}`}>
          {users.map((x) => (
            <Ref_ key={x} api={api} k={x} />
          ))}
        </Section>
      )}
      {linked.length > 0 && (
        <Section title="Linked projects">
          {linked.map(({ a, b, words }) => (
            <div key={`${a} ${b}`}>
              <Ref_ api={api} k={a === k ? b : a} />
              <p className="fine">
                {visible(tree.name(a))} → {visible(tree.name(b))}: {visible(words)}
              </p>
            </div>
          ))}
        </Section>
      )}
      {groups.length > 0 && (
        <section className="sec" aria-label="Connections">
          <h3>Connections</h3>
          {groups.map((g) => (
            <Connection key={`${g.relation}-${g.outgoing}-${k}`} api={api} k={k} g={g} />
          ))}
        </section>
      )}
      {!api.team && talks.length > 0 && (
        <Section title="Talked about in">
          {talks.map(([s, turn, label]) => (
            <button key={`${s}-${turn}`} type="button" className="ref" onClick={() => api.openSession(s)}>
              <span className="dot p-conv" aria-hidden="true" />
              <span className="rl">{visible(label ?? sessionName(api, s))}</span>
              <span className="rk">{turn !== null ? `turn ${turn}` : "Open chat"}</span>
            </button>
          ))}
        </Section>
      )}
      <div className="ins-acts">
        {!api.team && (
          <button type="button" className="btn btn-secondary btn-sm" onClick={api.startPath}>
            Path to… <kbd>P</kbd>
          </button>
        )}
        <button type="button" className="btn btn-ghost btn-sm" onClick={() => api.askAbout(k)}>
          Ask about it
        </button>
      </div>
    </>
  );
}

/** "124 symbols", "8 modules, 20 dependencies": the structure groups by their real totals. */
function Inside({ api, k }: { api: ExplorerApi; k: string }) {
  const t = api.tree.get(k);
  const o = t?.opened;
  if (!t || !o) return null;
  const parts: string[] = [];
  for (const g of o.groups) {
    if (!g.outgoing || !structural(g) || !g.total) continue;
    const kinds = new Set(g.nodes.map((n) => n.kind));
    const word = g.kind === "dependency" ? "dependency" : kinds.size === 1 ? kindName([...kinds][0]!).toLowerCase() : "part";
    parts.push(`${count(g.total)} ${plural(word, g.total)}`);
  }
  // CH0: "note" is the person's saved idea; what the model named is a suggestion.
  if (o.notes.length) parts.push(`${o.notes.length} ${o.notes.length === 1 ? "suggestion" : "suggestions"} the model named`);
  if (!parts.length) return null;
  return (
    <Section title="Inside">
      <p className="txt">{parts.join(", ")}.</p>
    </Section>
  );
}

function Connection({ api, k, g }: { api: ExplorerApi; k: string; g: Group }) {
  const [extra, setExtra] = useState<Ref[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => setExtra([]), [k]);
  const members = [...g.nodes.slice(0, SHOWN), ...extra].filter((r) => !api.tree.rejected.has(r.key));
  const loaded = Math.min(SHOWN, g.nodes.length) + extra.length;
  const left = g.total - loaded;
  return (
    <details className="conn">
      <summary>
        <span>{relWords(g.relation, g.outgoing)}</span>
        <span className="n">{count(g.total)}</span>
      </summary>
      {members.map((r) => (
        <button key={r.key} type="button" className="ref" onClick={() => (api.tree.add(r), api.select(r.key))}>
          <span className={`dot p-${provOf(r)}`} aria-hidden="true" />
          <span className="rl">
            {visible(r.display ?? r.label)}
            {r.why && <span className="rw">{visible(r.why)}</span>}
          </span>
          <span className="rk">{r.link ? `${kindName(r.kind)} · ${LINK_MARK[r.link] ?? visible(r.link)}` : kindName(r.kind)}</span>
        </button>
      ))}
      {left > 0 && (
        <p className="fine conn-more">
          {count(left)} more in the store.{" "}
          <button
            type="button"
            className="link-btn"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              void api
                .moreOf(k, g.relation, g.outgoing, loaded)
                .then((rs) => setExtra((x) => [...x, ...rs]))
                .finally(() => setBusy(false));
            }}
          >
            Show {count(Math.min(MAXK, left))} more
          </button>
        </p>
      )}
    </details>
  );
}

/** The sessions and turns that talked about a node: its own session evidence, and every connected node that came
 * from a session (a turn about it, a call that touched it, a decision that cites it). */
function talkedAbout(key: string, kind: string, ev: { session: string | null; turn: number | null }, groups: Group[]): [string, number | null, string | null][] {
  const out = new Map<string, [number | null, string | null]>();
  if (kind === "session") out.set(key.replace(/^ses:/, ""), [null, null]);
  else if (ev.session) out.set(ev.session, [ev.turn, null]);
  for (const g of groups) {
    if (!["about", "touches", "groups", "supports", "ran", "records", "references", "contains"].includes(g.relation)) continue;
    for (const r of g.nodes) {
      const s = r.evidence.session;
      if (!s) continue;
      // A session's or a turn's own label says what was talked about better than its id.
      const label = r.kind === "session" || r.kind === "turn" ? (r.display ?? r.label) : null;
      const had = out.get(s);
      if (!had) out.set(s, [r.evidence.turn, label]);
      else if (!had[1] && label) out.set(s, [had[0] ?? r.evidence.turn, label]);
    }
  }
  return [...out].map(([s, [turn, label]]) => [s, turn, label]);
}

function sessionName(api: ExplorerApi, session: string): string {
  const n = api.tree.get(`ses:${session}`);
  return n ? (n.display ?? n.label) : `Session ${session}`;
}
