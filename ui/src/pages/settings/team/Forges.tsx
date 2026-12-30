// Settings › Team and forges (SETTINGS-UI.md §9.6 with [A5], [A11]; the approved mock's screen 16; package ST6d):
// the forges (github.com, built in, and each host of your own), "Add your own Gitea" in its three parts (its address,
// your network, your certificate) and a forge's sheet. Every write is one `change` of save.ts: the host classes it,
// draws the confirmation (a private network and a certificate are weakenings, with the certificate's fingerprint) and
// refuses a GitHub host or one Haecceity holds a sign-in for ([A11]). The page reads the certificate file the person
// chose and sends its text; the host checks it and keeps its own copy (crates/hae-config/src/forge_ca.rs). Nothing here
// is prefilled from a chat, a model or the project (P3): the address is what the person types.
import "./team.css";
import { useRef, useState, type ChangeEvent, type ReactNode } from "react";
import type { JsonValue, SettingKind, SettingRow } from "../../../gen";
import { openPage } from "../../../state/dialogs";
import { createStore, useStore } from "../../../state/store";
import { visible } from "../../../text/visible";
import { blankRow, hostRow, settingsData, shownKey, type SettingsData } from "../data";
import { Row, wordsFor } from "../Row";
import { change, notes } from "../save";
import type { RowControlProps, RowDef } from "../sections";
import { SignIn, signIn, SignInButton, targetOf } from "../signin/SignIn";
import { blockedBy } from "../FileState";

/** Which forge screen is open in place of the section's body: none, "Add your own Gitea", or one host's sheet. */
export type ForgeScreen = null | { kind: "add" } | { kind: "host"; host: string };
export const forgeView = createStore<{ screen: ForgeScreen }>({ screen: null });
const show = (screen: ForgeScreen) => forgeView.setState({ screen });

/** "Add your own Gitea" from elsewhere (the Team place's "Teams do not work on …"): Settings › Team, the sheet open. */
export function openAddGitea(): void {
  openPage("settings", "team");
  show({ kind: "add" });
}

/** One forge's sheet from elsewhere (the Team place's sign-in, for a Gitea's sign-in app). */
export function openForge(host: string): void {
  openPage("settings", "team");
  show({ kind: "host", host });
}

/** The largest certificate file the host takes (`forge_ca::MAX_BYTES`). */
const MAX_PEM = 64 * 1024;

export interface Forge {
  host: string;
  kind: string | null;
  /** The host holds a sign-in for it, or one is being made: its rows are `never` with "Sign out of … first" ([A11]). */
  locked: boolean;
  signedIn: boolean;
  private: boolean;
  certificate: boolean;
}

const forgeRow = (data: SettingsData, host: string, field: string) => hostRow(data, ["forge", host, field]);

/** The hosts of your own forges, as the host served them (an entry that sets something). */
export function forgesOf(data: SettingsData): Forge[] {
  const hosts = new Set<string>();
  for (const r of data.host?.rows ?? []) {
    if (r.path[0] !== "forge" || r.path.length !== 3) continue;
    const set = (r.mine !== undefined && r.mine !== null) || (r.value !== null && r.value !== false);
    if (set) hosts.add(r.path[1]!);
  }
  return [...hosts].sort().map((host) => {
    const ap = forgeRow(data, host, "allow_private");
    const kind = forgeRow(data, host, "kind")?.value;
    const locked = !!ap && ap.class === "never" && !!ap.why?.startsWith("Sign out of");
    const held = targetOf(data, "forge", host)?.held;
    return {
      host,
      kind: typeof kind === "string" ? kind : null,
      locked,
      signedIn: held ? held === "signed_in" : locked,
      private: ap?.value === true,
      certificate: typeof forgeRow(data, host, "ca_file")?.value === "string",
    };
  });
}

const KIND_WORDS: Record<string, string> = { gitea: "Gitea", github: "GitHub", gitlab: "GitLab", azure_devops: "Azure DevOps" };
const kindWord = (k: string | null) => (k ? (KIND_WORDS[k] ?? visible(k)) : "A forge");

/** A host the person typed, as the address bar shows it, in lower case: `git.home.lan` or `git.home.lan:3000`. */
export function hostOfAddress(typed: string): { host: string } | { problem: string } {
  const t = typed.trim().toLowerCase().replace(/^https?:\/\//, "").replace(/\/.*$/, "");
  if (!t) return { problem: "Type its address." };
  if (!/^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)*(:[0-9]{1,5})?$/.test(t) || t.length > 253 || Number(t.split(":")[1] ?? 0) > 65535) return { problem: "This is not an address. Type it as in your browser's address bar, for example git.example.com." };
  if (t.replace(/:\d+$/, "") === "github.com") return { problem: "github.com is built in: it needs nothing here." };
  return { host: t };
}

/** How many certificates a PEM text holds (the host checks the rest). */
export const certificatesIn = (text: string) => (text.match(/-----BEGIN CERTIFICATE-----/g) ?? []).length;

/** A row the host will serve once the entry exists: the shape `change` needs for a new entry (P6: `h` is absent). */
function fresh(data: SettingsData, host: string, field: string): SettingRow {
  const kind = data.host?.maps.find((m) => m.key === "forge")?.fields.find((f) => f.name === field)?.kind ?? ({ kind: field === "allow_private" ? "bool" : field === "ca_file" ? "path" : "text", max: 256 } as SettingKind);
  return forgeRow(data, host, field) ?? blankRow(["forge", host, field], `forge.*.${field}`, kind);
}

/** The certificate file the person chose, read by the browser. */
interface Chosen {
  name: string;
  text: string;
  count: number;
}

/** "Choose the certificate file": a real file input behind a button-styled label (keyboard: the input itself). */
function ChooseFile({ label, onChosen, onProblem, disabled }: { label: string; onChosen: (c: Chosen) => void; onProblem: (text: string) => void; disabled?: boolean }) {
  const input = useRef<HTMLInputElement>(null);
  const read = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    if (file.size > MAX_PEM) return onProblem("This file is larger than a certificate file (64 KB at most).");
    const text = await file.text();
    const count = certificatesIn(text);
    if (!count || /PRIVATE KEY/.test(text)) return onProblem("This file is not a certificate file. Ask your administrator for the certificate (a .pem or .crt file).");
    onChosen({ name: file.name, text, count });
  };
  return (
    <label className={`btn btn-secondary btn-sm${disabled ? " disabled" : ""}`}>
      {label}
      <input ref={input} type="file" accept=".pem,.crt,.cer" className="visually-hidden" disabled={disabled} onChange={(e) => void read(e)} />
    </label>
  );
}

const nCerts = (n: number) => `${n} certificate${n === 1 ? "" : "s"}`;

/** The forges of Settings › Team and forges: a list, with "Add your own Gitea". The row's own control ([A19]). */
export function ForgeList(_: RowControlProps) {
  const data = useStore(settingsData, (s) => s);
  const forges = forgesOf(data);
  return (
    <div className="st-forges">
      <h3 className="sub3">Forges</h3>
      <ul className="ext-list" aria-label="Forges">
        <li>
          <div>
            <b>github.com</b>
            <span className="origin st-ml">Built in</span>
            <p className="d">The public GitHub</p>
            <SignIn what="forge" id="github.com" />
          </div>
        </li>
        {forges.map((f) => (
          <li key={f.host}>
            <div>
              <button type="button" className="st-link" onClick={() => show({ kind: "host", host: f.host })}>
                <b>{visible(f.host)}</b>
              </button>
              <span className="origin st-ml">{kindWord(f.kind)}</span>
              {f.signedIn ? <span className="st ok">Signed in</span> : <span className="st attn">Not signed in</span>}
              <p className="d">{[f.private ? "On your own network" : null, f.certificate ? "your own certificate" : null].filter(Boolean).join(" · ") || "On the public internet"}</p>
            </div>
            <div className="acts">
              {!f.signedIn && targetOf(data, "forge", f.host)?.why == null && <SignInButton what="forge" id={f.host} onStarted={() => show({ kind: "host", host: f.host })} />}
              <button type="button" className="btn btn-ghost btn-sm" aria-label={`Open ${visible(f.host)}`} onClick={() => show({ kind: "host", host: f.host })}>
                Open
              </button>
            </div>
          </li>
        ))}
      </ul>
      <div className="detail-actions">
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => show({ kind: "add" })}>
          Add your own Gitea
        </button>
      </div>
    </div>
  );
}

/** The screen open in place of the section's body, or null (Settings.tsx draws the section then). */
export function ForgeSheet() {
  const screen = useStore(forgeView, (s) => s.screen);
  if (!screen) return null;
  return screen.kind === "add" ? <AddGitea /> : <HostSheet host={screen.host} />;
}

const Back = () => (
  <button type="button" className="btn btn-ghost btn-sm cat-back" onClick={() => show(null)}>
    ‹ Team and forges
  </button>
);

function Steps({ part }: { part: number }) {
  return (
    <ol className="st-steps" aria-label="Steps">
      {["Its address", "Your network", "Your certificate"].map((s, i) => (
        <li key={s} className={i + 1 === part ? "st-step-on" : undefined} aria-current={i + 1 === part ? "step" : undefined}>
          {`${i + 1}. ${s}`}
        </li>
      ))}
    </ol>
  );
}

function Problem({ text }: { text: string | null }) {
  return text ? (
    <p className="page-error" role="alert">
      {visible(text)}
    </p>
  ) : null;
}

/** "Add your own Gitea" (§9.6): its address, your network, your certificate; then the host's confirmation. */
function AddGitea() {
  const data = useStore(settingsData, (s) => s);
  const env = { models: [], agents: [] };
  const [part, setPart] = useState(1);
  const [typed, setTyped] = useState("");
  const [priv, setPriv] = useState(true);
  const [chosen, setChosen] = useState<Chosen | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const blocked = blockedBy(data.host?.file);
  const parsed = hostOfAddress(typed);
  const host = "host" in parsed ? parsed.host : "";
  const refused = useStore(notes, (n) => (host ? n[shownKey(["forge", host, "kind"])] : undefined));
  const next = () => {
    if ("problem" in parsed) return setProblem(parsed.problem);
    if (forgesOf(data).some((f) => f.host === host)) return setProblem(`${host} is in your forges already: open it from the list.`);
    setProblem(null);
    setPart(2);
  };
  const add = async (e: { isTrusted: boolean }) => {
    if (!host) return;
    const changes: { row: SettingRow; value: JsonValue }[] = [{ row: fresh(data, host, "kind"), value: "gitea" }];
    if (priv) changes.push({ row: fresh(data, host, "allow_private"), value: true });
    if (chosen) changes.push({ row: fresh(data, host, "ca_file"), value: chosen.text });
    const got = await change(changes, e, { from: "team", ...wordsFor(env) });
    if (got !== "refused") show(null); // the host's confirmation, or the section with the new forge
  };
  let body: ReactNode;
  if (part === 1) {
    body = (
      <>
        <p className="lede">A Gitea your team runs, so Haecceity can share your work through it.</p>
        <label className="st-field">
          <span>Its address</span>
          <input
            className="field mono st-text"
            value={typed}
            spellCheck={false}
            autoComplete="off"
            aria-describedby="gitea-addr-help"
            onChange={(e) => setTyped(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && next()}
          />
          <span className="fine2" id="gitea-addr-help">
            As in your browser's address bar, without https://.
          </span>
        </label>
      </>
    );
  } else if (part === 2) {
    body = (
      <div className="srow">
        <div className="sl">
          <b>It is on my own network</b>
          <p>Haecceity then connects to this address even though it is not on the public internet.</p>
        </div>
        <div className="sc">
          <button type="button" role="switch" className="switch" aria-checked={priv} aria-label="It is on my own network" onClick={() => setPriv(!priv)}>
            <span />
          </button>
        </div>
      </div>
    );
  } else {
    body = (
      <div className="srow">
        <div className="sl">
          <b>It uses our own certificate</b>
          <p>{`If your browser warned you the first time you opened ${host}, it does. Your administrator gives you the certificate file.`}</p>
        </div>
        <div className="sc">
          <span className="st-stack-r">
            <ChooseFile label={chosen ? "Choose another" : "Choose the certificate file"} onChosen={(c) => (setProblem(null), setChosen(c))} onProblem={setProblem} />
            {chosen && <span className="st-q">{`${visible(chosen.name)} · ${nCerts(chosen.count)}`}</span>}
          </span>
        </div>
      </div>
    );
  }
  return (
    <>
      <Back />
      <h2 id="set-h" tabIndex={-1}>
        Add your own Gitea
      </h2>
      <Steps part={part} />
      {body}
      <Problem text={problem ?? (refused?.kind === "refused" ? refused.text : null)} />
      <div className="detail-actions">
        <button type="button" className="btn btn-ghost" onClick={() => (part === 1 ? show(null) : setPart(part - 1))}>
          {part === 1 ? "Cancel" : "Back"}
        </button>
        <span className="grow" />
        {part < 3 ? (
          <button type="button" className="btn btn-primary" onClick={part === 1 ? next : () => setPart(3)}>
            Next
          </button>
        ) : (
          <button type="button" className="btn btn-primary" disabled={!!blocked} title={blocked ?? undefined} onClick={(e) => void add(e.nativeEvent)}>
            {`Add ${host}`}
          </button>
        )}
      </div>
    </>
  );
}

/** A forge's own certificate on its sheet: what is there, "Choose another" (then "Use it", a click of the person's:
 * a file chosen is not yet a gesture, P4), "Remove". */
function Certificate({ host: row, blocked }: RowControlProps) {
  const [problem, setProblem] = useState<string | null>(null);
  const [chosen, setChosen] = useState<Chosen | null>(null);
  if (!row) return null;
  const has = typeof row.value === "string";
  const ctx = { from: "team" as const, ...wordsFor({ models: [], agents: [] }) };
  return (
    <span className="st-stack-r">
      <span className="st-q">{chosen ? `${visible(chosen.name)} · ${nCerts(chosen.count)}` : has ? "Your own certificate" : "None: the usual certificates of the internet"}</span>
      {chosen ? (
        <button type="button" className="btn btn-primary btn-sm" disabled={!!blocked} onClick={(e) => void change([{ row, value: chosen.text }], e.nativeEvent, ctx).then(() => setChosen(null))}>
          Use it
        </button>
      ) : (
        <ChooseFile label={has ? "Choose another" : "Choose the certificate file"} disabled={!!blocked} onProblem={setProblem} onChosen={(c) => (setProblem(null), setChosen(c))} />
      )}
      {has && !chosen && row.mine !== undefined && row.mine !== null && (
        <button type="button" className="btn btn-ghost btn-sm" disabled={!!blocked} onClick={(e) => void change([{ row }], e.nativeEvent, { ...ctx, reset: true })}>
          Remove
        </button>
      )}
      {problem && (
        <span className="swarn" role="alert">
          {problem}
        </span>
      )}
    </span>
  );
}

const NETWORK: RowDef = { id: "forge-network", label: "It is on my own network", meaning: "Haecceity then connects to this address even though it is not on the public internet.", key: "forge.*.allow_private" };
const CERTIFICATE: RowDef = { id: "forge-certificate", label: "It uses our own certificate", meaning: "Haecceity then trusts the certificates this authority signs, for this address only.", key: "forge.*.ca_file", control: Certificate };

const SIGN_IN: RowDef = { id: "forge-signin", label: "Sign in", meaning: "Haecceity then reads and writes your team's files there as you." };
const APP: RowDef = {
  id: "forge-app",
  label: "Its sign-in app",
  meaning: "Signing in needs it once. An administrator of this Gitea makes it in Site administration › Applications: name Haecceity, redirect address http://127.0.0.1/callback, Confidential client off. Type the client ID it shows.",
  key: "forge.*.client_id",
  none: "None yet",
};

/** Named in the settings only, and drawn only when set: the host says why (map-SETTINGS §5). */
const FIXED: [field: string, row: RowDef][] = [
  ["token_env", { id: "forge-token-env", label: "Its token variable", meaning: "A variable of this computer.", key: "forge.*.token_env" }],
  ["tenant", { id: "forge-tenant", label: "Tenant", meaning: "", key: "forge.*.tenant" }],
];

/** One forge's sheet ([A11]): signing in (ST7c); signed in, a note in place of its controls; else its sign-in app, its
 * network and its certificate. */
function HostSheet({ host }: { host: string }) {
  const data = useStore(settingsData, (s) => s);
  const f = forgesOf(data).find((x) => x.host === host);
  const env = { models: [], agents: [] };
  const blocked = blockedBy(data.host?.file);
  const flow = useStore(signIn, (s) => s.flow);
  const busy = flow?.what === "forge" && flow.id === host && ["asking", "open", "waiting"].includes(flow.phase);
  return (
    <>
      <Back />
      <h2 id="set-h" tabIndex={-1}>
        {visible(host)}
      </h2>
      <p className="lede">{`${kindWord(f?.kind ?? null)} · ${f?.signedIn ? "signed in" : "not signed in"}`}</p>
      {!f ? (
        <p className="fine2">This forge is no longer in your settings.</p>
      ) : (
        <Row id="set-team-forge-signin" section="team" row={SIGN_IN} env={env} blocked={blocked} value={<SignIn what="forge" id={host} />} />
      )}
      {!f || busy ? null : f.locked ? (
        <p className="note">
          <b>{`Sign out of ${visible(host)} first. `}</b>
          While you are signed in, its network, its certificate and its sign-in app are not changed here: a new certificate could hand your sign-in to another machine.
        </p>
      ) : (
        <>
          {f.kind === "gitea" && <Row id={`set-team-forge-app`} section="team" row={APP} host={forgeRow(data, host, "client_id")} env={env} blocked={blocked} />}
          <Row id={`set-team-forge-network`} section="team" row={NETWORK} host={forgeRow(data, host, "allow_private")} env={env} blocked={blocked} />
          <Row id={`set-team-forge-certificate`} section="team" row={CERTIFICATE} host={forgeRow(data, host, "ca_file")} env={env} blocked={blocked} />
        </>
      )}
      {f &&
        FIXED.map(([field, def]) => {
          const r = forgeRow(data, host, field);
          return r && r.value !== null && r.value !== undefined && <Row key={field} id={`set-team-${def.id}`} section="team" row={def} host={r} env={env} blocked={blocked} />;
        })}
    </>
  );
}

/** "Your team" (`team.repository`, never from Settings: the Team place starts and joins one, with its own plan). */
export function YourTeam({ host }: RowControlProps) {
  const repo = typeof host?.value === "string" && host.value ? host.value : null;
  return (
    <span className="st-stack-r">
      <span className="st-q">{repo ? visible(repo) : "No team yet"}</span>
      <button type="button" className="btn btn-secondary btn-sm" onClick={() => openPage("team")}>
        {repo ? "Open Team" : "Start or join a team"}
      </button>
    </span>
  );
}
