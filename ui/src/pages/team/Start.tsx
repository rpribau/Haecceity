// The Team place before there is a team (V0.3.1 §12.3, TS2), built from docs/design/ui-mock-3/team-start.html: the
// start page of each state, joining by address, the plan read from the engine, the confirm, the refusal and the
// result. Nothing leaves the machine until Look (`/team start|join <remote> --plan`, a forge read) or Ask
// (`/team people --forge`); nothing is written until the confirm (`--confirm <hash>`), which opens only after the plan
// was drawn to its end and 300 ms passed, from the person's own pointer or key (Review's TrustGate). Every string the
// engine sends (git author names, logins, a roster's names, a forge's words) is shown through `visible`, as text.
import "../pages.css";
import "./team.css";
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { trustedOk } from "../../dialogs/gesture";
import { Icon } from "../../icons/Icon";
import { CopyButton } from "../../render/Code";
import { openPage, refusalText } from "../../state/dialogs";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import { Gated } from "../Review";
import { useAddGate } from "../settings/catalog/Recipe";
import { SignIn } from "../settings/signin/SignIn";
import { openAddGitea, openForge } from "../settings/team/Forges";
import { parseCollaborators, parseDone, parsePlan, type Collaborators, type Refused, type TeamDone, type TeamPlan, type TeamStart, type Verb } from "./data";
import { accountWords, addressProblem, confirmArgs, hostOf, planArgs, slugOf, W } from "./words";
import { teamCommand } from "./state";

type Screen =
  | { kind: "start" }
  | { kind: "join" }
  | { kind: "looking"; verb: Verb; remote: string; leadKey: string }
  | { kind: "plan"; plan: TeamPlan; remote: string; leadKey: string }
  | { kind: "refused"; plan: TeamPlan; remote: string; leadKey: string; refused: Refused }
  | { kind: "done"; plan: TeamPlan; done: TeamDone };

const SHOWN = 8;

function Title({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => ref.current?.focus({ preventScroll: true }), []);
  return (
    <h2 className="team-title" tabIndex={-1} ref={ref}>
      {children}
    </h2>
  );
}
const Lede = ({ children }: { children: ReactNode }) => <p className="team-lede">{children}</p>;
const Err = ({ text }: { text: string }) => (
  <p className="page-error" role="alert">
    <Icon name="circle-exclamation-point" />
    <span>{visible(text)}</span>
  </p>
);
const Back = ({ word, onClick }: { word: string; onClick: () => void }) => (
  <button type="button" className="btn btn-ghost btn-sm ts-back" onClick={onClick}>
    <Icon name="arrow-left" className="icon-sm" />
    {word}
  </button>
);
function Facts({ rows }: { rows: ([string, ReactNode] | null)[] }) {
  return (
    <dl className="facts ts-facts">
      {rows
        .filter((r): r is [string, ReactNode] => r !== null)
        .map(([k, v]) => (
          <Fragment key={k}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </Fragment>
        ))}
    </dl>
  );
}
/** A command or a line to copy, as the product's `.turn-error-cmd` block. `text` is shown through `visible`. */
function Command({ text, label, prompt = true }: { text: string; label: string; prompt?: boolean }) {
  return (
    <div className="turn-error-cmd">
      <pre>
        {prompt && (
          <span className="prompt" aria-hidden="true">
            ${" "}
          </span>
        )}
        {visible(text)}
      </pre>
      <CopyButton text={text} label={label} />
    </div>
  );
}
/** A link the engine built (a forge's page): only `https:` is a link; anything else is shown as text. */
function Out({ href, children }: { href: string | null; children: ReactNode }) {
  if (!href || !/^https:\/\//i.test(href)) return <>{children}</>;
  return (
    <a href={href} target="_blank" rel="noreferrer">
      {children} <Icon name="external-link" className="icon-sm" />
    </a>
  );
}

export function Start({ start, reload }: { start: TeamStart; reload: () => void }) {
  const [screen, setScreen] = useState<Screen>({ kind: "start" });
  const [error, setError] = useState<string | null>(null);
  const [remote, setRemote] = useState<string | null>(null);
  const [join, setJoin] = useState({ remote: "", leadKey: "" });
  const go = (s: Screen) => {
    setError(null);
    setScreen(s);
  };
  const home = () => go(start.state === "configured" ? { kind: "start" } : screen.kind === "plan" && screen.plan.verb === "join" ? { kind: "join" } : { kind: "start" });

  const look = async (verb: Verb, address: string, leadKey = "") => {
    const problem = addressProblem(address, leadKey);
    if (problem) return setError(problem);
    go({ kind: "looking", verb, remote: address, leadKey });
    try {
      const reply = await teamCommand("team", planArgs(verb, address, leadKey));
      const plan = parsePlan(reply.data);
      if (!plan) throw new Error(reply.text || W.unreadable);
      go({ kind: "plan", plan, remote: address, leadKey });
    } catch (e) {
      setScreen(verb === "join" && start.state !== "configured" ? { kind: "join" } : { kind: "start" });
      setError(refusalText(e));
    }
  };

  const confirm = async (s: Extract<Screen, { kind: "plan" }>) => {
    if (!s.plan.hash) return;
    const reply = await teamCommand("team", confirmArgs(s.plan.verb, s.remote, s.leadKey, s.plan.hash)).catch((e: unknown) => ({ failed: refusalText(e) }));
    if ("failed" in reply) return go({ ...s, kind: "refused", refused: { reason: "error", text: reply.failed } });
    const r = parseDone(reply.data);
    if (r?.done) return go({ kind: "done", plan: s.plan, done: r.done });
    go({ ...s, kind: "refused", refused: r?.refused ?? { reason: "error", text: reply.text || W.unreadable } });
  };

  const body = (() => {
    switch (screen.kind) {
      case "start":
        return <Home start={start} remote={remote ?? start.suggested ?? ""} setRemote={setRemote} look={look} toJoin={() => go({ kind: "join" })} reload={reload} />;
      case "join":
        return <Join start={start} value={join} set={setJoin} look={(r, k) => void look("join", r, k)} back={() => go({ kind: "start" })} />;
      case "looking":
        return (
          <>
            <Back word={screen.verb === "join" && start.state !== "configured" ? W.backJoin : W.backTeam} onClick={home} />
            <p className="ts-working" role="status">
              <Icon name="loader-circle" className="spin" />
              {W.asking(visible(hostOf(screen.remote)), visible(slugOf(screen.remote)))}
            </p>
          </>
        );
      case "plan":
        return <Plan key={screen.plan.hash ?? screen.plan.repository} s={screen} start={start} back={home} confirm={() => confirm(screen)} look={look} />;
      case "refused":
        return <RefusedScreen s={screen} back={() => go({ kind: "start" })} again={() => void look(screen.plan.verb, screen.remote, screen.leadKey)} />;
      case "done":
        return <Done start={start} done={screen.done} />;
    }
  })();
  return (
    <div className="team">
      <div className="team-view ts">
        {body}
        {error && <Err text={error} />}
      </div>
    </div>
  );
}

function JoinLink({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className="btn btn-ghost" onClick={onClick}>
      {W.joinLink}
    </button>
  );
}

function Home({
  start: s,
  remote,
  setRemote,
  look,
  toJoin,
  reload,
}: {
  start: TeamStart;
  remote: string;
  setRemote: (v: string) => void;
  look: (verb: Verb, remote: string) => void;
  toJoin: () => void;
  reload: () => void;
}) {
  const [said, say] = useState("");
  const slug = s.repository ? visible(slugOf(s.repository)) : "";
  const host = visible(s.host ?? "");
  const what = <Lede>{W.what}</Lede>;
  const people = <People start={s} />;
  switch (s.state) {
    case "no_repository":
      return (
        <>
          <Title>{W.noRepository.title}</Title>
          {what}
          <p>{W.noRepository.body(visible(s.project))}</p>
          <div className="detail-actions">
            <JoinLink onClick={toJoin} />
          </div>
        </>
      );
    case "no_remote":
      return (
        <>
          <Title>{W.noRemote.title}</Title>
          {what}
          <p>{W.noRemote.body}</p>
          <Command text={W.noRemote.command} label={W.noRemote.copy} />
          <div className="detail-actions">
            <JoinLink onClick={toJoin} />
          </div>
          {people}
        </>
      );
    case "unsupported_forge":
      return (
        <>
          <Title>{W.unsupported.title(host)}</Title>
          {what}
          <p>{W.unsupported.body(host)}</p>
          <p className="fine2">{W.unsupported.gitea(host)}</p>
          <div className="detail-actions">
            <button type="button" className="btn btn-secondary btn-sm" onClick={openAddGitea}>
              {W.unsupported.giteaAdd}
            </button>
            <JoinLink onClick={toJoin} />
          </div>
          {people}
        </>
      );
    case "enterprise":
      return (
        <>
          <Title>{W.enterprise.title}</Title>
          {what}
          <p>{W.enterprise.body(host)}</p>
          <div className="detail-actions">
            <JoinLink onClick={toJoin} />
          </div>
          {people}
        </>
      );
    case "not_signed_in":
      return (
        <>
          <Title>{W.startTitle(slug)}</Title>
          {what}
          <Facts
            rows={[
              [W.facts.repository, visible(s.repository ?? "")],
              [W.facts.forge, visible(W.forgeName(s))],
              [W.facts.signed, W.facts.notYet],
            ]}
          />
          <h3 className="team-sub">{W.signIn.title(host)}</h3>
          <p>{W.signIn.body}</p>
          {s.forge && <SignIn what="forge" id={s.forge} onDone={reload} />}
          <div className="detail-actions">
            <button
              type="button"
              className="btn btn-secondary"
              onClick={() => {
                say("");
                reload();
              }}
            >
              {W.signIn.again}
            </button>
            {s.kind === "gitea" && s.forge && (
              <button type="button" className="btn btn-ghost" onClick={() => openForge(s.forge!)}>
                {W.signIn.settings}
              </button>
            )}
            <span className="grow" />
            <JoinLink onClick={toJoin} />
          </div>
          <p className="fine2" role="status">
            {said || W.signIn.fine}
          </p>
          {people}
        </>
      );
    case "configured":
      return (
        <>
          <Title>{W.configured.title}</Title>
          <Lede>{W.configured.lede(visible(s.configured ?? ""), visible(s.config_file))}</Lede>
          <Facts
            rows={[
              [W.facts.teamRepository, visible(s.configured ?? "")],
              s.signed_in?.account ? [W.facts.you, visible(accountWords(s.signed_in.account))] : null,
            ]}
          />
          <div className="detail-actions">
            <button type="button" className="btn btn-primary" onClick={() => s.configured && look("join", s.configured)}>
              {W.configured.look}
            </button>
            <span className="grow" />
            <button type="button" className="btn btn-ghost" onClick={() => say(W.configured.anotherSaid)}>
              {W.configured.another}
            </button>
          </div>
          <p className="fine2" role="status">
            {said || W.configured.fine(host)}
          </p>
          {people}
        </>
      );
    case "ready":
      return (
        <>
          <Title>{W.startTitle(slug)}</Title>
          {what}
          <Facts
            rows={[
              [W.facts.repository, visible(s.repository ?? "")],
              [W.facts.forge, visible(W.forgeName(s))],
              [
                W.facts.signedAs,
                s.signed_in?.account ? visible(accountWords(s.signed_in.account)) : s.signed_in?.token_env ? visible(W.tokenIn(s.signed_in.token_env)) : "",
              ],
            ]}
          />
          <h3 className="team-sub">{W.ready.where}</h3>
          <label className="ts-label" htmlFor="ts-remote">
            {W.facts.teamRepository}
          </label>
          <input
            id="ts-remote"
            className="field mono ts-field"
            value={remote}
            spellCheck={false}
            autoComplete="off"
            aria-describedby="ts-remote-help"
            onChange={(e) => setRemote(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && e.nativeEvent.isTrusted && look("start", remote.trim())}
          />
          <p className="fine2" id="ts-remote-help">
            {W.ready.help(host, slug)}
            <Out href={s.new_repository}>{W.ready.newPage(s.kind === "gitea")}</Out>
            {W.ready.helpEnd}
          </p>
          <div className="detail-actions">
            <button type="button" className="btn btn-primary" onClick={() => look("start", remote.trim())}>
              {W.ready.look}
            </button>
            <span className="grow" />
            <JoinLink onClick={toJoin} />
          </div>
          {people}
        </>
      );
  }
}

/** The people of this clone's history, and, on the person's click only, the forge's collaborators: two lists, never
 * merged (§12.2 item 8). */
function People({ start: s }: { start: TeamStart }) {
  const [all, setAll] = useState(false);
  const [forge, setForge] = useState<{ collaborators: Collaborators | null; refused: Refused | null } | null>(null);
  const [asking, setAsking] = useState(false);
  if (!s.repository && s.state !== "no_remote") return null;
  const a = s.authors;
  const list = all ? a.people : a.people.slice(0, SHOWN);
  const forgeName = s.kind === "gitea" ? "Gitea" : s.kind === "github" ? "GitHub" : null;
  const canAsk = (s.state === "ready" || s.state === "configured") && forgeName && s.repository;
  const as = s.signed_in?.account ? visible(accountWords(s.signed_in.account).split("/").pop() ?? "") : "";
  const ask = (e: MouseEvent) => {
    if (!trustedOk(e.nativeEvent)) return;
    setAsking(true);
    teamCommand("team", "people --forge")
      .then(
        (reply) => setForge(parseCollaborators(reply.data) ?? { collaborators: null, refused: { reason: "error", text: reply.text || W.unreadable } }),
        (err: unknown) => setForge({ collaborators: null, refused: { reason: "error", text: refusalText(err) } }),
      )
      .finally(() => setAsking(false));
  };
  return (
    <section className="ts-people" aria-labelledby="ts-people-h">
      <h3 className="team-sub ts-sub" id="ts-people-h">
        {W.people.title}
        <span className="chip">{W.people.chip}</span>
      </h3>
      {a.people.length ? (
        <>
          <p className="panel-note">{W.people.summary(a.people.length + a.more, a.commits)}</p>
          <ul className="team-rows">
            {list.map((p, i) => (
              <li className="team-row" key={i}>
                <span className="row-main">{visible(p.name)}</span>
                <span className="row-meta">{W.people.row(p.commits, p.last)}</span>
              </li>
            ))}
          </ul>
          {a.people.length > SHOWN && (
            <button type="button" className="btn btn-ghost btn-sm team-more" onClick={() => setAll(!all)}>
              {all ? W.people.showFewer : W.people.showAll(a.people.length)}
            </button>
          )}
          {(a.more > 0 || a.capped || a.shallow) && <p className="fine2">{[a.more > 0 ? W.people.more(a.more) : "", a.capped ? W.people.capped : "", a.shallow ? W.people.shallow : ""].filter(Boolean).join(" ")}</p>}
        </>
      ) : (
        <p className="panel-note">{W.people.none}</p>
      )}
      {canAsk &&
        (forge === null ? (
          <div className="ts-ask">
            <button type="button" className="btn btn-secondary btn-sm" disabled={asking} onClick={ask}>
              {asking ? (
                <>
                  <Icon name="loader-circle" className="spin" />
                  {W.people.asking}
                </>
              ) : (
                W.people.ask(forgeName)
              )}
            </button>
            <p className="fine2">{W.people.askFine(visible(s.host ?? ""), visible(slugOf(s.repository!)), as)}</p>
          </div>
        ) : forge.collaborators ? (
          <>
            <h4 className="ts-sub4">
              {W.people.onForge(forgeName)}
              <span className="chip">{W.people.fromHost(visible(s.host ?? ""))}</span>
            </h4>
            <ul className="team-rows">
              {forge.collaborators.people.map((c, i) => (
                <li className="team-row" key={i}>
                  <span className="row-main mono">{visible(c.login)}</span>
                  <span className="row-meta">{c.role ? visible(c.role) : W.people.collaborator}</span>
                </li>
              ))}
            </ul>
            {forge.collaborators.more && <p className="fine2">{W.people.forgeMore}</p>}
            <p className="fine2">{W.people.forgeFine(visible(s.host ?? ""))}</p>
          </>
        ) : (
          <p className="fine2 ts-said" role="status">
            {visible(forge.refused?.text ?? "")}
          </p>
        ))}
    </section>
  );
}

function Join({
  start: s,
  value,
  set,
  look,
  back,
}: {
  start: TeamStart;
  value: { remote: string; leadKey: string };
  set: (v: { remote: string; leadKey: string }) => void;
  look: (remote: string, leadKey: string) => void;
  back: () => void;
}) {
  const [need, setNeed] = useState(false);
  const go = () => {
    if (!value.remote.trim()) return setNeed(true);
    look(value.remote.trim(), value.leadKey.trim());
  };
  const enter = (e: KeyboardEvent<HTMLInputElement>) => e.key === "Enter" && e.nativeEvent.isTrusted && go();
  return (
    <>
      <Back word={W.backTeam} onClick={back} />
      <Title>{W.join.title}</Title>
      <Lede>{W.join.lede}</Lede>
      {s.state === "not_signed_in" && (
        <p className="note">
          <b>{W.join.signIn(visible(s.host ?? ""))}</b>
          {W.join.signInWhy}
        </p>
      )}
      <label className="ts-label" htmlFor="ts-join-remote">
        {W.facts.teamRepository}
      </label>
      <input
        id="ts-join-remote"
        className="field mono ts-field"
        value={value.remote}
        placeholder={W.join.placeholder(visible(s.host ?? "github.com"))}
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => (setNeed(false), set({ ...value, remote: e.target.value }))}
        onKeyDown={enter}
      />
      <label className="ts-label" htmlFor="ts-key">
        {W.join.key}
      </label>
      <input
        id="ts-key"
        className="field mono ts-field"
        value={value.leadKey}
        placeholder="SHA256:…"
        spellCheck={false}
        autoComplete="off"
        aria-describedby="ts-key-help"
        onChange={(e) => set({ ...value, leadKey: e.target.value })}
        onKeyDown={enter}
      />
      <p className="fine2" id="ts-key-help">
        {W.join.keyHelp}
      </p>
      <div className="detail-actions">
        <button type="button" className="btn btn-primary" onClick={go}>
          {W.join.look}
        </button>
      </div>
      {need && (
        <p className="fine2" role="status">
          {W.join.needAddress}
        </p>
      )}
    </>
  );
}

function TeamFacts({ plan }: { plan: TeamPlan }) {
  if (!plan.team) return null;
  return (
    <section className="ts-found" aria-label={W.found.label}>
      <Facts
        rows={[
          [W.found.team, visible(plan.team.name)],
          [W.found.leads, plan.team.leads.map((l) => visible(l)).join(", ")],
          [W.found.members, String(plan.team.members)],
        ]}
      />
      <p className="fine2">{W.found.unverified}</p>
    </section>
  );
}

function Plan({
  s,
  start,
  back,
  confirm,
  look,
}: {
  s: Extract<Screen, { kind: "plan" }>;
  start: TeamStart;
  back: () => void;
  confirm: () => Promise<void>;
  look: (verb: Verb, remote: string) => void;
}) {
  const p = s.plan;
  const slug = visible(slugOf(p.repository));
  const host = visible(hostOf(p.repository));
  const end = useRef<HTMLParagraphElement>(null);
  const gate = useAddGate(p.hash ?? "", end, p);
  const [busy, setBusy] = useState(false);
  const backWord = p.verb === "join" && start.state !== "configured" ? W.backJoin : W.backTeam;
  if (p.blocked) {
    if (p.blocked.reason === "already_team")
      return (
        <>
          <Back word={W.backTeam} onClick={back} />
          <Title>{W.blocked.already(slug)}</Title>
          <Lede>{W.blocked.alreadyLede(visible(p.team?.name ?? slugOf(p.repository).split("/").pop() ?? ""))}</Lede>
          <TeamFacts plan={p} />
          <p>{W.blocked.alreadyBody}</p>
          <div className="detail-actions">
            <button type="button" className="btn btn-primary" onClick={() => look("join", s.remote)}>
              {W.blocked.join}
            </button>
            <span className="grow" />
            <button type="button" className="btn btn-ghost" onClick={back}>
              {W.back}
            </button>
          </div>
        </>
      );
    return (
      <>
        <Back word={backWord} onClick={back} />
        <Title>{p.verb === "start" ? W.blocked.titleStart(slug) : W.blocked.titleJoin(slug)}</Title>
        <Err text={p.blocked.text} />
        {p.blocked.reason === "missing" && start.new_repository && (
          <p>
            <Out href={start.new_repository}>{W.blocked.make}</Out>
          </p>
        )}
        <p className="fine2">{W.blocked.nothing}</p>
        <div className="detail-actions">
          <button type="button" className="btn btn-secondary" onClick={back}>
            {W.back}
          </button>
        </div>
      </>
    );
  }
  const gateReason = gate.reason();
  const reason = gateReason?.startsWith("Read to the end") ? W.plan.readEnd : gateReason;
  const act = () => {
    if (busy) return;
    setBusy(true);
    void confirm().finally(() => setBusy(false));
  };
  const name = visible(p.verb === "join" && p.team ? p.team.name : (slugOf(p.repository).split("/").pop() ?? ""));
  return (
    <>
      <Back word={backWord} onClick={back} />
      <Title>{p.verb === "start" ? W.plan.titleStart(name) : W.plan.titleJoin(name)}</Title>
      <Lede>{W.plan.lede}</Lede>
      <Facts
        rows={[
          [W.plan.team, visible(p.repository)],
          [W.plan.says, p.found === "empty" ? W.plan.saysEmpty(visible(p.role ?? "")) : W.plan.saysTeam(visible(p.role ?? ""))],
          [W.plan.as, visible(accountWords(p.account))],
          p.scope?.length ? [W.plan.linked, W.plan.linkedWhat(p.scope.map((x) => visible(x.replace(/^repo:/, ""))).join(", "))] : null,
        ]}
      />
      <TeamFacts plan={p} />
      <ol className="ts-steps">
        {p.steps.map((st, i) => (
          <li className="ts-step" key={i}>
            <p className="ts-where">{W.plan.where(st.where, host)}</p>
            <p>{visible(st.what)}</p>
            {st.files.length > 0 && (
              <ul className="ts-files">
                {st.files.map((f, j) => (
                  <li className="mono" key={j}>
                    {visible(f)}
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ol>
      <h3 className="team-sub">{W.plan.notDone}</h3>
      <ul className="ts-not">
        {p.not_done.map((t, i) => (
          <li key={i}>{visible(t)}</li>
        ))}
      </ul>
      <p className="end-rule" ref={end}>
        {W.plan.end}
      </p>
      <div className="detail-actions">
        <button type="button" className="btn btn-ghost" onClick={back}>
          {W.back}
        </button>
        <span className="grow" />
        <Gated gate={gate} blocked={busy || !p.hash} onAct={act} className="btn btn-primary" describedBy="ts-why">
          {busy ? (
            <>
              <Icon name="loader-circle" className="spin" />
              {W.plan.working(p.verb, host)}
            </>
          ) : (
            <>
              {W.plan.confirm(p.verb)}
              <kbd>↵</kbd>
            </>
          )}
        </Gated>
      </div>
      <p className="reason ts-why" id="ts-why">
        {busy ? "" : (reason ?? "")}
      </p>
    </>
  );
}

function RefusedScreen({ s, back, again }: { s: Extract<Screen, { kind: "refused" }>; back: () => void; again: () => void }) {
  const p = s.plan;
  return (
    <>
      <Title>{p.verb === "start" ? W.refused.titleStart : W.refused.titleJoin}</Title>
      <Err text={s.refused.text} />
      <Facts
        rows={[
          [W.refused.onHost(visible(hostOf(p.repository))), W.refused.nothing],
          [W.refused.here, s.refused.reason === "stale_plan" ? W.refused.nothing : W.refused.stays],
          [W.refused.config, W.refused.unchanged],
        ]}
      />
      <div className="detail-actions">
        <button type="button" className="btn btn-secondary" onClick={back}>
          {W.refused.backTeam}
        </button>
        <span className="grow" />
        <button type="button" className="btn btn-primary" onClick={again}>
          {s.refused.reason === "stale_plan" ? W.refused.reread : W.refused.again}
        </button>
      </div>
    </>
  );
}

function Done({ start, done: d }: { start: TeamStart; done: TeamDone }) {
  const slug = visible(slugOf(d.repository));
  const host = visible(hostOf(d.repository));
  return (
    <>
      <Title>{d.verb === "start" ? W.done.titleStart(slug.split("/").pop() ?? slug) : W.done.titleJoin(slug)}</Title>
      <Lede>{d.verb === "start" ? W.done.ledeStart(visible(start.repository ?? start.project)) : W.done.ledeJoin}</Lede>
      <Facts
        rows={[
          [W.refused.onHost(host), W.done.commit(visible(d.commit), visible(d.branch))],
          [W.done.config, d.config_written ? W.done.written(visible(d.config_file)) : W.done.notWritten],
        ]}
      />
      {!d.config_written && (
        <p className="note">
          <b>{W.done.notWrittenNote}</b>
          {W.done.notWrittenWhy}
        </p>
      )}
      <h3 className="team-sub">{W.done.next}</h3>
      <ol className="ts-next">
        {d.next.map((x, i) => (
          <li key={i}>
            <p>
              {visible(x.what)}
              {x.text ? ` ${visible(x.text)}` : ""}
              {x.link && (
                <>
                  {" "}
                  <Out href={x.link}>{W.done.open}</Out>
                </>
              )}
            </p>
            {x.copy && <Command text={x.copy} label={W.done.copy} prompt={!/^(SHA256|ssh-|https|"team")/.test(x.copy)} />}
          </li>
        ))}
      </ol>
      <div className="detail-actions">
        <span className="grow" />
        <button
          type="button"
          className="btn btn-primary"
          onClick={(e) => {
            if (!trustedOk(e.nativeEvent)) return;
            openPage(null);
            void controller?.newChat();
          }}
        >
          {W.done.newChat}
          <kbd>↵</kbd>
        </button>
      </div>
    </>
  );
}
