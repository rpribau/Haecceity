// Settings › Connections (UI-DESIGN-2 §5.3.2, from 0.2's MCP tab): each MCP server with its status in words (live
// from `McpStatusChanged`), sign-in state, origin and file (S1), the failure's cause and stderr as text; Reconnect
// (`McpRestart`); "Use it in this project" (`/mcp enable|disable`, remembered for this project and applied when the
// next chat starts, never written to the config) on a trusted gesture; a project server waiting for approval links
// to Review. Signing in happens in a terminal (`hae mcp login`): no token passes through the page.
import { useState } from "react";
import type { McpFailure, McpStatus } from "../../gen";
import { trustedOk } from "../../dialogs/gesture";
import { commandFor } from "../../state/app";
import { openPage, refusalText } from "../../state/dialogs";
import { slot, useStore } from "../../state/store";
import { trustView } from "../../state/trust";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import type { McpRow } from "./data";
import { How, OriginChip } from "./Row";

const CAUSE: Record<McpFailure, string> = {
  not_found: "The command was not found: check that it is installed and on PATH.",
  exited: "The server exited: its stderr is below.",
  timeout: "The server did not answer in time: raise its timeout or check the command.",
  unauthorized: "The server refused the credentials.",
  network: "The server could not be reached.",
  config: "The configuration is not valid.",
  required: "A required server failed, so the session cannot use MCP.",
  other: "The server failed.",
};

/** The status in words and its colour's meaning (ok, attn, fail). */
export function mcpWords(status: McpStatus | null, auth: McpRow["auth"]): [string, string] {
  switch (status?.type) {
    case "connected":
      return ["ok", `Connected · ${status.tool_count} ${status.tool_count === 1 ? "tool" : "tools"}`];
    case "connecting":
      return ["", "Connecting"];
    case "pending":
      return ["attn", "Waits for your approval"];
    case "disabled":
      return ["", "Not used in this project"];
    case "failed":
      return ["fail", "Stopped"];
    case "needs_auth":
      return ["attn", "Needs you to sign in"];
    default:
      return auth === "needs_sign_in" ? ["attn", "Needs you to sign in"] : ["", "Not started"];
  }
}

/** The live status of a server: the slot's last `McpStatusChanged`, else the listing's. */
export const liveStatus = (live: Record<string, McpStatus>, r: McpRow) => live[r.server] ?? (r.status as McpStatus | null);

export function Connections({ servers, onChanged }: { servers: McpRow[] | null; onChanged: () => void }) {
  const live = useStore(slot, (s) => s.mcp);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  if (servers === null) return null;
  if (!servers.length) return <p className="fine2">No MCP servers configured. Add one with hae mcp add (https://github.com/rpribau/Haecceity/blob/main/docs/MCP.md).</p>;
  const restart = (server: string) => {
    setError(null);
    controller?.send({ type: "mcp_restart", server, enabled: null }).catch((e) => setError(refusalText(e)));
  };
  const use = (server: string, on: boolean) => {
    if (!controller) return;
    setError(null);
    commandFor(controller, "mcp", `${on ? "enable" : "disable"} ${server}`).then(
      (reply) => {
        if (reply.is_error) setError(reply.text);
        else setNote(reply.text);
        onChanged();
      },
      (e) => setError(refusalText(e)),
    );
  };
  return (
    <>
      {error && (
        <p className="page-error" role="alert">
          {visible(error)}
        </p>
      )}
      {note && (
        <p className="panel-note" role="status">
          {visible(note)}
        </p>
      )}
      <ul className="servers" aria-label="MCP servers">
        {servers.map((r) => {
          const status = liveStatus(live, r);
          const [tone, word] = mcpWords(status, r.auth);
          const name = visible(r.server);
          const signIn = status?.type === "needs_auth" || r.auth === "needs_sign_in";
          return (
            <li key={r.server} className="server2">
              <div>
                <b>{name}</b> <span className={`st ${tone}`}>{word}</span> {r.origin ? <OriginChip origin={r.origin} path={r.path} /> : r.project ? <OriginChip origin="project" /> : null}
                <p className="d">
                  {visible(r.type)}
                  {r.auth === "signed_in" && " · signed in"}
                  {r.tools.length > 0 && ` · ${r.tools.map((t) => visible(t)).join(", ")}`}
                </p>
                {status?.type === "failed" && (
                  <p className="d">
                    {CAUSE[status.cause]} {visible(status.error)}
                  </p>
                )}
                {status?.type === "failed" && status.stderr && status.stderr.length > 0 && (
                  <pre className="row-pre" aria-label={`stderr of ${name}`}>
                    {status.stderr.map((l) => visible(l)).join("\n")}
                  </pre>
                )}
                {signIn && <How word="Sign in from a terminal, then Reconnect" text={`hae mcp login ${r.server}`} file={null} open />}
              </div>
              <div className="acts">
                {status?.type === "pending" ? (
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => {
                      trustView.setState((v) => ({ ...v, open: `mcp:${r.server}` }));
                      openPage("review");
                    }}
                  >
                    Review
                  </button>
                ) : (
                  <>
                    <button type="button" className="btn btn-ghost btn-sm" onClick={() => restart(r.server)}>
                      Reconnect
                    </button>
                    <button
                      type="button"
                      role="switch"
                      className="switch"
                      aria-checked={status?.type !== "disabled"}
                      aria-label={`Use ${name} in this project`}
                      onClick={(e) => trustedOk(e.nativeEvent) && use(r.server, status?.type === "disabled")}
                    >
                      <span />
                    </button>
                  </>
                )}
              </div>
            </li>
          );
        })}
      </ul>
      <p className="fine2">
        The switch is remembered for this project and applied when the next chat starts; it never writes your config (<code>/mcp enable|disable</code>).
      </p>
    </>
  );
}
