// The one reconnecting banner (UI-DESIGN-2 §6.7): at the top of the chat, only while the connection is down. The
// draft stays editable; Send and the ask's buttons wait with the reason in their title. Back: a toast says so.
import { useEffect, useRef, useState } from "react";
import { toast } from "../state/app";
import { connection, useStore } from "../state/store";
import { controller } from "../start";

export function Connection() {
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
