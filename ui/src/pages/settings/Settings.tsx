// Settings (SETTINGS-UI.md §9, the approved mock docs/design/ui-mock-3/settings/): every setting Haecceity has, grouped
// by what a person is doing, each row with a control drawn from the host's `settings/get` (Row.tsx). Left: "Find a
// setting", then the sections in their groups (the mock's P1: six folded under "More settings"), Overview first with
// the count of what needs the person. Right: the file's state when it stops a save, the section's title and line, its
// rows (the rest under "More"); a confirmed change replaces the body with the host's confirmation (Confirm.tsx).
// Narrow: the section list is the home; a section opens full width with "‹ Settings" back.
import { nameOf } from "../../state/models";
import "../pages.css";
import "./settings.css";
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { app, commandFor, levelWord } from "../../state/app";
import { openPage, refusalText, type SettingsTab } from "../../state/dialogs";
import { connection, slot, useStore } from "../../state/store";
import { controller } from "../../start";
import { setTheme, useTheme, type ThemeChoice } from "../../theme";
import { visible, visibleLines } from "../../text/visible";
import { inApp } from "../../wire/app";
import { trustWaiting } from "../../state/slot";
import { catalogView } from "../../state/catalog";
import { DOCS, Running, Updates } from "./About";
import { Catalog } from "./catalog/Catalog";
import { Confirm } from "./Confirm";
import { AddServer, Connections } from "./Connections";
import { AddServerSheet } from "./tools/AddServer";
import { ServerSheet } from "./tools/ServerSheet";
import { serverView } from "./tools/servers";
import { hostRowOf, loadSettings, reloadHost, settingOf, settingsData, type SettingsData } from "./data";
import { blockedBy, FileBanner } from "./FileState";
import { namingNote, Store } from "./Knowledge";
import { Layers } from "./Layers";
import { needsYou, Overview } from "./Overview";
import { Rules } from "./Permissions";
import { missingKeys, Providers } from "./Providers";
import { MODE_NAMES, Row, wordsFor, type ControlEnv } from "./Row";
import { pending } from "./save";
import { findSettings, openSetting, settingsLanding } from "./search";
import { GROUPS, rowDomId, SECTIONS, sectionOf, type RowDef } from "./sections";
import { Extensions, Skills } from "./Skills";
import { ForgeSheet, forgeView } from "./team/Forges";

const THEMES: [ThemeChoice, string][] = [
  ["system", "System"],
  ["light", "Light"],
  ["dark", "Dark"],
];

function Theme() {
  const { choice } = useTheme();
  return (
    <div className="seg" role="radiogroup" aria-label="Theme">
      {THEMES.map(([value, word]) => (
        <button key={value} type="button" role="radio" aria-checked={choice === value} onClick={() => setTheme(value)}>
          {word}
        </button>
      ))}
    </div>
  );
}

/** A command whose reply the row shows (`/export`, `/doctor`). */
function RunCommand({ name, label }: { name: string; label: string }) {
  const [reply, setReply] = useState<{ text: string; error: boolean } | null>(null);
  const run = () => {
    if (!controller) return;
    commandFor(controller, name).then(
      (r) => setReply({ text: r.text, error: r.is_error }),
      (e) => setReply({ text: refusalText(e), error: true }),
    );
  };
  return (
    <>
      <button type="button" className="btn btn-secondary btn-sm" onClick={(e) => trustedOk(e.nativeEvent) && run()}>
        {label}
      </button>
      {reply && (
        <pre className={`row-pre run-reply${reply.error ? " swarn" : ""}`} role="status">
          {visibleLines(reply.text)}
        </pre>
      )}
    </>
  );
}

const toComposer = (panel: "model" | "mode") => {
  openPage(null);
  app.setState({ panel });
};

/** What a row shows besides its control: the blocks of each section, and the facts of rows with no key. */
function parts(row: RowDef, data: SettingsData, reload: () => void): { value?: ReactNode; extra?: ReactNode; important?: ReactNode; warn?: string | null } {
  const s = slot.getState();
  const ui = app.getState();
  const config = data.config;
  const names = (prefix: string) => (config?.settings ?? []).filter((x) => x.key.startsWith(prefix)).map((x) => x.key.slice(prefix.length));
  const list = (prefix: string) => <span className="sval">{visible(names(prefix).join(", ") || "None")}</span>;
  switch (row.id) {
    case "chat-model": {
      const level = s.settings && levelWord({ thinking: s.settings.thinking, budget: s.settings.reasoning_budget });
      return {
        value: (
          <>
            <span className="sval">{s.settings ? `${nameOf(ui.models, s.settings.model)} · thinking ${level}` : "No chat open"}</span>
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => toComposer("model")}>
              Change in the chat
            </button>
          </>
        ),
      };
    }
    case "chat-mode":
      return {
        value: (
          <>
            <span className="sval">{s.mode ? MODE_NAMES[s.mode] : "No chat open"}</span>
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => toComposer("mode")}>
              Change in the chat
            </button>
          </>
        ),
      };
    case "fallback_models": {
      const missing = missingKeys(data).filter((m) => m.uses.some((u) => u.startsWith("fallback")));
      return { warn: missing.length ? missing.map((m) => `${m.id} has no key yet, so this fallback cannot run.`).join(" ") : null };
    }
    case "models":
      return { value: list("models.") };
    case "agents":
      return { value: <span className="sval">{visible(ui.agents.map((a) => a.name).join(", ") || names("agent.").join(", ") || "None")}</span> };
    case "commands":
      return { value: list("command.") };
    case "providers":
      return { extra: <Providers data={data} /> };
    case "yolo":
      return { value: <span className="sval">{ui.yoloAllowed ? "Can be turned on in a chat" : "Off"}</span> };
    case "floor":
      return { value: <span className="sval">{data.permissions ? `${data.permissions.floor.length} rules` : ""}</span> };
    case "permission": {
      const p = data.permissions;
      if (!p) return {};
      return {
        extra: (
          <>
            <Rules rules={p.rules} label="Your rules" />
            {p.agentRules.length > 0 && (
              <>
                <h3 className="sub3">Rules of the agent {visible(p.agent ?? "")}</h3>
                <Rules rules={p.agentRules} label={`Rules of the agent ${p.agent ?? ""}`} />
              </>
            )}
          </>
        ),
      };
    }
    case "servers":
      return { extra: <Connections servers={data.mcp} onChanged={reload} /> };
    case "mcp-add":
      return { value: <AddServer /> };
    case "skills":
      return { extra: <Skills skills={data.skills} waiting={s.trust.filter((e) => e.item.kind === "skill" && e.status === "pending")} onChanged={reload} /> };
    case "skills-install":
      return { value: <span className="soon-tag">Not in this page yet</span> };
    case "plugins.disabled":
      return { extra: config && <Extensions items={config.extensions} kind="plugin" label="Plugins" /> };
    case "lsp.servers":
      return { value: list("lsp.servers."), extra: config && <Extensions items={config.extensions} kind="lsp" label="Language servers" /> };
    case "hooks":
      return { value: list("hooks."), extra: config && <Extensions items={config.extensions} kind="hook" label="Hooks" /> };
    case "web-sources":
      return { value: list("web.sources.") };
    case "instruction-files":
      return {
        extra: (
          <>
            {data.memoryFiles !== null && <pre className="row-pre memory-files">{visibleLines(data.memoryFiles)}</pre>}
            {data.memoryPending > 0 && (
              <p className="swarn">
                {data.memoryPending} memory {data.memoryPending === 1 ? "write waits" : "writes wait"} for your approval.{" "}
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => openPage("review")}>
                  Review
                </button>
              </p>
            )}
          </>
        ),
      };
    case "store":
      return { extra: <Store knowledge={data.knowledge} error={data.errors.knowledge} onChanged={reload} /> };
    case "knowledge.model.mode": {
      const note = namingNote(data.knowledge, (hostRowOf(data, "knowledge.model.mode") ?? settingOf(data, "knowledge.model.mode"))?.value);
      return { important: note && visible(note) };
    }
    case "knowledge.model.max_tokens_per_turn": {
      const b = data.knowledge?.budget;
      const t = data.knowledge?.tier;
      return { important: b ? `This session: ${b.tokens.toLocaleString("en-US")} tokens in ${b.calls} ${b.calls === 1 ? "call" : "calls"}${t?.rejected_items ? `; ${t.rejected_items} rejected` : ""}.` : undefined };
    }
    case "theme":
      return { value: <Theme /> };
    case "address":
      return { value: <span className="sval mono">{location.origin}</span> };
    case "export":
      return { value: <RunCommand name="export" label="Export" /> };
    case "version":
      return { extra: <Running /> };
    case "updates":
      return { extra: <div className="about-updates"><Updates /></div> };
    case "doctor":
      return { value: <RunCommand name="doctor" label="Check the setup" /> };
    case "documentation":
      return {
        value: (
          // In the app the window hands a new window's address to the system's opener (DA2a) and stays where it is.
          <a className="btn btn-secondary btn-sm" href={DOCS} target="_blank" rel="noopener noreferrer">
            Documentation
          </a>
        ),
      };
    default:
      return {};
  }
}

/** The rail: the groups in order; "More settings" folds and opens by itself when one of its sections is current. */
function Nav({ tab, go, needs }: { tab: SettingsTab; go: (id: SettingsTab) => void; needs: number }) {
  const item = (id: SettingsTab, title: string) => (
    <button key={id} type="button" className="snav-i" aria-current={tab === id ? "page" : undefined} onClick={() => go(id)}>
      {title}
      {id === "overview" && needs > 0 && (
        <span className="count">
          {needs}
          <span className="visually-hidden"> {needs === 1 ? "needs" : "need"} you</span>
        </span>
      )}
    </button>
  );
  return (
    <nav aria-label="Settings">
      {item("overview", "Overview")}
      {GROUPS.map((g) => {
        const items = SECTIONS.filter((s) => s.group === g);
        const gid = `snav-${g.replace(/\W+/g, "-")}`;
        if (g === "More settings") {
          return (
            <details key={g} className="st-more-nav" open={items.some((s) => s.id === tab) || undefined}>
              <summary className="snav-g">More settings</summary>
              {items.map((s) => item(s.id, s.title))}
            </details>
          );
        }
        return (
          <div key={g} role="group" aria-labelledby={gid}>
            <div className="snav-g" id={gid}>
              {g}
            </div>
            {items.map((s) => item(s.id, s.title))}
          </div>
        );
      })}
    </nav>
  );
}

export function Settings({ tab }: { tab: SettingsTab }) {
  const data = useStore(settingsData, (s) => s);
  const live = useStore(slot, (s) => s.mcp);
  const trust = useStore(slot, (s) => s.trust);
  const waiting = useStore(slot, trustWaiting);
  const ready = useStore(connection, (s) => s.status === "ready");
  const models = useStore(app, (s) => s.models);
  const agents = useStore(app, (s) => s.agents);
  const rev = useStore(app, (s) => s.settingsRev);
  const connects = useStore(app, (s) => s.connects); // also a reconnect too quick to be seen in `ready`
  const sheet = useStore(pending, (p) => p.current);
  useStore(slot, (s) => s.settings); // the chat's model and mode rows follow the chat
  useStore(slot, (s) => s.mode);
  const landing = useStore(settingsLanding, (s) => s);
  const catalog = useStore(catalogView, (s) => s.screen !== null);
  const forgeScreen = useStore(forgeView, (s) => s.screen !== null);
  const servers = useStore(serverView, (s) => s.screen); // ST6m: a server's sheet, Add a server
  const [query, setQuery] = useState("");
  const [flash, setFlash] = useState<string | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const reload = () => controller && void loadSettings(controller);
  // T53-002: New chat or a switch changes the slot under an open Settings: load again from the chat that is open.
  const slotId = useStore(slot, (s) => s.slot);
  useEffect(() => {
    if (!ready) return;
    reload();
    void controller?.refreshModels();
  }, [ready, slotId, connects]);
  // §7.3: read the file again when the window comes back and when another window wrote (no file watcher).
  useEffect(() => {
    if (ready && rev) void (controller && reloadHost(controller));
  }, [rev]);
  useEffect(() => {
    const back = () => ready && controller && void reloadHost(controller);
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  }, [ready]);
  // Land on a row: scroll it into view, give it the focus and highlight it for a moment.
  useEffect(() => {
    if (!landing.row || landing.section !== tab) return;
    const id = rowDomId(tab, landing.row);
    const el = document.getElementById(id);
    if (!el) return;
    settingsLanding.setState({ section: null, row: null });
    el.closest("details")?.setAttribute("open", "");
    el.scrollIntoView?.({ block: "center" });
    el.focus({ preventScroll: true });
    setFlash(id);
    const t = setTimeout(() => setFlash(null), 1600);
    return () => clearTimeout(t);
  }, [landing, tab, data.loaded]);
  // After a confirmation closes, focus goes back to the section's heading.
  const hadSheet = useRef(false);
  useEffect(() => {
    if (hadSheet.current && !sheet) heading.current?.focus({ preventScroll: true });
    hadSheet.current = !!sheet;
  }, [sheet]);

  const section = sectionOf(tab);
  const needs = needsYou(data, live, waiting + data.memoryPending);
  const env: ControlEnv = { models, agents };
  const ctx = wordsFor(env);
  const blocked = blockedBy(data.host?.file);
  const go = (id: SettingsTab, land?: string) => {
    setQuery("");
    if (land) return openSetting(id, land);
    openPage("settings", id);
    requestAnimationFrame(() => heading.current?.focus({ preventScroll: true }));
  };
  const hits = findSettings(query);
  const onFind = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Escape" && query) {
      e.preventDefault(); // Esc clears the search before it leaves Settings
      setQuery("");
    } else if (e.key === "Enter" && hits[0]) {
      e.preventDefault();
      setQuery("");
      openSetting(hits[0].section, hits[0].row.id);
    }
  };
  const errors = Object.entries(data.errors).filter(([, t]) => t);
  const q = query.toLowerCase();
  const drawRow = (row: RowDef) => {
    const id = rowDomId(section.id, row.id);
    const { value, extra, important, warn } = parts(row, data, reload);
    if (row.block && ["providers", "servers", "skills", "store", "layers", "running"].includes(row.block)) {
      return (
        <div key={row.id} id={id} className={`sblock${flash === id ? " flash" : ""}`} tabIndex={-1}>
          {row.block === "layers" ? <Layers config={data.config} file={data.host?.file} notes={data.host?.notes} /> : extra}
        </div>
      );
    }
    // ST6d: the forges are a list of entries with their own control, drawn full width (the mock's screen 16).
    if (row.id === "forges" && row.control) {
      const Own = row.control;
      return (
        <div key={row.id} id={id} className={`sblock${flash === id ? " flash" : ""}`} tabIndex={-1}>
          <Own section={section.id} row={row} host={undefined} env={env} blocked={blocked} />
        </div>
      );
    }
    const host = row.key ? hostRowOf(data, row.key) : undefined;
    const legacy = row.key && !host ? settingOf(data, row.key) : undefined;
    return <Row key={row.id} id={id} section={section.id} row={row} host={host} legacy={legacy} env={env} blocked={blocked} value={value} extra={extra} important={important} warn={warn} flash={flash === id} />;
  };
  const inSight = section.rows.filter((r) => !r.more);
  const folded = section.rows.filter((r) => r.more);
  // P2: the section says "new chats" once, when a row it offers applies then; the other rows say their own time.
  const forNewChats = section.rows.some((r) => {
    const h = r.key ? hostRowOf(data, r.key) : undefined;
    return h?.applies === "next_chat" && h.page && h.class !== "never";
  });
  return (
    <div className={`set${tab !== "overview" ? " in-section" : ""}`}>
      <aside className="snav" aria-label="Settings sections">
        <label className="visually-hidden" htmlFor="set-find">
          Find a setting
        </label>
        <input id="set-find" className="field sfind" type="search" placeholder="Find a setting" autoComplete="off" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={onFind} />
        {query ? (
          <div className="snav-res" role="list" aria-label="Settings found">
            {hits.length ? (
              hits.slice(0, 30).map((h) => (
                <div role="listitem" key={`${h.section}-${h.row.id}`}>
                  <button type="button" className="srch" onClick={() => (setQuery(""), openSetting(h.section, h.row.id))}>
                    <b>{h.row.label}</b>
                    <span>
                      {h.sectionTitle}
                      {h.row.key && h.row.key.includes(q) && !h.row.label.toLowerCase().includes(q) && (
                        <>
                          {" "}
                          · <code>{h.row.key}</code>
                        </>
                      )}
                    </span>
                  </button>
                </div>
              ))
            ) : (
              <p className="fine2">No setting matches “{visible(query)}”. Try another word: “key”, “model”, “ask”, “theme”.</p>
            )}
          </div>
        ) : (
          <Nav tab={tab} go={go} needs={needs.length} />
        )}
      </aside>
      <section className="sbody" aria-labelledby={sheet ? "st-conf-h" : "set-h"}>
        {tab === "connections" && catalog ? (
          <Catalog />
        ) : sheet ? (
          <Confirm backTo={sectionOf(sheet.from).title} ctx={ctx} />
        ) : tab === "team" && forgeScreen ? (
          <ForgeSheet />
        ) : tab === "connections" && servers ? (
          servers === "server" ? <ServerSheet env={env} blocked={blocked} /> : <AddServerSheet env={env} />
        ) : (
          <>
            <button type="button" className="btn btn-ghost btn-sm back-narrow" onClick={() => go("overview")}>
              ‹ Settings
            </button>
            <FileBanner file={data.host?.file} current={tab} go={go} />
            <h2 id="set-h" ref={heading} tabIndex={-1}>
              {section.title}
            </h2>
            {section.lede && (
              <p className="lede">
                {section.lede}
                {forNewChats && " Changes here apply to new chats."}
              </p>
            )}
            {errors.length > 0 && (
              <p className="page-error" role="alert">
                {errors.map(([what, text]) => `${what === "settings" ? "Your settings" : `/${what}`}: ${visible(text ?? "")}`).join(" · ")}
              </p>
            )}
            {!data.loaded && tab !== "about" ? (
              <p className="empty-line">Reading the settings…</p>
            ) : tab === "overview" ? (
              <Overview data={data} live={live} trust={trust} needs={needs} go={go} ctx={ctx} />
            ) : (
              <>
                {inSight.map(drawRow)}
                {folded.length > 0 && (
                  <details className="st-more">
                    <summary>More</summary>
                    {folded.map(drawRow)}
                  </details>
                )}
                {tab === "server" && !inApp && <FromATerminal />}
              </>
            )}
          </>
        )}
      </section>
    </div>
  );
}

/** §12: the three properties of the process, for the person who starts Haecceity from a terminal; folded. */
function FromATerminal() {
  return (
    <details className="st-more">
      <summary>If you start Haecceity from a terminal</summary>
      <dl className="facts">
        <dt>Another port</dt>
        <dd>hae serve --port 8080</dd>
        <dt>Live chats at once</dt>
        <dd>hae serve --max-sessions 8</dd>
        <dt>A new pairing link</dt>
        <dd>p then Enter, in the window where Haecceity runs</dd>
        <dt>More in its log</dt>
        <dd>HAE_LOG=debug hae serve</dd>
      </dl>
    </details>
  );
}
