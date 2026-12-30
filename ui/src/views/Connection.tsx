// The one reconnecting banner (UI-DESIGN-2 §6.7): at the top of the chat, only while the connection is down. The
// draft stays editable; Send and the ask's buttons wait with the reason in their title. Back: a toast says so. In the
// app the line says that the engine stopped, in every place (DESKTOP-APP.md, the mock desktop.html).
import { useEffect, useRef, useState } from "react";
import { toast } from "../state/app";
import { connection, useStore } from "../state/store";
import { controller } from "../start";
import { Icon } from "../icons/Icon";
import { visibleLines } from "../text/visible";
import { inApp } from "../wire/app";

/** Only a person starts the engine again. Nothing counts down, and nothing is said once it is back: the step that ran
 * is lost. */
function Engine() {
  const { status, end, message } = useStore(connection, (s) => s);
  if (!end || (status !== "stopped" && status !== "connecting")) return null;
  const why = end.end === "stopped" ? end.detail.trim() : "";
  return (
    <div className="connection-banner" role="status">
      {status === "stopped" ? <span className="banner-dot" aria-hidden="true" /> : <Icon name="loader-circle" className="spin" />}
      <div className="grow">
        {status === "stopped" ? "The engine stopped. Your chats are saved up to the last step." : (message ?? "Connecting…")}
        {status === "stopped" && why && (
          <details className="banner-why">
            <summary>What it said last</summary>
            <pre>{visibleLines(why)}</pre>
          </details>
        )}
      </div>
      {status === "stopped" && (
        <button type="button" className="btn btn-ghost btn-sm" onClick={() => void controller?.startAgain()}>
          Start again
        </button>
      )}
    </div>
  );
}

/** At start-up, above the project's name and on the set-up: keys that live in the shell are not here. */
export function ShellUnread() {
  const unread = useStore(connection, (s) => s.shellUnread === true);
  if (!unread) return null;
  return (
    <p className="notice notice-startup notice-warn shell-unread" role="status">
      <Icon name="triangle-exclamation-point" />
      <span>
        <span className="visually-hidden">Warning at startup: </span>
        Haecceity could not read your shell’s settings. Keys you set in your shell are missing, and servers that start with npx may
        fail. To have them, quit Haecceity and run hae app in a terminal.
      </span>
    </p>
  );
}

function Reconnecting() {
  const state = useStore(connection, (s) => s);
  const [now, setNow] = useState(Date.now());
  const was = useRef(state.status);
  useEffect(() => {
    if (was.current === "reconnecting" && state.status === "ready") toast("Connected again. Nothing was lost.");
    was.current = state.status;
  }, [state.status]);
  useEffect(() => {
    if (state.status !== "reconnecting") return;
    const t = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(t);
  }, [state.status]);
  if (state.status !== "reconnecting") return null;
  const seconds = Math.max(0, Math.ceil(((state.retry?.at ?? now) - now) / 1000));
  return (
    <div className="connection-banner" role="status">
      <span className="banner-dot" aria-hidden="true" />
      <span className="grow">
        <b>
          Reconnecting to <code>hae serve</code>
        </b>{" "}
        · attempt {state.retry?.attempt ?? 1}
        {seconds > 0 ? `, next in ${seconds} s` : ""}. Your session keeps running there; nothing is lost.
      </span>
      <button type="button" className="btn btn-ghost btn-sm" onClick={() => controller?.retryNow()}>
        Retry now
      </button>
    </div>
  );
}

export const Connection = inApp
  ? Engine
  : () => (
      <>
        <Engine />
        <Reconnecting />
      </>
    );
