// Directives (KNOWLEDGE-CORE-2 §8.3, §10.3): what the leads asked every agent to follow, newest state first; open one
// as text (`/team show`), mute or unmute it for yourself, allow a held one; a lead writes a new one here. A directive is
// a lead's text: shown as text (`visible`, `visibleLines`), never as HTML or Markdown, and never an instruction to the
// page.
import { useState } from "react";
import { refusalText } from "../../state/dialogs";
import { visible, visibleLines } from "../../text/visible";
import { directiveArgs, type DirectiveRow, type DirectiveState, type TeamStatus } from "./data";
import { teamCommand } from "./state";
import { PersonLink } from "./Team";
import { useAct } from "./useAct";

const STATE_WORDS: Record<DirectiveState, string> = { new: "New", live: "Live", muted: "Muted", expired: "Expired", replaced: "Replaced by a newer one", held: "Held: suspicious text" };
const ORDER: DirectiveState[] = ["held", "new", "live", "muted", "expired", "replaced"];
const TITLE_MAX = 80;
const BODY_MAX = 1200;

export function Directives({ status, reload }: { status: TeamStatus; reload: () => void }) {
  const act = useAct(reload);
  const rows = [...status.directives].sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state));
  return (
    <div className="directives">
      <p className="team-lede">
        Each live directive's title goes into every agent's instructions at the start of a turn; its body only when the agent opens it.
      </p>
      <div className="team-live visually-hidden" aria-live="polite">
        {act.said}
      </div>
      {act.busy && (
        <p className="row-meta" role="status">
          Working…
        </p>
      )}
      {act.error && (
        <p className="page-error" role="alert">
          {visible(act.error)}
        </p>
      )}
      {rows.length === 0 ? (
        <p className="empty-line">No directives.</p>
      ) : (
        <ul className="team-rows">
          {rows.map((d) => (
            <Row key={d.key} d={d} act={act.act} busy={act.busy} />
          ))}
        </ul>
      )}
      {status.role === "lead" && <NewDirective reload={reload} />}
    </div>
  );
}

function Row({ d, act, busy }: { d: DirectiveRow; act: (e: Event, name: string, args: string, done?: string) => boolean; busy: boolean }) {
  const [text, setText] = useState<{ body: string | null; error: string | null } | null>(null);
  const id = d.key.replace(/^directive:/, "");
  const panel = `dir-${id.replace(/[^a-zA-Z0-9]/g, "-")}`;
  const open = () => {
    if (text) return setText(null);
    setText({ body: null, error: null });
    teamCommand("team", `show ${id}`).then(
      (r) => setText({ body: r.text, error: null }),
      (e) => setText({ body: null, error: refusalText(e) }),
    );
  };
  const muted = d.state === "muted";
  const past = d.state === "expired" || d.state === "replaced";
  return (
    <li className={`team-row dir-row${past || muted ? " is-quiet" : ""}`}>
      <span className="row-main">
        {visible(d.title)}
        {d.priority === "important" && <span className="chip chip-warn">important</span>}
      </span>
      <span className="row-meta">
        <span className={d.state === "new" || d.state === "held" ? "tone-attn" : undefined}>{STATE_WORDS[d.state]}</span> · by <PersonLink acct={d.author} /> ·
        from {visible(d.valid_from)}
        {d.valid_to ? ` to ${visible(d.valid_to)}` : ""}
        {d.applies ? " · applies here" : " · not for this project"}
      </span>
      <span className="row-acts">
        <button type="button" className="btn btn-ghost btn-sm" aria-expanded={text !== null} aria-controls={panel} onClick={open}>
          {text ? "Close" : "Open as text"}
        </button>
        {d.state === "held" ? (
          <button type="button" className="btn btn-secondary btn-sm" disabled={busy} onClick={(e) => act(e.nativeEvent, "team", `allow ${id}`, "Allowed.")}>
            Allow
          </button>
        ) : !past ? (
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            disabled={busy}
            onClick={(e) => act(e.nativeEvent, "team", `${muted ? "unmute" : "mute"} ${id}`, muted ? "Unmuted." : "Muted for you.")}
          >
            {muted ? "Unmute" : "Mute"}
          </button>
        ) : null}
      </span>
      {text && (
        <div className="dir-text" id={panel}>
          {text.error ? (
            <p className="page-error" role="alert">
              {visible(text.error)}
            </p>
          ) : text.body === null ? (
            <p className="row-meta">Reading…</p>
          ) : (
            <pre className="row-pre">{visibleLines(text.body)}</pre>
          )}
        </div>
      )}
    </li>
  );
}

function NewDirective({ reload }: { reload: () => void }) {
  const act = useAct(() => {
    setTitle("");
    setBody("");
    reload();
  });
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [team, setTeam] = useState(false);
  const [important, setImportant] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <form className="dir-form" aria-labelledby="dir-form-head" onSubmit={(e) => e.preventDefault()}>
      <h3 id="dir-form-head" className="team-sub">
        New directive
      </h3>
      <label className="dir-field">
        <span>Title</span>
        <input className="field" value={title} maxLength={TITLE_MAX} required onChange={(e) => setTitle(e.target.value)} />
      </label>
      <label className="dir-field">
        <span>Body</span>
        <textarea className="field" value={body} maxLength={BODY_MAX} rows={5} required onChange={(e) => setBody(e.target.value)} />
      </label>
      <fieldset className="dir-field">
        <legend>Applies to</legend>
        <label>
          <input type="radio" name="dir-scope" checked={!team} onChange={() => setTeam(false)} /> This project's repository
        </label>
        <label>
          <input type="radio" name="dir-scope" checked={team} onChange={() => setTeam(true)} /> The whole team
        </label>
      </fieldset>
      <label className="field-check">
        <input type="checkbox" checked={important} onChange={(e) => setImportant(e.target.checked)} /> Important
      </label>
      {act.busy && (
        <p className="row-meta" role="status">
          Working…
        </p>
      )}
      {(problem ?? act.error) && (
        <p className="page-error" role="alert">
          {visible(problem ?? act.error ?? "")}
        </p>
      )}
      <div className="team-live visually-hidden" aria-live="polite">
        {act.said}
      </div>
      <div>
        <button
          type="submit"
          onClick={(e) => {
            const a = directiveArgs({ title, body, team, important });
            if ("error" in a) return setProblem(a.error);
            setProblem(null);
            act.act(e.nativeEvent, "directive", a.args, "Directive sent. Members see it after their next sync.");
          }}
          className="btn btn-primary"
          disabled={act.busy}
        >
          Send to every agent
        </button>
      </div>
    </form>
  );
}
