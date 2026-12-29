// The knowledge explorer (UI-DESIGN-2 §9): five concepts that open in place, a spine below the package level, the
// outline as the tree beside it, the inspector with where each thing came from, search that lands in context, paths,
// provenance filters, Reject with Undo, and every action by key (§9.5). Everything comes from `/knowledge` and its
// verbs through `session/op` `Command` (`commandFor`), one reply at a time; `tree.ts` keeps what was loaded and
// `layout.ts` places it within the draw budget (§9.6). Every label, text, path and line is project or model text:
// shown through `visible` / `visibleLines`, never as markup.
import "../knowledge.css";
import { useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { KnowledgeGraph, type GraphHandle } from "../../render/KnowledgeGraph";
import { commandFor, knowledgeUpdates, type CommandReplyEvent } from "../../state/app";
import { openPage, refusalText } from "../../state/dialogs";
import { connection, slot, useStore } from "../../state/store";
import { controller } from "../../start";
import type { KnowledgeRef } from "../../gen";
import { visible } from "../../text/visible";
import { count, kindName, parseAnswer, parseMap, parseShow, provOf, relWords, type MapData, type Prov, type Ref, type Shown } from "./data";
import { applyMe, parseMe, withMe } from "./me";
import { parseRecord } from "./chats";
import { Inspector } from "./Inspector";
import { layout, MAXK, moreKey } from "./layout";
import { Outline } from "./Outline";
import { Source } from "./Source";
import { TurnReader } from "./Chat";
import { KnowledgeTree, PROJECT_SET, type ConceptSet } from "./tree";

/** The most one `/knowledge more` answers. */
const MORE_MAX = 200;

export type Filters = Record<"files" | "git" | "conv" | "model", boolean>;

/** What the panels can do (one object so Outline and Inspector stay plain views). */
export interface ExplorerApi {
  tree: KnowledgeTree;
  version: number;
  sel: string | null;
  chain: string[];
  /** Select a thing (loading what it needs), opening it unless `expand` is false. */
  select: (key: string | null, opts?: { expand?: boolean; record?: boolean }) => void;
  /** Load a node's children without selecting it (the outline's ▸). */
  load: (key: string) => void;
  /** The next page of a ring's children (the "+N more" inspector). */
  page: (key: string) => void;
  /** One more page of a connection group (`/knowledge more`). */
  moreOf: (key: string, relation: string, outgoing: boolean, offset: number) => Promise<Ref[]>;
  openLines: (key: string, title: string) => void;
  openSession: (session: string) => void;
  startPath: () => void;
  askAbout: (key: string) => void;
  reject: (key: string, gesture: Event) => void;
  name: (key: string) => string;
  prov: (key: string) => Prov;
  isNew: (key: string) => boolean;
  passes: (key: string) => boolean;
  path: PathState | null;
  project: string;
  /** The team store's map: nothing here changes a store, opens lines or loads a session of this machine. */
  team: boolean;
  /** CH5: one `/knowledge <args>` through the page's queue. */
  run: (args: string) => Promise<CommandReplyEvent>;
  /** Read the map again, keeping the selection (a note saved or dropped, a card made). */
  reload: () => void;
  /** A turn of a chat read in full in the source panel (`/knowledge show turn:…`). */
  openTurn: (session: string, n: number, total?: number) => void;
  /** A chat was forgotten: back to Conversations, the map read again. */
  forgotten: (said: string) => void;
}

/** Where a map's first screen comes from: the project's `/knowledge` (with the Me concept when `/knowledge me` lists more
 * than one project), or the team's views (pages/team/map.ts). `extra` adds what the page made itself. */
export type MapRoot = (run: (args: string) => Promise<CommandReplyEvent>) => Promise<{ map: MapData; set: ConceptSet; extra?: (tree: KnowledgeTree) => void } | null>;

const projectRoot: MapRoot = async (run) => {
  const map = parseMap((await run("")).data);
  if (!map) return null;
  const me = await run("me").then((r) => parseMe(r.data), () => null);
  return me && me.projects.length > 1 ? { map, set: withMe(PROJECT_SET), extra: (t) => applyMe(t, me) } : { map, set: PROJECT_SET };
};

export interface PathState {
  nodes: string[];
  rels: string[];
}

const DEBOUNCE = 140;
const UNDO_MS = 6000;

const narrowQuery = "(max-width: 860px)";
const media = (q: string) => (typeof matchMedia === "function" ? matchMedia(q) : null);

export function Explorer({ node, from = projectRoot }: { node: string | null; from?: MapRoot }) {
  const updated = useStore(knowledgeUpdates, (s) => s.last);
  const project = useStore(connection, (s) => s.project?.name ?? "This project");
  const [map, setMap] = useState<MapData | null>(null);
  /** KRET: the confirm of Delete on the expired-entries line is open; what the purge said. */
  const [purging, setPurging] = useState(false);
  const [purged, setPurged] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const tree = useRef<KnowledgeTree | null>(null);
  const [version, bump] = useReducer((n: number) => n + 1, 0);
  const [sel, setSel] = useState<string | null>(null);
  const [chain, setChain] = useState<string[]>([]);
  const hist = useRef<{ back: (string | null)[]; fwd: (string | null)[] }>({ back: [], fwd: [] });
  const [path, setPath] = useState<PathState | null>(null);
  const [pathFrom, setPathFrom] = useState<string | null>(null);
  const [filters, setFilters] = useState<Filters>({ files: true, git: true, conv: true, model: true });
  const [onlyNew, setOnlyNew] = useState(false);
  const [source, setSource] = useState<{ title: string; shown: Shown | null; error: string | null } | null>(null);
  const [turnOpen, setTurnOpen] = useState<{ session: string; n: number; total: number | null } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [said, say] = useState("");
  const [undo, setUndo] = useState<{ key: string; label: string; id: number } | null>(null);
  const undoTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [narrow, setNarrow] = useState(() => media(narrowQuery)?.matches ?? false);
  /** The canvas is too small for the filters to sit on it: they go behind the Filter button, as on narrow. */
  const [compact, setCompact] = useState(false);
  const [showMap, setShowMap] = useState(false);
  const [sheet, setSheet] = useState(false);
  const [noOutline, setNoOutline] = useState(false);
  const [reduced, setReduced] = useState(() => media("(prefers-reduced-motion: reduce)")?.matches ?? false);
  const pinned = useRef(new Map<string, { x: number; y: number }>());
  const graph = useRef<GraphHandle>(null);
  const canvas = useRef<HTMLDivElement>(null);
  const searchBox = useRef<HTMLInputElement>(null);
  const undoButton = useRef<HTMLButtonElement>(null);
  const [frameSeq, setFrameSeq] = useState(0);
  const action = useRef(0);

  useEffect(() => {
    const n = media(narrowQuery);
    const r = media("(prefers-reduced-motion: reduce)");
    const onN = () => setNarrow(n?.matches ?? false);
    const onR = () => setReduced(r?.matches ?? false);
    n?.addEventListener?.("change", onN);
    r?.addEventListener?.("change", onR);
    return () => {
      n?.removeEventListener?.("change", onN);
      r?.removeEventListener?.("change", onR);
    };
  }, []);

  useEffect(() => {
    const el = canvas.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => setCompact(el.getBoundingClientRect().width < 560));
    ro.observe(el);
    return () => ro.disconnect();
  }, [loaded]);

  // ------------------------------------------------------------ the wire
  // Replies are matched by command name: one `/knowledge` at a time keeps them in order (as Memory.tsx does).
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const run = useCallback((args: string): Promise<CommandReplyEvent> => {
    const c = controller;
    if (!c) return Promise.reject(new Error("Not connected."));
    let sent = 0;
    const next = queue.current.then(() => {
      sent = performance.now();
      return commandFor(c, "knowledge", args);
    });
    queue.current = next.catch(() => {});
    return next.then((reply) => {
      // The store's own time (the full-scale check reports it): from the command sent to its reply.
      performance.measure("kg:wire", { start: sent, detail: args });
      // Script time per action (§9.6, the full-scale check): from each reply to the render it causes.
      performance.mark("kg:reply");
      measuring.current = true;
      if (reply.is_error) throw new Error(reply.text);
      return reply;
    });
  }, []);
  const measuring = useRef(false);
  useLayoutEffect(() => {
    if (!measuring.current) return;
    measuring.current = false;
    try {
      performance.measure("kg:action", "kg:reply");
    } catch {
      // no mark (a reply that changed nothing)
    }
  });

  const fail = useCallback((e: unknown) => setError(refusalText(e)), []);

  const answerOf = (reply: CommandReplyEvent) => parseAnswer(reply.data && typeof reply.data === "object" ? (reply.data as { answer?: unknown }).answer : null);

  const openKey = useCallback(
    async (key: string, via?: string) => {
      const team = tree.current?.set.team ? "--team " : "";
      const reply = await run(`open ${team}${key}`);
      const a = answerOf(reply);
      const t = tree.current;
      if (a?.kind === "opened" && t) {
        // A team's map groups by kind, not by relation: what `open` cut is read whole, up to the engine's most.
        const rest: Ref[] = [];
        for (const g of team ? a.groups : []) {
          if (g.total <= g.nodes.length) continue;
          const m = answerOf(await run(`more ${team}${key} ${g.relation}${g.outgoing ? "" : " --in"} --offset ${g.nodes.length} --limit ${MORE_MAX}`));
          if (m?.kind === "more") rest.push(...m.group.nodes);
        }
        const n = t.applyOpened(a, via, rest);
        const shared = (reply.data as { shared?: unknown } | null)?.shared;
        n.shared = Array.isArray(shared) ? shared.filter((s): s is string => typeof s === "string") : undefined;
        n.record = parseRecord((reply.data as { record?: unknown } | null)?.record);
      }
      else if (t?.get(key)) t.get(key)!.loaded = true; // nothing more to ask for
      return a;
    },
    [run],
  );

  /** Its first MAXK children (an `open`, then one `more` when the store has more than `open` lists). */
  const loadKids = useCallback(
    async (key: string) => {
      const t = tree.current;
      if (!t) return;
      if (!t.get(key)?.loaded && t.openable(key)) await openKey(key);
      const n = t.get(key);
      if (!n) return;
      const have = t.children(key).length;
      if (have < Math.min(MAXK, t.total(key))) {
        const m = t.moreArgs(key);
        if (m) {
          const a = answerOf(await run(`more ${m.owner} ${m.relation}${m.kind ? ` --kind ${m.kind}` : ""} --limit ${MAXK}`));
          if (a?.kind === "more") t.applyMore(m.owner, a.group);
        }
      }
    },
    [openKey, run],
  );

  /** Opens every ancestor it needs until the node hangs from a concept (search hits, links from the chat). */
  const root = useCallback(
    async (key: string) => {
      const t = tree.current;
      if (!t) return false;
      let k = key;
      for (let i = 0; i < 12; i++) {
        if (t.rooted(k)) return true;
        if (!t.get(k)?.loaded && t.openable(k)) await openKey(k);
        const p = t.parent.get(k);
        if (!p) return t.rooted(k);
        k = p;
      }
      return t.rooted(key);
    },
    [openKey],
  );

  const announce = useCallback((key: string | null) => {
    const t = tree.current;
    if (!t) return;
    if (!key) return say("The map: five concepts.");
    const n = t.get(key);
    if (!n) return;
    const inside = t.total(key);
    say(`${visible(t.name(key))}, ${kindName(n.kind)}${inside ? `, ${count(inside)} inside` : ""}`);
  }, []);

  const select = useCallback(
    (key: string | null, opts: { expand?: boolean; record?: boolean } = {}) => {
      const t = tree.current;
      if (!t) return;
      const { expand = true, record = true } = opts;
      const mine = ++action.current;
      const commit = (next: string | null, nextChain: string[]) => {
        if (mine !== action.current) return;
        if (record && next !== sel) {
          hist.current.back.push(sel);
          hist.current.fwd = [];
        }
        setPath(null);
        setSel(next);
        setChain(nextChain);
        setFrameSeq((n) => n + 1);
        bump();
        announce(next);
      };
      if (key === null) return commit(null, []);
      if (key.startsWith("more:")) {
        if (mine !== action.current) return;
        setSel(key);
        bump();
        return;
      }
      void (async () => {
        try {
          setError(null);
          if (!(await root(key))) {
            if (mine === action.current) setError(`${visible(t.name(key))} is not in the map any more.`);
            return;
          }
          const anc = t.ancestors(key);
          for (const a of anc) if (!t.get(a)?.loaded && t.openable(a)) await loadKids(a);
          // The inspector needs the thing itself (its provenance, connections, totals) even when it stays closed.
          if (!t.get(key)?.loaded && t.openable(key)) await openKey(key);
          if (expand && t.openable(key)) await loadKids(key);
          else if (expand && t.get(key)?.kind === "concept") await loadKids(key);
          const open = expand && t.total(key) > 0;
          const nextChain = [...anc, ...(open ? [key] : [])];
          // The ring around what is open and its siblings on the spine: the first MAXK of each (one `more` when needed).
          for (const k of nextChain.slice(-2)) if (t.openable(k) || t.get(k)?.kind === "bucket") await loadKids(k);
          commit(key, nextChain);
        } catch (e) {
          if (mine === action.current) fail(e);
        }
      })();
    },
    [announce, fail, loadKids, root, sel],
  );

  // ------------------------------------------------------------ the map
  const load = useCallback(
    (keep: string | null) => {
      from(run)
        .then((r) => {
          const m = r?.map ?? null;
          setMap(m);
          const old = tree.current;
          tree.current = r ? new KnowledgeTree(r.map, r.set) : null;
          if (r && tree.current) r.extra?.(tree.current);
          if (old && tree.current) for (const k of old.rejected) tree.current.rejected.add(k);
          for (const r of seen.current) tree.current?.addSeen(r);
          setError(m ? null : "The knowledge map did not answer in a form this page reads.");
          bump();
          if (keep) select(keep, { record: false });
        }, fail)
        .finally(() => setLoaded(true));
    },
    [fail, from, run, select],
  );

  useEffect(() => load(node), []); // eslint-disable-line react-hooks/exhaustive-deps
  const purge = () => {
    setPurging(false);
    run("purge").then((r) => {
      setPurged(r.text);
      load(sel);
    }, fail);
  };
  // A link from the chat or the palette while the page is open.
  const firstNode = useRef(node);
  useEffect(() => {
    if (node && node !== firstNode.current && tree.current) select(node);
    firstNode.current = node;
  }, [node]); // eslint-disable-line react-hooks/exhaustive-deps
  // The store changed (a session added things, a rebuild): read the map again, keep the selection.
  const seenUpdate = useRef(updated);
  /** What sessions added while the page was open (kept across reloads of the map). */
  const seen = useRef<KnowledgeRef[]>([]);
  useEffect(() => {
    if (!updated || updated === seenUpdate.current || tree.current?.set.team) return;
    seenUpdate.current = updated;
    for (const r of updated.added ?? []) {
      seen.current.push(r);
      tree.current?.addSeen(r);
    }
    bump();
    if (!updated.building) load(sel);
  }, [updated]); // eslint-disable-line react-hooks/exhaustive-deps

  // Frame what the person opened once it is drawn.
  const t = tree.current;
  const view = useMemo(
    () => (t ? layout({ tree: t, chain, sel, path, narrow: narrow, pinned: pinned.current }) : null),
    // `version` stands for every change inside the tree.
    [t, chain, sel, path, narrow, version], // eslint-disable-line react-hooks/exhaustive-deps
  );
  useEffect(() => {
    if (view && frameSeq) graph.current?.fit(view.frame, chain.length ? 70 : 50);
  }, [frameSeq]); // eslint-disable-line react-hooks/exhaustive-deps
  const firstFit = useRef(false);
  useEffect(() => {
    if (view && !firstFit.current) {
      firstFit.current = true;
      requestAnimationFrame(() => graph.current?.fit(view.frame, 50));
    }
  }, [view]);

  // ------------------------------------------------------------ words and classes
  const name = useCallback((key: string) => {
    const tr = tree.current;
    if (!tr) return key;
    if (key.startsWith("more:")) {
      const owner = key.slice(5);
      const shown = view?.at.get(key)?.more ?? Math.max(0, tr.total(owner) - MAXK);
      return `+${count(shown)} more`;
    }
    if (key === "docarea:.") return `${project} (root)`;
    return visible(tr.name(key));
  }, [project, view]);
  /** On the canvas a long name (a commit's subject) is cut; the outline and the inspector carry it whole. */
  const short = useCallback((key: string) => {
    const n = [...name(key)];
    return n.length > 30 && key !== sel ? `${n.slice(0, 29).join("")}…` : n.join("");
  }, [name, sel]);
  const prov = useCallback((key: string): Prov => {
    const n = tree.current?.get(key);
    return n ? provOf({ kind: n.kind, origin: n.origin, evidence: n.evidence, source: n.node?.source }) : "files";
  }, []);
  const isNew = useCallback((key: string) => {
    const tr = tree.current;
    const n = tr?.get(key);
    if (!tr || !n || n.level < 0) return false;
    const p = prov(key);
    return tr.added.has(key) || n.node?.added_session != null || p === "conv" || p === "model";
  }, [prov]);
  const passes = useCallback(
    (key: string) => {
      const n = tree.current?.get(key);
      if (!n || n.level < 0) return true;
      const p = prov(key);
      if (!filters[p === "you" ? "files" : p]) return false;
      return !onlyNew || isNew(key) || (tree.current?.children(key).some(isNew) ?? false);
    },
    [filters, onlyNew, prov, isNew],
  );

  const near = useMemo(() => new Set(sel && tree.current ? linksOf(tree.current, sel) : []), [sel, version]); // eslint-disable-line react-hooks/exhaustive-deps
  const classes = useCallback(
    (key: string) => {
      const tr = tree.current;
      const n = tr?.get(key);
      const p = view?.at.get(key);
      const c: string[] = [`k-${n?.kind ?? "more"}`, `p-${prov(key)}`];
      if (key === sel) c.push("sel");
      if (chain.includes(key)) c.push("open");
      const placedInChain = chain.includes(key) || !!p?.parent || !!p?.spine || !!p?.focus || !!p?.member;
      if (chain.length && !path && !placedInChain && !near.has(key)) c.push(chain.length > 2 ? "far" : "dim");
      if (n && n.level >= 0) {
        const pv = prov(key);
        if (!filters[pv === "you" ? "files" : pv]) c.push("off");
        if (onlyNew && !isNew(key)) c.push("old");
        if (isNew(key)) c.push("new");
      }
      return c.join(" ");
    },
    [chain, filters, isNew, near, onlyNew, path, prov, sel, view],
  );
  const sub = useCallback(
    (key: string) => {
      const tr = tree.current;
      const n = tr?.get(key);
      if (!tr || !n || n.kind !== "concept") return null;
      const members = n.loaded ? tr.total(key) : 0;
      return members ? `${count(members)} · ${count(n.size)} inside` : `${count(n.size)} inside`;
    },
    [version], // eslint-disable-line react-hooks/exhaustive-deps
  );
  const links = useCallback((key: string) => (tree.current ? linksOf(tree.current, key) : []), [version]); // eslint-disable-line react-hooks/exhaustive-deps

  // ------------------------------------------------------------ actions
  const collapse = useCallback(() => {
    const tr = tree.current;
    if (!tr) return false;
    if (path) {
      setPath(null);
      setFrameSeq((n) => n + 1);
      return true;
    }
    if (sel === null) return false;
    if (sel.startsWith("more:")) {
      select(sel.slice(5));
      return true;
    }
    if (chain[chain.length - 1] === sel) {
      setChain(chain.slice(0, -1));
      setFrameSeq((n) => n + 1);
      say(`${visible(tr.name(sel))} closed`);
      return true;
    }
    const p = tr.parent.get(sel);
    select(p ?? null);
    return true;
  }, [chain, path, sel, select]);

  const goBack = useCallback(() => {
    const h = hist.current;
    if (!h.back.length) return;
    h.fwd.push(sel);
    select(h.back.pop() ?? null, { record: false });
  }, [sel, select]);
  const goFwd = useCallback(() => {
    const h = hist.current;
    if (!h.fwd.length) return;
    h.back.push(sel);
    select(h.fwd.pop() ?? null, { record: false });
  }, [sel, select]);

  const sibling = useCallback(
    (d: number) => {
      const tr = tree.current;
      if (!tr) return;
      if (sel === null) return select(tr.concepts[0]!.key, { expand: false });
      const p = tr.parent.get(sel);
      const sib = p === undefined ? tr.concepts.map((c) => c.key) : tr.children(p);
      const i = sib.indexOf(sel);
      select(sib[(i + d + sib.length) % sib.length]!, { expand: false });
    },
    [sel, select],
  );

  const openLines = useCallback(
    (key: string, title: string) => {
      setTurnOpen(null);
      setSource({ title, shown: null, error: null });
      run(`show ${key}`).then(
        (reply) => setSource({ title, shown: parseShow(reply.data), error: null }),
        (e) => setSource({ title, shown: null, error: refusalText(e) }),
      );
    },
    [run],
  );

  const openSession = useCallback((session: string) => {
    openPage(null);
    if (session !== slot.getState().sessionId) void controller?.op({ type: "load_session", id: session });
  }, []);

  const askAbout = useCallback((key: string) => {
    const tr = tree.current;
    const n = tr?.get(key);
    if (!tr || !n) return;
    const where = n.evidence.path ? ` (${n.evidence.path}${n.evidence.start !== null ? `:${n.evidence.start}` : ""})` : "";
    const text = `About ${kindName(n.kind).toLowerCase()} ${n.label}${where} [${key}]: `;
    // The composer hears `hae:compose`; the saved draft keeps it if the chat's composer is not mounted yet.
    const session = slot.getState().sessionId;
    try {
      if (session) sessionStorage.setItem(`hae.draft.${session}`, text);
    } catch {
      // not kept
    }
    openPage(null);
    window.dispatchEvent(new CustomEvent("hae:compose", { detail: text }));
  }, []);

  const commitReject = useCallback(
    (key: string, id: number) => {
      run(`reject ${id}`).then(
        () => say(`Rejected ${visible(tree.current?.name(key) ?? key)}.`),
        (e) => {
          tree.current?.rejected.delete(key);
          bump();
          fail(e);
        },
      );
    },
    [fail, run],
  );
  const pending = useRef<{ key: string; id: number } | null>(null);
  const reject = useCallback(
    (key: string, gesture: Event) => {
      // Reject changes the store: a person's own click only (gesture.ts).
      if (!trustedOk(gesture)) return;
      const tr = tree.current;
      const n = tr?.get(key);
      if (!tr || tr.set.team || !n || n.id === null || n.origin !== "model") return;
      if (pending.current) commitReject(pending.current.key, pending.current.id);
      if (undoTimer.current) clearTimeout(undoTimer.current);
      tr.rejected.add(key);
      pending.current = { key, id: n.id };
      setUndo({ key, label: tr.name(key), id: n.id });
      // The store is told after the Undo window (Design §9.4: Reject with Undo for 6 s).
      undoTimer.current = setTimeout(() => {
        if (pending.current?.key === key) commitReject(key, n.id!);
        pending.current = null;
        setUndo(null);
      }, UNDO_MS);
      const p = tr.parent.get(key);
      select(p ?? null, { record: false });
      say(`Rejected ${visible(tr.name(key))}. Undo is available for 6 seconds.`);
      requestAnimationFrame(() => undoButton.current?.focus());
    },
    [commitReject, select],
  );
  const undoReject = () => {
    const u = undo;
    if (!u) return;
    if (undoTimer.current) clearTimeout(undoTimer.current);
    pending.current = null;
    tree.current?.rejected.delete(u.key);
    setUndo(null);
    say(`${visible(u.label)} is back.`);
    select(u.key);
  };
  // Leaving the page inside the window still rejects (the person did not undo).
  useEffect(
    () => () => {
      if (undoTimer.current) clearTimeout(undoTimer.current);
      const p = pending.current;
      const c = controller;
      if (p && c) void commandFor(c, "knowledge", `reject ${p.id}`).catch(() => {});
    },
    [],
  );

  const startPath = useCallback(() => {
    const tr = tree.current;
    if (tr?.set.team) return;
    if (!sel || !tr || !tr.openable(sel) || tr.isConcept(sel)) {
      say("Select a thing first, then find its path to another.");
      setError("Select a thing first, then find its path to another.");
      return;
    }
    setError(null);
    setPathFrom(sel);
    setQuery("");
    searchBox.current?.focus();
  }, [sel]);

  const showPath = useCallback(
    (from: string, to: string) => {
      const tr = tree.current;
      if (!tr) return;
      const mine = ++action.current;
      run(`path ${from} -> ${to}`).then((reply) => {
        if (mine !== action.current) return;
        const a = answerOf(reply);
        if (a?.kind !== "path") {
          setError(`No path between ${visible(tr.name(from))} and ${visible(tr.name(to))} within six links.`);
          return;
        }
        tr.add(a.from);
        for (const [r] of a.hops) tr.add(r);
        const nodes = [a.from.key, ...a.hops.map(([r]) => r.key)];
        const rels = a.hops.map(([, rel, fwd]) => relWords(rel, fwd));
        if (sel !== a.to.key) hist.current.back.push(sel);
        setSel(a.to.key);
        setChain([]);
        setPath({ nodes, rels });
        setFrameSeq((n) => n + 1);
        bump();
        say(`Path of ${rels.length} link${rels.length === 1 ? "" : "s"} from ${visible(tr.name(from))} to ${visible(tr.name(to))}`);
      }, fail);
    },
    [fail, run, sel],
  );

  // ------------------------------------------------------------ search
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<Ref[] | null>(null);
  const [active, setActive] = useState(0);
  const hitsFor = useRef("");
  useEffect(() => {
    const words = query.trim();
    if (!words) return setHits(null);
    const timer = setTimeout(() => {
      if (tree.current?.set.team) {
        setHits(localFind(tree.current, words));
        hitsFor.current = words;
        return setActive(0);
      }
      run(`find ${words}`).then((reply) => {
        const a = answerOf(reply);
        setHits(a?.kind === "found" ? a.hits.filter((h) => h.kind !== "span" && !tree.current?.rejected.has(h.key)) : []);
        hitsFor.current = words;
        setActive(0);
      }, fail);
    }, DEBOUNCE);
    return () => clearTimeout(timer);
  }, [query, run, fail]);
  const land = (r: Ref) => {
    tree.current?.add(r);
    setQuery("");
    setHits(null);
    canvasFocus();
    if (pathFrom) {
      const from = pathFrom;
      setPathFrom(null);
      return showPath(from, r.key);
    }
    select(r.key);
  };
  const canvasFocus = () => canvas.current?.querySelector<SVGSVGElement>(".kg-svg")?.focus();
  const onSearchKey = (e: KeyboardEvent<HTMLInputElement>) => {
    const n = hits?.length ?? 0;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (n) setActive((i) => Math.max(0, Math.min(n - 1, i + (e.key === "ArrowDown" ? 1 : -1))));
    } else if (e.key === "Enter") {
      e.preventDefault();
      const h = hits?.[active];
      if (h && hitsFor.current === query.trim()) land(h);
      else if (query.trim()) {
        // Enter before the results arrived: ask now and land on the first.
        const words = query.trim();
        if (tree.current?.set.team) {
          const first = localFind(tree.current, words)[0];
          return first ? land(first) : setHits([]);
        }
        run(`find ${words}`).then((reply) => {
          const a = answerOf(reply);
          const first = a?.kind === "found" ? a.hits.find((x) => x.kind !== "span" && !tree.current?.rejected.has(x.key)) : undefined;
          if (first) land(first);
          else setHits([]);
        }, fail);
      }
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setQuery("");
      setHits(null);
      setPathFrom(null);
      canvasFocus();
    }
  };

  // ------------------------------------------------------------ keys (§9.5)
  const onCanvasKey = (e: KeyboardEvent<SVGSVGElement>) => {
    if (e.altKey || e.metaKey || e.ctrlKey) return;
    const tr = tree.current;
    if (!tr) return;
    const k = e.key;
    if (k === "ArrowRight") sibling(1);
    else if (k === "ArrowLeft") sibling(-1);
    else if (k === "ArrowDown") {
      if (sel === null) select(tr.concepts[0]!.key, { expand: false });
      else {
        const first = tr.children(sel)[0];
        if (first) select(first, { expand: false });
        else if (tr.total(sel) > 0 || !tr.get(sel)?.loaded) {
          // Not loaded yet: open it, then step in.
          void loadKids(sel).then(() => {
            const f = tr.children(sel)[0];
            if (f) select(f, { expand: false });
          });
        }
      }
    } else if (k === "ArrowUp") {
      const p = sel ? tr.parent.get(sel) : undefined;
      if (p) select(p);
      else if (sel) select(null);
    } else if (k === "Enter" || k === " ") {
      if (sel === null) select(tr.concepts[0]!.key);
      else if (sel.startsWith("more:")) select(sel);
      else if (chain[chain.length - 1] === sel) collapse();
      else select(sel);
    } else if (k === "+" || k === "=") graph.current?.zoomBy(1.25);
    else if (k === "-") graph.current?.zoomBy(0.8);
    else if (k === "0") graph.current?.fit(view?.placed.map((p) => p.key) ?? [], 50);
    else if (k === "f" || k === "F") graph.current?.fit(view?.frame ?? [], 70);
    else if ((k === "o" || k === "O") && sel) {
      const n = tr.get(sel);
      if (n?.evidence.path) openLines(sel, linesTitle(n.evidence));
    } else return;
    e.preventDefault();
  };
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey) return;
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
    if (source && e.key === "Escape") {
      e.preventDefault();
      setSource(null);
      canvasFocus();
      return;
    }
    if (turnOpen && e.key === "Escape") {
      e.preventDefault();
      setTurnOpen(null);
      canvasFocus();
      return;
    }
    if (typing) return;
    if (e.key === "/") {
      e.preventDefault();
      searchBox.current?.focus();
    } else if ((e.key === "p" || e.key === "P") && !e.altKey) {
      e.preventDefault();
      startPath();
    } else if (e.key === "Escape") {
      if (collapse()) e.preventDefault();
    } else if (e.altKey && e.key === "ArrowLeft") {
      e.preventDefault();
      goBack();
    } else if (e.altKey && e.key === "ArrowRight") {
      e.preventDefault();
      goFwd();
    } else if (e.key === "[" && !(e.target instanceof Element && e.target.closest("[role=tree]"))) goBack();
    else if (e.key === "]" && !(e.target instanceof Element && e.target.closest("[role=tree]"))) goFwd();
  };

  // ------------------------------------------------------------ view
  const api: ExplorerApi | null = t
    ? {
        tree: t,
        version,
        sel,
        chain,
        select,
        load: (key) => void loadKids(key).then(bump, fail),
        page: (key) => {
          const tr = tree.current;
          const m = tr?.moreArgs(key);
          if (!tr || !m) return;
          const offset = tr.children(m.kind ? `deps:${m.owner}` : m.owner).length;
          run(`more ${m.owner} ${m.relation}${m.kind ? ` --kind ${m.kind}` : ""} --offset ${offset} --limit ${MAXK}`).then((reply) => {
            const a = answerOf(reply);
            if (a?.kind === "more") tr.applyMore(m.owner, a.group);
            bump();
          }, fail);
        },
        moreOf: async (key, relation, outgoing, offset) => {
          const a = answerOf(await run(`more ${tree.current?.set.team ? "--team " : ""}${key} ${relation}${outgoing ? "" : " --in"} --offset ${offset} --limit ${MAXK}`));
          if (a?.kind !== "more") return [];
          for (const r of a.group.nodes) tree.current?.add(r);
          return a.group.nodes;
        },
        openLines,
        openSession,
        startPath,
        askAbout,
        reject,
        name,
        prov,
        isNew,
        passes,
        path,
        project,
        team: !!t.set.team,
        run,
        reload: () => load(sel),
        openTurn: (session, n, total) => (setSource(null), setTurnOpen({ session, n, total: total ?? null })),
        forgotten: (s) => {
          setTurnOpen(null);
          say(s);
          load("conv:.");
        },
      }
    : null;

  const crumbs = sel && t ? [...t.ancestors(sel), sel] : [];
  const offCount = Object.values(filters).filter((v) => !v).length + (onlyNew ? 1 : 0);
  const legend = (
    <div className="legend" role="group" aria-label="Show what came from">
      <span className="cap">Came from</span>
      {(
        [
          ["files", "The files", ""],
          ["git", "Git", "p-git"],
          ["conv", "Conversations", "p-conv"],
          ["model", "The model", "p-model"],
        ] as const
      ).map(([p, label, dot]) => (
        <button key={p} type="button" className="toggle" aria-pressed={filters[p]} onClick={() => setFilters((f) => ({ ...f, [p]: !f[p] }))}>
          <span className={`dot ${dot}`} aria-hidden="true" />
          {label}
        </button>
      ))}
      <button type="button" className="toggle" aria-pressed={onlyNew} title="Only what your sessions added" onClick={() => setOnlyNew((v) => !v)}>
        Only from sessions
      </button>
    </div>
  );

  let body: ReactNode;
  if (!loaded) body = <p className="kg-empty">Loading the map…</p>;
  else if (!t || !view || !api) body = <p className="kg-empty">No knowledge map for this project yet.</p>;
  else
    body = (
      <div className="kg-body">
        <Outline api={api} />
        <div className="kg-stage" ref={canvas}>
          <KnowledgeGraph
            ref={graph}
            view={view}
            sel={sel}
            classes={classes}
            name={short}
            sub={sub}
            links={links}
            linkText={(n, rel) => `${count(n)} · ${relWords(rel, true)}`}
            reduced={reduced}
            label="Knowledge map. Arrows move between siblings, Down goes inside, Up goes out, Enter opens or closes, slash finds, P finds a path, Escape goes back."
            describedBy="kg-live"
            onPick={(key, double) => {
              const tr = tree.current;
              if (!tr) return;
              const n = tr.get(key);
              if (double) {
                if (n?.evidence.path) openLines(key, linesTitle(n.evidence));
                return;
              }
              if (key.startsWith("more:")) return select(key);
              if (sel === key && chain[chain.length - 1] === key) return collapse();
              select(key);
            }}
            onPin={(key, x, y) => pinned.current.set(key, { x, y })}
            onKeyDown={onCanvasKey}
          />
          <p className="kg-status" aria-hidden="true">
            {count(view.placed.length)} drawn of {count(t.stats.nodes)} in the store{updated?.building ? " · building the map…" : ""}
          </p>
          <div className="kg-keys" aria-hidden="true">
            <span>
              <kbd>←</kbd>
              <kbd>→</kbd> siblings
            </span>
            <span>
              <kbd>↓</kbd> inside
            </span>
            <span>
              <kbd>↑</kbd> out
            </span>
            <span>
              <kbd>↵</kbd> open
            </span>
            <span>
              <kbd>/</kbd> find
            </span>
            <span>
              <kbd>P</kbd> path
            </span>
            <span>
              <kbd>Esc</kbd> back
            </span>
          </div>
          <div className="kg-overlay">
            {!t?.set.team && !(narrow || compact) && legend}
            <div className="kg-zoom">
              <button type="button" aria-label="Zoom in" title="Zoom in (+)" onClick={() => graph.current?.zoomBy(1.25)}>
                +
              </button>
              <button type="button" aria-label="Zoom out" title="Zoom out (−)" onClick={() => graph.current?.zoomBy(0.8)}>
                −
              </button>
              <button type="button" aria-label="Fit the map (0)" title="Fit the map (0)" onClick={() => graph.current?.fit(view.placed.map((p) => p.key), 50)}>
                <Glyph d="M2 5V2h3M9 2h3v3M12 9v3H9M5 12H2V9" />
              </button>
            </div>
          </div>
          {source && <Source title={source.title} shown={source.shown} error={source.error} onClose={() => (setSource(null), canvasFocus())} />}
          {turnOpen && api && !source && <TurnReader api={api} session={turnOpen.session} n={turnOpen.n} total={turnOpen.total} onClose={() => (setTurnOpen(null), canvasFocus())} />}
          <p className="visually-hidden" id="kg-live" aria-live="polite">
            {said}
          </p>
        </div>
        <Inspector api={api} />
      </div>
    );

  return (
    <div className={`kg${noOutline ? " no-outline" : ""}${showMap ? " show-map" : ""}${compact ? " compact" : ""}`} onKeyDown={onKey}>
      <div className="kg-bar">
        <div className="kg-nav">
          <button type="button" aria-label="Back (Alt+Left)" title="Back (Alt+←)" disabled={!hist.current.back.length} onClick={goBack}>
            <Glyph d="M9 3 5 7l4 4" />
          </button>
          <button type="button" aria-label="Forward (Alt+Right)" title="Forward (Alt+→)" disabled={!hist.current.fwd.length} onClick={goFwd}>
            <Glyph d="m5 3 4 4-4 4" />
          </button>
        </div>
        <nav className="kg-crumbs" aria-label="Where you are">
          {path ? (
            <>
              <button type="button" className="crumb" onClick={() => select(null)}>
                Map
              </button>
              <span className="sep" aria-hidden="true">
                ›
              </span>
              <span className="crumb cur" aria-current="location">
                Path
              </span>
            </>
          ) : (
            <>
              {crumbs.length ? (
                <button type="button" className="crumb" onClick={() => select(null)}>
                  Map
                </button>
              ) : (
                <span className="crumb cur" aria-current="location">
                  Map
                </span>
              )}
              {crumbs.map((k) => (
                <span key={k} className="crumb-step">
                  <span className="sep" aria-hidden="true">
                    ›
                  </span>
                  {k === sel ? (
                    <span className="crumb cur" aria-current="location">
                      {name(k)}
                    </span>
                  ) : (
                    <button type="button" className="crumb" onClick={() => select(k)}>
                      {name(k)}
                    </button>
                  )}
                </span>
              ))}
            </>
          )}
        </nav>
        {!t?.set.team && (
          <>
            <button type="button" className="toggle kg-filter-btn" aria-expanded={sheet} aria-controls="kg-fsheet" onClick={() => setSheet((v) => !v)}>
              {offCount ? `Filter · ${offCount}` : "Filter"}
            </button>
            <button type="button" className="toggle" title="Path between two things (P)" aria-pressed={pathFrom !== null} onClick={startPath}>
              Path…
            </button>
          </>
        )}
        <div className="kg-find">
          <input
            ref={searchBox}
            type="text"
            role="combobox"
            aria-label={pathFrom && t ? `Path from ${visible(t.name(pathFrom))} to…` : "Find in the map"}
            aria-expanded={hits !== null}
            aria-controls="kg-results"
            aria-autocomplete="list"
            aria-activedescendant={hits?.length ? `kg-hit-${active}` : undefined}
            placeholder={pathFrom && t ? `Path from ${visible(t.name(pathFrom))} to…` : "Find in the map"}
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={onSearchKey}
          />
          <kbd aria-hidden="true">/</kbd>
          {hits !== null && (
            <div className="kg-results" id="kg-results" role="listbox" aria-label="Results">
              {hits.length ? (
                hits.map((h, i) => (
                  <div
                    key={`${h.key}-${i}`}
                    id={`kg-hit-${i}`}
                    role="option"
                    aria-selected={i === active}
                    className="hit-row"
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => land(h)}
                  >
                    <span className={`dot p-${provOf(h)}`} aria-hidden="true" />
                    <span className="hl">{visible(h.display ?? h.label)}</span>
                    <span className="hk">{kindName(h.kind)}</span>
                    <span className="hp">{visible(whereOf(h))}</span>
                  </div>
                ))
              ) : (
                <div className="none">
                  Nothing in the map matches “{visible(query.trim())}”. The search covers names, paths and text; it has no synonyms.
                </div>
              )}
            </div>
          )}
        </div>
        <button
          type="button"
          className="icon-btn kg-switch"
          aria-pressed={narrow ? showMap : !noOutline}
          aria-label={narrow ? (showMap ? "Show the outline" : "Show the map") : "Show the outline beside the map"}
          title={narrow ? (showMap ? "Outline" : "Map") : "Outline"}
          onClick={() => {
            if (narrow) setShowMap((v) => !v);
            else setNoOutline((v) => !v);
            requestAnimationFrame(() => view && graph.current?.fit(view.frame, 40));
          }}
        >
          <Glyph d="M2 3h10M4 7h8M4 11h8M2 7h0M2 11h0" />
        </button>
      </div>
      {sheet && (narrow || compact) && (
        <div className="kg-fsheet" id="kg-fsheet">
          {(narrow || compact) && legend}
        </div>
      )}
      {error && (
        <p className="kg-error" role="alert">
          {visible(error)}
        </p>
      )}
      {map?.expired ? (
        <div className="kg-expired">
          <span>
            {count(map.expired)} expired {map.expired === 1 ? "entry" : "entries"}, deleted on their own 90 days after they expired.
          </span>
          {purging ? (
            <span role="group" aria-label="Delete the expired entries">
              Delete them now? They leave the store and its history.{" "}
              <button type="button" className="btn btn-ghost btn-sm" onClick={() => setPurging(false)}>
                Keep them
              </button>
              <button type="button" className="btn btn-danger btn-sm" onClick={(e) => trustedOk(e.nativeEvent) && purge()}>
                Delete
              </button>
            </span>
          ) : (
            <button type="button" className="btn btn-ghost btn-sm" aria-expanded={false} onClick={() => setPurging(true)}>
              Delete…
            </button>
          )}
        </div>
      ) : (
        purged && (
          <p className="kg-expired" role="status">
            {visible(purged)}
          </p>
        )
      )}
      {body}
      {undo && (
        <div className="kg-undo" role="status">
          <span>Rejected “{visible(undo.label)}”. It leaves the map and every answer.</span>
          <button type="button" ref={undoButton} className="btn btn-secondary btn-sm" onClick={undoReject}>
            Undo
          </button>
        </div>
      )}
    </div>
  );
}

/** The keys a node is connected to through what its `open` answered (not its structure). */
/** The team map's search: what the page has loaded, by name (the team store's `find` is not on the wire). */
function localFind(tree: KnowledgeTree, words: string): Ref[] {
  const w = words.toLowerCase();
  return [...tree.nodes.values()]
    .filter((n) => n.level >= 0 && !tree.local.has(n.key) && (n.label.toLowerCase().includes(w) || n.key.toLowerCase().includes(w)))
    .slice(0, 20)
    .map((n) => ({ id: n.id ?? 0, key: n.key, kind: n.kind, label: n.label, display: n.display, origin: n.origin, evidence: n.evidence, score: 1 }));
}

export function linksOf(tree: KnowledgeTree, key: string): string[] {
  const n = tree.get(key);
  const out: string[] = [];
  for (const g of n?.opened?.groups ?? []) {
    if (g.relation === "contains" || g.relation === "defines") continue;
    for (const r of g.nodes) out.push(r.key);
  }
  for (const [a, b] of tree.mapLinks) {
    if (a === key) out.push(b);
    else if (b === key) out.push(a);
  }
  return out;
}

export function linesTitle(e: { path: string | null; start: number | null; end: number | null }): string {
  return `${e.path ?? ""}${e.start !== null ? `:${e.start}${e.end !== null && e.end !== e.start ? `–${e.end}` : ""}` : ""}`;
}

function whereOf(r: Ref): string {
  const e = r.evidence;
  if (e.path) return linesTitle(e);
  if (e.commit) return `commit ${e.commit.slice(0, 7)}`;
  if (e.session) return `session ${e.session}${e.turn !== null ? `, turn ${e.turn}` : ""}`;
  return r.key.replace(/^[a-z_]+:/, "");
}

/** A 14 px stroke glyph (the explorer's own arrows; Icon.tsx has no right arrow or fit). */
function Glyph({ d }: { d: string }) {
  return (
    <svg className="glyph" width="14" height="14" viewBox="0 0 14 14" aria-hidden="true" focusable="false">
      <path d={d} />
    </svg>
  );
}

export { moreKey };
