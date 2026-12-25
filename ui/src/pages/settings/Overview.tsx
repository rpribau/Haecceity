// Settings › Overview (SETTINGS-UI.md §9.7, §6.5, §19.2): "Since you last looked" (weakenings this page has not shown),
// **Needs you** (the settings file's state, keys missing for models in use, sign-ins, notes, what waits in Review), **At
// a glance** with Change on the three settings a person changes most (the mock's P5), **Recent changes**, then every
// section.
import type { McpStatus, TrustEntry } from "../../gen";
import { openPage, type SettingsTab } from "../../state/dialogs";
import { visible } from "../../text/visible";
import { liveStatus } from "./Connections";
import { hostRowOf, settingOf, type SettingsData } from "./data";
import { fileWords } from "./FileState";
import { storeLine } from "./Knowledge";
import { missingKeys, usesOf } from "./Providers";
import { Recent, Since } from "./Recent";
import { show } from "./Row";
import type { Labeller, Worder } from "./save";
import { SECTIONS } from "./sections";

export interface Need {
  text: string;
  detail: string;
  go: SettingsTab | "review";
  /** The row to land on. */
  land?: string;
}

/** What needs the person, in the order it blocks them. */
export function needsYou(data: SettingsData, live: Record<string, McpStatus>, waiting: number): Need[] {
  const out: Need[] = [];
  const file = data.host?.file && fileWords(data.host.file);
  if (file) out.push({ text: file.head.replace(/\.$/, ""), detail: file.text.split(". ")[0]!.replace(/\.$/, "") + ".", go: "layers" });
  for (const m of missingKeys(data)) {
    out.push({ text: `${m.id} has no key yet`, detail: `${m.uses.join(", ")} cannot run until it has one.`, go: "providers" });
  }
  for (const r of data.mcp ?? []) {
    const s = liveStatus(live, r);
    if (s?.type === "needs_auth" || (r.auth === "needs_sign_in" && s?.type !== "connected")) {
      out.push({ text: `${r.server} needs you to sign in`, detail: "its tools are not available until you do.", go: "connections" });
    }
  }
  const notes = data.host?.notes.length ?? data.config?.warnings.length ?? 0;
  if (notes) out.push({ text: `${notes} ${notes === 1 ? "note" : "notes"} about your settings files`, detail: "a setting was ignored or could not be read.", go: "layers" });
  if (waiting) out.push({ text: `${waiting} ${waiting === 1 ? "thing waits" : "things wait"} in Review`, detail: "project code that has not run, or a memory write.", go: "review" });
  return out;
}

export function Overview({ data, live, trust, needs, go, ctx }: { data: SettingsData; live: Record<string, McpStatus>; trust: TrustEntry[]; needs: Need[]; go: (s: SettingsTab, land?: string) => void; ctx: { label: Labeller; words: Worder } }) {
  const model = hostRowOf(data, "model");
  const mode = hostRowOf(data, "tui.permission_mode");
  const legacyModel = settingOf(data, "model");
  const legacyMode = settingOf(data, "tui.permission_mode");
  const uses = [...usesOf(data)].filter(([, what]) => what.some((w) => w === "the main model" || w === "the knowledge naming step"));
  const servers = data.mcp ?? [];
  const connected = servers.filter((r) => liveStatus(live, r)?.type === "connected").length;
  const skills = data.skills ?? [];
  const ready = skills.filter((s) => s.status === "ready" || s.status.endsWith("approved")).length;
  const skillWaiting = trust.filter((e) => e.item.kind === "skill" && e.status === "pending").length;
  const store = storeLine(data.knowledge);
  const change = (section: SettingsTab, land: string) => (
    <button type="button" className="btn btn-ghost btn-sm" onClick={() => go(section, land)}>
      Change
    </button>
  );
  return (
    <>
      <Since entries={data.host?.since ?? []} ctx={ctx} />
      {needs.length > 0 && (
        <section className="att" aria-labelledby="needs-h">
          <h3 id="needs-h">Needs you</h3>
          {needs.map((n, i) => (
            <button key={i} type="button" className="arow" onClick={() => (n.go === "review" ? openPage("review") : go(n.go, n.land))}>
              <span className="need-dot" aria-hidden="true" />
              <span className="grow">
                <b>{visible(n.text)}</b> · {visible(n.detail)}
              </span>
            </button>
          ))}
        </section>
      )}
      <section aria-labelledby="glance-h">
        <h3 id="glance-h">At a glance</h3>
        <dl className="glance st-glance">
          <dt>Model for new chats</dt>
          <dd>
            <span>{model ? ctx.words(model, model.value) : visible(show("model", legacyModel?.value ?? data.config?.model ?? null))}</span>
            {change("models", "model")}
          </dd>
          <dt>How a new chat starts</dt>
          <dd>
            <span>{mode ? ctx.words(mode, mode.value) : show("tui.permission_mode", data.permissions?.startMode ?? legacyMode?.value)}</span>
            {change("permissions", "tui.permission_mode")}
          </dd>
          <dt>Who receives your turns</dt>
          <dd>{uses.length ? uses.map(([p, what]) => `${p}: ${what.filter((w) => w === "the main model" || w === "the knowledge naming step").join(", and ")}`).join(" · ") : "Not shown by this version of Haecceity"}</dd>
          <dt>Connections</dt>
          <dd>{servers.length ? `${connected} of ${servers.length} ${servers.length === 1 ? "server" : "servers"} connected` : "No servers"}</dd>
          <dt>Skills</dt>
          <dd>{skills.length || skillWaiting ? [`${ready} ready`, skills.length - ready ? `${skills.length - ready} not ready` : "", skillWaiting ? `${skillWaiting} waiting in Review` : ""].filter(Boolean).join(", ") : "None"}</dd>
          <dt>Knowledge</dt>
          <dd>{store ?? "No map yet"}</dd>
        </dl>
      </section>
      {data.host && <Recent ctx={ctx} from="overview" />}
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
