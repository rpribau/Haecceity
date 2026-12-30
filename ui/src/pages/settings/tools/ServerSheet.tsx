// A server's sheet (SETTINGS-UI.md §9.4, the approved mock's screen 11, ST6m): what it is (its program or its address,
// a fact: a server's address or program is never changed in place, the host refuses it), its state, the tools it
// offers (All · Only these · All but these), whether a chat stops when it cannot start, how long to wait for it and its
// longest result, and Remove. Each row is the host's row of `mcp.<name>.<field>`, drawn by the generic Row with its
// control (a direct change). A server that is not the person's own (a project's, a plugin's) is shown, not changed.
// What it needs to sign in is typed there once (ST7a, Secrets.tsx); signing in to the service behind it is
// the row Sign in (ST7b, signin/SignIn.tsx).
import { useEffect, useRef, useState } from "react";
import "./tools.css";
import type { JsonValue, McpStatus, SettingRow } from "../../../gen";
import { slot, useStore } from "../../../state/store";
import { controller } from "../../../start";
import { visible } from "../../../text/visible";
import { liveStatus, mcpWords } from "../Connections";
import { loadSettings, settingsData, type McpRow, type SettingsData } from "../data";
import { ORIGIN_WORDS, Row, wordsFor, type ControlEnv } from "../Row";
import { change, notes, type Note } from "../save";
import type { RowDef } from "../sections";
import { SignIn, signIn as flows, targetOf } from "../signin/SignIn";
import { Secrets } from "./Secrets";
import { entryRow, fieldRow, openServers, ownServer, serverOrigin, serverView } from "./servers";

const listOf = (v: JsonValue | undefined): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);

type Mode = "all" | "only" | "but";
const MODES: [Mode, string][] = [
  ["all", "All"],
  ["only", "Only these"],
  ["but", "All but these"],
];

/** Tools it offers: `include` (Only these) or `exclude` (All but these), one change set of both. */
function ToolsOffered({ data, name, tools, env, blocked }: { data: SettingsData; name: string; tools: string[]; env: ControlEnv; blocked: string | null }) {
  const inc = fieldRow(data, name, "include");
  const exc = fieldRow(data, name, "exclude");
  const was: [Mode, string[]] = listOf(inc?.value).length ? ["only", listOf(inc?.value)] : listOf(exc?.value).length ? ["but", listOf(exc?.value)] : ["all", []];
  const [mode, setMode] = useState<Mode>(was[0]);
  const [picked, setPicked] = useState<string[]>(was[1]);
  const [problem, setProblem] = useState<string | null>(null);
  const key = JSON.stringify(was);
  useEffect(() => {
    setMode(was[0]);
    setPicked(was[1]);
  }, [key]);
  if (!inc || !exc) return <span className="sval">All</span>;
  const all = [...new Set([...tools, ...listOf(inc.value), ...listOf(exc.value)])];
  const changed = mode !== was[0] || JSON.stringify([...picked].sort()) !== JSON.stringify([...was[1]].sort());
  const save = (e: { isTrusted: boolean }) => {
    if (mode !== "all" && !picked.length) return setProblem("Choose at least one tool.");
    setProblem(null);
    // Each list is written only when it moves: removing an absent key is no change.
    const set = (row: SettingRow, v: string[]) => (v.length ? { row, value: v } : { row });
    const want = { include: mode === "only" ? picked : [], exclude: mode === "but" ? picked : [] };
    const changes = [
      ...(JSON.stringify(listOf(inc.value)) !== JSON.stringify(want.include) ? [set(inc, want.include)] : []),
      ...(JSON.stringify(listOf(exc.value)) !== JSON.stringify(want.exclude) ? [set(exc, want.exclude)] : []),
    ];
    if (changes.length) void change(changes, e, { from: "connections", ...wordsFor(env) });
  };
  return (
    <div className="st-stack">
      <div className="seg st-seg" role="radiogroup" aria-label="Tools it offers">
        {MODES.map(([m, w]) => (
          <button key={m} type="button" role="radio" aria-checked={mode === m} disabled={!!blocked} onClick={() => setMode(m)}>
            {w}
          </button>
        ))}
      </div>
      {mode !== "all" &&
        (all.length ? (
          <ul className="st-checks" aria-label={mode === "only" ? "The tools it offers" : "The tools it does not offer"}>
            {all.map((t) => (
              <li key={t}>
                <label>
                  <input type="checkbox" checked={picked.includes(t)} onChange={(e) => setPicked(e.target.checked ? [...picked, t] : picked.filter((x) => x !== t))} />
                  <span className="mono">{visible(t)}</span>
                </label>
              </li>
            ))}
          </ul>
        ) : (
          <p className="fine2">It has not said which tools it has yet: connect it in a chat first.</p>
        ))}
      {problem && (
        <p className="swarn" role="alert">
          {problem}
        </p>
      )}
      {changed && (
        <button type="button" className="btn btn-secondary btn-sm st-self" disabled={!!blocked} onClick={(e) => save(e.nativeEvent)}>
          Save
        </button>
      )}
    </div>
  );
}

const ROWS: { field: string; def: RowDef }[] = [
  { field: "required", def: { id: "srv-required", label: "Stop the chat when it cannot start", meaning: "Off: the chat goes on without its tools.", key: "mcp.*.required" } },
  { field: "prompts", def: { id: "srv-prompts", label: "Prompts", meaning: "Offer this server's prompts as commands.", key: "mcp.*.prompts" } },
  { field: "resources", def: { id: "srv-resources", label: "Resources", meaning: "Offer this server's resources.", key: "mcp.*.resources" } },
  { field: "startup_timeout_ms", def: { id: "srv-wait-start", label: "Wait to start", meaning: "How long a chat waits for it to start.", key: "mcp.*.startup_timeout_ms", more: true } },
  { field: "tool_timeout_ms", def: { id: "srv-wait-tool", label: "Wait for a tool", meaning: "How long one of its tools may take.", key: "mcp.*.tool_timeout_ms", more: true } },
  { field: "max_output_chars", def: { id: "srv-longest", label: "Longest result", meaning: "A longer result is cut, and the agent is told.", key: "mcp.*.max_output_chars", none: "The general limit", more: true } },
  // The old name of the two waits above: said only when a file still holds it.
  { field: "timeout_ms", def: { id: "srv-wait-old", label: "Wait (older setting)", meaning: "", key: "mcp.*.timeout_ms", more: true } },
];

/** What the server's sign-in registers as (folded: most servers need none of it). */
const SIGN_IN: typeof ROWS = [
  { field: "oauth.client_id", def: { id: "srv-oauth", label: "App id", meaning: "The app the sign-in registers as.", key: "mcp.*.oauth.client_id", none: "Automatic" } },
  { field: "oauth.client_metadata_url", def: { id: "srv-oauth-meta", label: "App description address", meaning: "Where the app's description is published.", key: "mcp.*.oauth.client_metadata_url" } },
  { field: "oauth.callback_port", def: { id: "srv-oauth-port", label: "Port the sign-in comes back to", meaning: "A port of this computer.", key: "mcp.*.oauth.callback_port", none: "A free port" } },
  { field: "oauth.scope", def: { id: "srv-oauth-scope", label: "Permissions it asks for", meaning: "", key: "mcp.*.oauth.scope", none: "What the server asks for" } },
];

export function ServerSheet({ env, blocked }: { env: ControlEnv; blocked: string | null }) {
  const data = useStore(settingsData, (s) => s);
  const name = useStore(serverView, (s) => s.name) ?? "";
  const live = useStore(slot, (s) => s.mcp);
  const h = useRef<HTMLHeadingElement>(null);
  useEffect(() => h.current?.focus({ preventScroll: true }), [name]);
  const removedNote = useStore(notes, (n) => n[`mcp.${name}`]);
  // The note there was when Remove was pressed (adding the server left one) is not the answer to it (T135-002).
  const [asked, setAsked] = useState<{ name: string; was: Note | undefined } | null>(null);
  const answer = asked?.name === name && removedNote !== asked.was ? removedNote : undefined;
  useEffect(() => {
    if (answer?.kind !== "saved") return;
    serverView.setState((s) => ({ ...s, screen: null, name: null, removed: [...s.removed, name] }));
    if (controller) void loadSettings(controller);
  }, [answer]);
  const listed: McpRow | undefined = data.mcp?.find((r) => r.server === name);
  const type = fieldRow(data, name, "type")?.value ?? (listed?.type === "local" ? "local" : "remote");
  const program = type === "local";
  const status: McpStatus | null = listed ? liveStatus(live, listed) : null;
  const [, word] = listed ? mcpWords(status, listed.auth) : ["", "Starts in your next chat"];
  const flow = useStore(flows, (s) => s.flow);
  const target = targetOf(data, "mcp", name);
  // Asked for, kept, running, or not known yet (no chat has started it).
  const asks = status?.type === "needs_auth" || listed?.auth === "needs_sign_in";
  const signIn = !program && (asks || (!!target && (target.held !== "none" || !listed)) || (flow?.what === "mcp" && flow.id === name));
  const own = ownServer(data, name);
  const what = program ? listOf(fieldRow(data, name, "command")?.value).join(" ") : String(fieldRow(data, name, "url")?.value ?? "");
  const facts: RowDef[] = [{ id: "srv-what", label: program ? "The program" : "Its address", meaning: program ? "Started on this computer when a chat starts." : "" }];
  const rowFor = ({ field, def }: (typeof ROWS)[number]) => {
    const host = fieldRow(data, name, field);
    if (!host || (field === "timeout_ms" && (host.value === null || host.value === undefined))) return null;
    const ro = own ? undefined : <span className="sval">{wordsFor(env).words(host, host.value)}</span>;
    return <Row key={def.id} id={`set-connections-${def.id}`} section="connections" row={def} host={host} env={env} blocked={blocked} value={ro} />;
  };
  const needs = fieldRow(data, name, program ? "environment" : "headers");
  const from = ORIGIN_WORDS[serverOrigin(data, name) ?? "project"];
  const remove = (e: { isTrusted: boolean }) => {
    setAsked({ name, was: notes.getState()[`mcp.${name}`] });
    void change([{ row: entryRow(data, name) }], e, { from: "connections", ...wordsFor(env) });
  };
  return (
    <>
      <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={() => openServers(null)}>
        ‹ Connections
      </button>
      <h2 id="set-h" ref={h} tabIndex={-1}>
        {visible(name)}
      </h2>
      <p className="lede">
        {word} · {program ? "a program on this computer" : "a server at an address"}
        {!own && ` · ${from.charAt(0).toLowerCase()}${from.slice(1)}, so it is not changed here`}
      </p>
      <Row id="set-connections-srv-what" section="connections" row={facts[0]!} env={env} blocked={blocked} value={<code className="sval">{visible(what)}</code>} />
      {signIn && (
        <Row
          id="set-connections-srv-signin"
          section="connections"
          row={{ id: "srv-signin", label: "Sign in", meaning: asks || listed ? "This server asks you to sign in to the service behind it." : "If this server asks you to sign in to the service behind it, do it here." }}
          env={env}
          blocked={blocked}
          value={<SignIn what="mcp" id={name} />}
        />
      )}
      {needs && (
        <Row
          id="set-connections-srv-needs"
          section="connections"
          row={{ id: "srv-needs", label: "What it needs to sign in", meaning: own ? "Values this server needs, such as a token. Each is typed once and kept as a secret, never shown again." : "Values this server needs, such as a token." }}
          env={env}
          blocked={blocked}
          value={own ? undefined : <span className="sval">{listOf(needs.value).map(visible).join(", ") || "Nothing"}</span>}
          extra={own && <Secrets row={needs} server={name} blocked={blocked} />}
        />
      )}
      {fieldRow(data, name, "include") && (
        <Row
          id="set-connections-srv-tools"
          section="connections"
          row={{ id: "srv-tools", label: "Tools it offers", meaning: listed?.tools.length ? `${listed.tools.length} ${listed.tools.length === 1 ? "tool" : "tools"}.` : "" }}
          env={env}
          blocked={blocked}
          value={own ? <ToolsOffered data={data} name={name} tools={listed?.tools ?? []} env={env} blocked={blocked} /> : <span className="sval">{listOf(fieldRow(data, name, "include")?.value).map(visible).join(", ") || "All"}</span>}
        />
      )}
      {ROWS.filter((r) => !r.def.more).map(rowFor)}
      <details className="st-more">
        <summary>More</summary>
        {ROWS.filter((r) => r.def.more).map(rowFor)}
      </details>
      {!program && fieldRow(data, name, "oauth.client_id") && (
        <details className="st-more">
          <summary>How the sign-in registers</summary>
          {SIGN_IN.map(rowFor)}
        </details>
      )}
      {own && (
        <div className="detail-actions">
          <button type="button" className="btn btn-danger btn-sm" disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => remove(e.nativeEvent)}>
            Remove {visible(name)}
          </button>
        </div>
      )}
      {answer?.kind === "refused" && (
        <p className="page-error" role="alert">
          {visible(answer.text)}
        </p>
      )}
    </>
  );
}
