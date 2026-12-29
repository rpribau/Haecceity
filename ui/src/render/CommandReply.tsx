// The reply of a slash command: markdown when the command says so, else plain text. `/permissions`, `/tasks`,
// `/context` and `/btw` are drawn from their data (V0.3.2-PART-B.md §3.1, §3.2, §3.4, §3.5): rows with a button that
// sends the command, a table, a side question.
import { useEffect, useRef, useState } from "react";
import type { JsonValue } from "../gen";
import { Icon } from "../icons/Icon";
import { controller } from "../start";
import { commandInTurn, errorText } from "../state/app";
import { visible } from "../text/visible";
import { Lines } from "./Lines";
import { Markdown } from "./Markdown";

/** A padded column of 4 spaces or more as 3: `visible` marks such a run (`␠×4`), and here it is the harness's padding. */
const columns = (text: string) => text.replace(/(\S) {4,}(?=\S)/g, "$1   ");
const grouped = (n: number) => n.toLocaleString("en-US");

interface Always {
  n: number;
  trust: boolean;
  what: string;
}

const GROUPS = [
  { trust: false, title: 'allowed for this chat (you answered "always")' },
  { trust: true, title: 'allowed until Haecceity closes (you answered "always" to a trust question)' },
];

/** Rows with a button that sends `/name args`: the engine's words for each row it answered for (`field` of the reply's
 *  data), by number. */
function useRows(name: string, field: string) {
  const [done, setDone] = useState<ReadonlyMap<number, string>>(new Map());
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const list = useRef<HTMLDivElement>(null);

  // The pressed button is gone: the keyboard goes on from the next one, else from the list.
  useEffect(() => {
    if (done.size) (list.current?.querySelector<HTMLElement>("button") ?? list.current)?.focus();
  }, [done]);

  const send = async (args: string) => {
    if (busy || !controller) return;
    setBusy(true);
    setError("");
    try {
      const reply = await commandInTurn(controller, name, args);
      const rows = ((reply.data ?? {}) as Record<string, { n: number; text: string }[] | undefined>)[field];
      if (reply.is_error || !rows) setError(reply.text);
      else setDone((was) => new Map([...was, ...rows.map((r) => [r.n, r.text] as const)]));
    } catch (e) {
      setError(errorText(e));
    }
    setBusy(false);
  };
  return { done, error, busy, list, send };
}

const Refused = ({ error }: { error: string }) =>
  error ? (
    <p className="reply-line reply-bad" role="alert">
      {visible(error)}
    </p>
  ) : null;

function Permissions({ text, always }: { text: string; always: Always[] }) {
  const { done: taken, error, busy, list, send } = useRows("permissions", "revoked");
  const left = always.filter((a) => !taken.has(a.n));
  const take = (which: string) => void send(`revoke ${which}`);

  return (
    <div ref={list} tabIndex={-1}>
      {!always.length && <p className="reply-line">nothing is allowed for this chat beyond the rules</p>}
      {GROUPS.map(({ trust, title }) => {
        const rows = always.filter((a) => a.trust === trust);
        if (!rows.length) return null;
        return (
          <section className="reply-part" key={title}>
            <h3>{title}</h3>
            <ul className="reply-list">
              {rows.map((a) => (
                <li className="reply-row" key={a.n}>
                  <span className="reply-what">
                    <code className={taken.has(a.n) ? "reply-gone" : undefined}>{visible(a.what)}</code>
                  </span>
                  {taken.has(a.n) ? (
                    <span className="reply-side" role="status">
                      {visible(taken.get(a.n)!)}
                    </span>
                  ) : (
                    <button type="button" className="btn btn-sm" aria-disabled={busy} aria-label={`Take back: ${visible(a.what)}`} onClick={() => take(String(a.n))}>
                      Take back
                    </button>
                  )}
                </li>
              ))}
            </ul>
          </section>
        );
      })}
      <Refused error={error} />
      {left.length > 1 && (
        <button type="button" className="btn btn-ghost btn-sm" aria-disabled={busy} onClick={() => take("all")}>
          Take all back
        </button>
      )}
      <details className="reply-rules">
        <summary className="act">
          <Icon name="chevron-right" className="icon-sm chev" />
          <span className="verb">The mode and the rules</span>
        </summary>
        <Lines text={text} />
      </details>
    </div>
  );
}

interface Context {
  used: number | null;
  window: number;
  percent: number | null;
  parts: { id: string; tokens: number; count?: number }[];
  largest: { tool: string; arg: string; tokens: number }[];
}

const PARTS: Record<string, string> = {
  system: "system prompt",
  memory: "of it: memory",
  map: "of it: knowledge map",
  tools: "tools",
  mcp_tools: "of it: MCP",
  user: "your messages",
  attached: "attached",
  assistant: "answers and thinking",
  tool_results: "tool results",
  pictures: "pictures",
};

function ContextParts({ first, data }: { first: string; data: Context }) {
  const { used, window, percent, parts, largest } = data;
  return (
    <>
      <p className="reply-line reply-lead">{used === null ? visible(first) : `context: ${grouped(used)} / ${grouped(window)} tokens (${percent}%)`}</p>
      <table className="reply-parts">
        <caption className="visually-hidden">What fills the context window, in tokens, estimated</caption>
        <tbody>
          {parts.map((p) => {
            const name = PARTS[p.id] ?? p.id;
            return (
              <tr key={p.id} className={name.startsWith("of it") ? "reply-sub" : undefined}>
                <th scope="row">
                  {name}
                  {p.count !== undefined && ` (${p.count})`}
                </th>
                <td>{grouped(p.tokens)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {largest.length > 0 && (
        <section className="reply-part">
          <h3>largest tool results</h3>
          <ul className="reply-list">
            {largest.map((l, i) => (
              <li className="reply-row" key={i}>
                <span className="reply-what">
                  {visible(l.tool)} <code>{visible(l.arg)}</code>
                </span>
                <span className="reply-side">{grouped(l.tokens)}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      <p className="reply-side">estimated: characters / 4, so the parts do not add up to the line above</p>
    </>
  );
}

interface Tasks {
  running: { agent: string; label: string; seconds: number }[];
  background: { n: number; command: string; seconds: number }[];
  subagents: { runs: number; tokens: number; last: { agent: string; label: string; status: string; steps: number; seconds: number; tokens: number }[] } | null;
}

/** When the reply was made: `started 0:41 ago`, `started 1:02:03 ago`. */
function started(seconds: number): string {
  const two = (n: number) => String(n).padStart(2, "0");
  const minutes = Math.floor(seconds / 60);
  const clock = minutes < 60 ? `${minutes}:${two(seconds % 60)}` : `${Math.floor(minutes / 60)}:${two(minutes % 60)}:${two(seconds % 60)}`;
  return `started ${clock} ago`;
}
const counted = (n: number, one: string) => `${grouped(n)} ${one}${n === 1 ? "" : "s"}`;

const Worker = ({ agent, label }: { agent: string; label: string }) => (
  <span className="reply-what">
    <b>{visible(agent)}</b> {visible(label)}
  </span>
);

function TaskRows({ text, data }: { text: string; data: Tasks }) {
  const { running, background, subagents } = data;
  const { done: stopped, error, busy, list, send } = useRows("tasks", "stopped");
  if (!running.length && !background.length && !subagents) return <p className="reply-line">{visible(text)}</p>;
  return (
    <div ref={list} tabIndex={-1}>
      {running.length > 0 && (
        <section className="reply-part">
          <h3>running now</h3>
          <ul className="reply-list">
            {running.map((r, i) => (
              <li className="reply-row" key={i}>
                <Worker {...r} />
                <span className="reply-side">{started(r.seconds)}</span>
              </li>
            ))}
          </ul>
          <p className="reply-side">Esc stops the running turn and its subagents</p>
        </section>
      )}
      {background.length > 0 && (
        <section className="reply-part">
          <h3>background commands (left running by bash)</h3>
          <ul className="reply-list">
            {background.map((b) => (
              <li className="reply-row" key={b.n}>
                <span className="reply-what">
                  <code className={stopped.has(b.n) ? "reply-gone" : undefined}>{visible(b.command)}</code>
                </span>
                {stopped.has(b.n) ? (
                  <span className="reply-side" role="status">
                    stopped
                  </span>
                ) : (
                  <>
                    <span className="reply-side">{started(b.seconds)}</span>
                    <button type="button" className="btn btn-sm" aria-disabled={busy} aria-label={`Stop: ${visible(b.command)}`} onClick={() => void send(`stop ${b.n}`)}>
                      Stop
                    </button>
                  </>
                )}
              </li>
            ))}
          </ul>
          <Refused error={error} />
        </section>
      )}
      {subagents && (
        <section className="reply-part">
          <h3>
            subagents of this chat ({counted(subagents.runs, "run")}, {grouped(subagents.tokens)} tokens)
          </h3>
          <ul className="reply-list">
            {subagents.last.map((c, i) => (
              <li className="reply-row" key={i}>
                <Worker {...c} />
                <span className="reply-side">
                  {visible(c.status.replaceAll("_", " "))} · {counted(c.steps, "step")} · {grouped(c.seconds)} s · {grouped(c.tokens)} tokens
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

function Body({ name, text, data }: { name: string; text: string; data?: JsonValue }) {
  const said = data as { text?: string; always?: Always[]; parts?: Context["parts"]; background?: Tasks["background"] } | null | undefined;
  if (name === "permissions" && said?.always) return <Permissions text={said.text ?? ""} always={said.always} />;
  if (name === "tasks" && said?.background) return <TaskRows text={text} data={data as unknown as Tasks} />;
  if (name === "context" && said?.parts?.length) return <ContextParts first={text.split("\n")[0]!} data={data as unknown as Context} />;
  return <Lines text={columns(text)} />;
}

interface AsideData {
  question: string;
  usage?: { total_tokens: number } | null;
}

/** `/btw`: a row of its own, marked: no part of the chat, and gone on reload. With no text it waits. */
function Aside({ text, isError, data }: { text: string; isError: boolean; data: AsideData }) {
  const { question, usage } = data;
  return (
    <section className="command-reply reply-aside" aria-label="aside" aria-busy={!text}>
      <p className="reply-side">aside</p>
      <p className="reply-line reply-lead">{visible(question)}</p>
      <div role="status">
        {!text && (
          <p className="reply-side">
            <Icon name="loader-circle" className="icon-sm spin" /> Answering.
          </p>
        )}
        {text && (isError ? <p className="reply-line reply-bad">{visible(text)}</p> : <Markdown text={text} />)}
      </div>
      {text && !isError && <p className="reply-side">{usage ? `${grouped(usage.total_tokens)} tokens · ` : ""}gone when you reload the page</p>}
    </section>
  );
}

export function CommandReply({ name, format, text, isError, data }: { name: string; format: string; text: string; isError: boolean; data?: JsonValue }) {
  if (name === "btw" && (data as Partial<AsideData> | null | undefined)?.question) return <Aside text={text} isError={isError} data={data as unknown as AsideData} />;
  return (
    <section className={`command-reply${isError ? " command-error" : ""}`} aria-label={`/${visible(name)} reply`}>
      <div className="command-name">
        /{visible(name)}
        {isError ? " (error)" : ""}
      </div>
      {format === "markdown" ? <Markdown text={text} /> : <Body name={isError ? "" : name} text={text} data={data} />}
    </section>
  );
}
