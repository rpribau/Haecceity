// Settings › Overview (UI-DESIGN-2 §5.3.2): **Needs you** (keys missing for models in use, MCP sign-ins, config
// warnings, what waits in Review), then **At a glance** (model and mode for new chats, who receives your turns,
// connections, skills, knowledge), then every section.
import type { McpStatus, TrustEntry } from "../../gen";
import { openPage, type SettingsTab } from "../../state/dialogs";
import { visible } from "../../text/visible";
import { liveStatus } from "./Connections";
import { settingOf, type SettingsData } from "./data";
import { storeLine } from "./Knowledge";
import { missingKeys, usesOf } from "./Providers";
import { MODE_NAMES, OriginChip, show } from "./Row";
import { SECTIONS } from "./sections";

export interface Need {
  text: string;
  detail: string;
  go: SettingsTab | "review";
}

/** What needs the person, in the order it blocks them. */
export function needsYou(data: SettingsData, live: Record<string, McpStatus>, waiting: number): Need[] {
  const out: Need[] = [];
  for (const m of missingKeys(data)) {
    out.push({ text: `${m.id} has no key`, detail: `${m.uses.join(", ")} cannot run. Set ${m.variable} where hae serve runs.`, go: "providers" });
  }
  for (const r of data.mcp ?? []) {
    const s = liveStatus(live, r);
    if (s?.type === "needs_auth" || (r.auth === "needs_sign_in" && s?.type !== "connected")) {
      out.push({ text: `${r.server} needs you to sign in`, detail: `hae mcp login ${r.server}, then Reconnect.`, go: "connections" });
    }
  }
  const warnings = data.config?.warnings.length ?? 0;
  if (warnings) out.push({ text: `${warnings} config ${warnings === 1 ? "warning" : "warnings"}`, detail: "a setting was ignored or could not be read.", go: "layers" });
  if (waiting) out.push({ text: `${waiting} ${waiting === 1 ? "thing waits" : "things wait"} in Review`, detail: "project code that has not run, or a memory write.", go: "review" });
  return out;
}

export function Overview({ data, live, trust, needs, go }: { data: SettingsData; live: Record<string, McpStatus>; trust: TrustEntry[]; needs: Need[]; go: (s: SettingsTab) => void }) {
  const model = settingOf(data, "model");
  const mode = settingOf(data, "tui.permission_mode");
  const uses = [...usesOf(data)].filter(([, what]) => what.some((w) => w === "the main model" || w === "the knowledge naming step"));
  const servers = data.mcp ?? [];
  const connected = servers.filter((r) => liveStatus(live, r)?.type === "connected").length;
  const skills = data.skills ?? [];
  const ready = skills.filter((s) => s.status === "ready" || s.status.endsWith("approved")).length;
  const skillWaiting = trust.filter((e) => e.item.kind === "skill" && e.status === "pending").length;
  const store = storeLine(data.knowledge);
  return (
    <>
      {needs.length > 0 && (
        <section className="att" aria-labelledby="needs-h">
          <h3 id="needs-h">Needs you</h3>
          {needs.map((n, i) => (
            <button key={i} type="button" className="arow" onClick={() => (n.go === "review" ? openPage("review") : go(n.go))}>
              <span className="need-dot" aria-hidden="true" />
              <span>
                <b>{visible(n.text)}</b> · {visible(n.detail)}
              </span>
            </button>
          ))}
        </section>
      )}
      <section aria-labelledby="glance-h">
        <h3 id="glance-h">At a glance</h3>
        <dl className="glance">
          <dt>Model for new chats</dt>
          <dd>
            {model ? visible(show("model", model.value)) : visible(data.config?.model ?? "not shown by this server")}
            {model && <OriginChip origin={model.origin} path={model.path} />}
          </dd>
          <dt>Mode for new chats</dt>
          <dd>
            {data.permissions?.startMode && mode?.thisChat === undefined ? MODE_NAMES[data.permissions.startMode] : show("tui.permission_mode", mode?.value)}
            {mode && <OriginChip origin={mode.origin} path={mode.path} />}
          </dd>
          <dt>Who receives your turns</dt>
          <dd>{uses.length ? uses.map(([p, what]) => `${p}: ${what.filter((w) => w === "the main model" || w === "the knowledge naming step").join(", and ")}`).join(" · ") : "not shown by this server"}</dd>
          <dt>Connections</dt>
          <dd>{servers.length ? `${connected} of ${servers.length} MCP ${servers.length === 1 ? "server" : "servers"} connected` : "no MCP servers"}</dd>
          <dt>Skills</dt>
          <dd>
            {skills.length || skillWaiting ? [`${ready} ready`, skills.length - ready ? `${skills.length - ready} not ready` : "", skillWaiting ? `${skillWaiting} waiting for approval` : ""].filter(Boolean).join(", ") : "none"}
          </dd>
          <dt>Knowledge</dt>
          <dd>{store ?? "no map yet"}</dd>
        </dl>
      </section>
      <section className="sec-cards" aria-labelledby="sections-h">
        <h3 id="sections-h">Sections</h3>
        <div className="sgrid">
          {SECTIONS.filter((s) => s.group).map((s) => (
            <button key={s.id} type="button" className="scard" onClick={() => go(s.id)}>
              <b>{s.title}</b>
              <span>{s.lede.split(". ")[0]!.replace(/\.$/, "")}.</span>
            </button>
          ))}
        </div>
      </section>
    </>
  );
}
