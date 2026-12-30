// What going back will change, before it does (docs/design/REWIND.md §7, §9.2; the approved mock ui-mock-3/rewind.html):
// the sheet of Go back and of Edit's Send, the list of messages of a bare `/rewind`, and the question of Try again. A
// path, a command, a server and a message are hostile text: drawn as text, through `visible`. The act is the engine's,
// which judges every file again; a person's own click or key sends it (`trustedOk`).
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { FileBack, RewindPlan, RewindTurn, RewindWhat } from "../gen";
import { Files, leftRows, NoCopies } from "../render/Rewind";
import { errorText } from "../state/app";
import { many, SAY, totals } from "../state/rewind";
import { visible } from "../text/visible";
import { afterGoing, again, goBack, lookAgain, openList, openTurn, Refused } from "../views/rewind";
import { closeSheet, Frame, type Sheet } from "./ChatSheets";
import { trustedOk } from "./gesture";

type RewindSheetProps = Extract<Sheet, { kind: "rewind" }>;

/** The focus goes back to the word that opened the sheet, else to the editor. */
function useReturn(): void {
  const [opener] = useState(() => document.activeElement as HTMLElement | null);
  useEffect(
    () => () => {
      if (document.activeElement && document.activeElement !== document.body) return;
      if (opener?.isConnected && opener !== document.body) opener.focus({ preventScroll: true });
      else document.querySelector<HTMLElement>('form[aria-label="Composer"] textarea')?.focus({ preventScroll: true });
    },
    [opener],
  );
}

const Cancel = () => (
  <button type="button" className="btn btn-ghost" onClick={() => closeSheet()}>
    {SAY.cancel}
  </button>
);

/** The first rows, and the rest one press away; `more` of them the engine did not list. */
function Some({ rows, more = 0, few = 8 }: { rows: { path: string; note?: string }[]; more?: number; few?: number }) {
  const [open, setOpen] = useState(rows.length <= few + 2);
  return (
    <>
      <Files rows={open ? rows : rows.slice(0, few)} />
      {!open && (
        <button type="button" className="link rw-more" onClick={() => setOpen(true)}>
          {SAY.showAll(rows.length)}
        </button>
      )}
      {open && more > 0 && <p className="fine">{SAY.more(more)}</p>}
    </>
  );
}

const CHOICES: [RewindWhat, string][] = [
  ["all", SAY.all],
  ["chat", SAY.chat],
  ["files", SAY.files],
];

function Choice({ what, set }: { what: RewindWhat; set: (w: RewindWhat) => void }) {
  const group = useRef<HTMLDivElement>(null);
  const onKeyDown = (e: KeyboardEvent) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: 2, ArrowUp: 2 }[e.key];
    if (!step) return;
    e.preventDefault();
    const at = (CHOICES.findIndex(([w]) => w === what) + step) % 3;
    set(CHOICES[at]![0]);
    group.current?.querySelectorAll<HTMLElement>("[role=radio]")[at]?.focus();
  };
  return (
    <div ref={group} className="seg rw-seg" role="radiogroup" aria-label={SAY.choice} onKeyDown={onKeyDown}>
      {CHOICES.map(([w, text]) => (
        <button key={w} type="button" role="radio" aria-checked={w === what} tabIndex={w === what ? 0 : -1} onClick={() => set(w)}>
          {text}
        </button>
      ))}
    </div>
  );
}

const Fact = ({ label, children }: { label: string; children: ReactNode }) => (
  <div className="facts-row">
    <dt>{label}</dt>
    <dd>{children}</dd>
  </div>
);

const Commands = ({ plan }: { plan: RewindPlan }) => (
  <pre className="ask-cmd rw-cmds" tabIndex={0} aria-label={SAY.commands}>
    {plan.commands.map(visible).join("\n")}
    {plan.commands_count > plan.commands.length && `\n${SAY.more(plan.commands_count - plan.commands.length)}`}
  </pre>
);

const Outside = ({ plan }: { plan: RewindPlan }) =>
  plan.outside.map((o, i) => (
    <p key={i}>
      {o.server !== null && `${visible(o.server)}: `}
      <code>{visible(o.tool)}</code>, {many(o.calls, "call")}
    </p>
  ));

/** What stays done, whatever is chosen. */
function Stays({ plan: p }: { plan: RewindPlan }) {
  const [open, setOpen] = useState(p.commands_count < 3);
  const seen = p.by_commands;
  const ran = p.commands_count > 0;
  if (!(ran || seen.paths.length || p.commits.length || p.outside.length || p.children || p.record)) return null;
  return (
    <>
      <h3 className="ch-dlg-sub">{SAY.never}</h3>
      <dl className="facts rw-facts">
        {ran && (
          <Fact label={SAY.commands}>
            <p>{SAY.commandsRan(p.commands_count)}</p>
            {open ? (
              <Commands plan={p} />
            ) : (
              <button type="button" className="link rw-more" onClick={() => setOpen(true)}>
                {SAY.showCommands(p.commands_count)}
              </button>
            )}
            {p.running && <p>{SAY.running}</p>}
            {!seen.watched && <p>{SAY.unwatched}</p>}
          </Fact>
        )}
        {(seen.paths.length > 0 || (ran && seen.watched)) && (
          <Fact label={SAY.seen}>
            {seen.paths.length > 0 && <Some rows={seen.paths.map((path) => ({ path }))} few={5} />}
            {seen.cut && <p>{SAY.seenCut}</p>}
            <p className="fine">{seen.paths.length ? SAY.seenWhy : SAY.seenNone}</p>
          </Fact>
        )}
        {p.commits.length > 0 && (
          <Fact label={SAY.commits}>
            <p>
              <code>{visible(p.commits.join(", "))}</code>
            </p>
            <p className="fine">{SAY.commitsWhy}</p>
          </Fact>
        )}
        {p.outside.length > 0 && (
          <Fact label={SAY.outside}>
            <Outside plan={p} />
          </Fact>
        )}
        {p.children > 0 && (
          <Fact label={SAY.children}>
            <p>{SAY.childrenRan(p.children)}</p>
          </Fact>
        )}
        {p.record && (
          <Fact label={SAY.record}>
            <p>{p.record === "published" ? SAY.published : SAY.waiting}</p>
          </Fact>
        )}
      </dl>
    </>
  );
}

const backRows = (files: FileBack[]) => files.map((f) => ({ path: f.path, note: f.how === "remove" ? SAY.made : undefined }));
/** Nothing here has a copy (a chat from before 0.3.2): only the chat can go back. */
const noCopies = (p: RewindPlan) => !p.back.length && !p.changed.length && p.left.length > 0 && p.left.every((f) => f.why === "before");

export function RewindSheet({ s }: { s: RewindSheetProps }) {
  useReturn();
  const [plan, setPlan] = useState(s.plan);
  const [first, setFirst] = useState(s.first);
  const [what, setWhat] = useState<RewindWhat>(!s.edit && noCopies(s.plan) ? "chat" : "all");
  const [force, setForce] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const { back, changed, left } = totals(plan);
  const chat = what !== "files";
  const files = what !== "chat";
  const total = back + (force ? changed : 0);
  const stay = (force ? 0 : changed) + left;

  const refused = async (e: unknown) => {
    if (!(e instanceof Refused) || !e.old) return setNote(e instanceof Refused ? e.message : errorText(e));
    // What was shown is old: the sheet shows how it is now, and the person decides again.
    try {
      const now = await lookAgain(plan.turn);
      setPlan(now.plan);
      setFirst(now.first);
      setForce(false);
      setNote(e.old === "list" ? SAY.newChat : SAY.newFiles);
    } catch (x) {
      setNote(x instanceof Refused ? x.message : errorText(x));
    }
  };
  const go = async (e: Event) => {
    if (!trustedOk(e) || busy) return;
    setBusy(true);
    try {
      if (s.edit) {
        await s.edit.send!({ plan, force });
        closeSheet();
      } else {
        const went = await goBack(plan, what, force);
        closeSheet();
        afterGoing(went);
      }
    } catch (x) {
      await refused(x);
      setBusy(false);
    }
  };

  const changedRows = backRows(plan.changed);
  return (
    <Frame
      className="rw-dlg"
      title={SAY.head(visible(plan.turn.prompt))}
      actions={
        <>
          {s.list ? (
            <button type="button" className="btn btn-ghost" onClick={() => void openList()}>
              {SAY.toList}
            </button>
          ) : (
            <Cancel />
          )}
          <span className="grow" />
          {s.list && <Cancel />}
          <button type="button" className="btn btn-primary" disabled={busy || note === SAY.twenty || (s.edit && !s.edit.send) || (!chat && !total)} aria-busy={busy} onClick={(e) => void go(e.nativeEvent)}>
            {s.edit ? SAY.goSend : chat ? SAY.back : SAY.goFiles}
          </button>
        </>
      }
    >
      {note && (
        <p className="rw-note" role="alert">
          {note}
        </p>
      )}
      <p className="ask-ctx">{chat ? SAY.leaves(plan.turns) : SAY.chatStays}</p>
      {!s.edit && <Choice what={what} set={setWhat} />}
      {!files && <p className="rw-says">{SAY.filesStay}</p>}
      {files && total > 0 && (
        <>
          <h3 className="ch-dlg-sub">{SAY.put(total)}</h3>
          <Some key={`${plan.turn.is}${force}`} rows={[...backRows(plan.back), ...(force ? changedRows : [])]} more={plan.more[0] + (force ? plan.more[1] : 0)} />
        </>
      )}
      {files && !total && !stay && <p className="rw-says">{SAY.nothing}</p>}
      {files && stay > 0 && <h3 className="ch-dlg-sub">{SAY.not(stay)}</h3>}
      {files && changed > 0 && (
        <>
          {!force && (
            <>
              <p className="rw-says">{SAY.changed}</p>
              <Some key={plan.turn.is} rows={plan.changed.map(({ path }) => ({ path }))} more={plan.more[1]} />
            </>
          )}
          {plan.force && (
            <label className="field-check rw-check">
              <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} />
              <span>
                {SAY.these}. <span className="fine">{s.edit ? SAY.theseNow : SAY.theseWhy}</span>
              </span>
            </label>
          )}
        </>
      )}
      {files && left > 0 && (
        <>
          {changed > 0 && !force && <p className="rw-says">{SAY.left}</p>}
          <Some key={`left${plan.turn.is}`} rows={leftRows(plan.left)} more={plan.more[2]} few={6} />
          <NoCopies />
        </>
      )}
      <Stays plan={plan} />
      <div className="rw-foot-words">
        <p className="fine">{SAY.fixed}</p>
        <p className="fine">{s.edit ? SAY.redoNever : SAY.redoUntil}</p>
        {chat && first && (
          <p className="fine">
            {SAY.first} {!s.edit && SAY.firstRedo}
          </p>
        )}
      </div>
    </Frame>
  );
}

/** Try again on an answer that ran a command or reached another service. */
export function AgainSheet({ s: { plan, first } }: { s: Extract<Sheet, { kind: "again" }> }) {
  useReturn();
  return (
    <Frame
      className="rw-dlg"
      title={SAY.askAgain}
      actions={
        <>
          <Cancel />
          <span className="grow" />
          <button type="button" className="btn btn-primary" onClick={(e) => trustedOk(e.nativeEvent) && (closeSheet(), void again(true))}>
            {SAY.again}
          </button>
        </>
      }
    >
      <p className="ask-ctx">{SAY.askAgainWhy}</p>
      {plan.commands_count > 0 && <Commands plan={plan} />}
      <div className="rw-says">
        <Outside plan={plan} />
        {plan.children > 0 && <p>{SAY.childrenRan(plan.children)}</p>}
      </div>
      <p className="fine rw-foot-words">
        {SAY.askAgainGone}
        {first && ` ${SAY.first}`}
      </p>
    </Frame>
  );
}

const time = (at: number) => new Date(at * 1000).toLocaleString("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** `/rewind` with no number: the person's messages, newest first. */
export function RewindListSheet({ s: { turns, first } }: { s: Extract<Sheet, { kind: "rewind-list" }> }) {
  useReturn();
  const facts = (t: RewindTurn) =>
    [t.at && time(t.at), t.edits && many(t.edits, "file"), t.commands && `ran ${many(t.commands, "command")}`, t.outside && "reached another service"].filter(Boolean).join(" · ");
  return (
    <Frame className="rw-dlg" title={SAY.list} actions={<Cancel />}>
      <ul className="rw-list">
        {turns.map((t) => (
          <li key={t.is}>
            <button type="button" className="rw-pick" onClick={() => void openTurn(t, first)}>
              <span className="rw-pick-t">{visible(t.prompt)}</span>
              <span className="rw-pick-m">{facts(t)}</span>
            </button>
          </li>
        ))}
      </ul>
    </Frame>
  );
}
