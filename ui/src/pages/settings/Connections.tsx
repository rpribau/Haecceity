// Settings › Connections (UI-DESIGN-2 §5.3.2, from 0.2's MCP tab): each MCP server with its status in words (live
// from `McpStatusChanged`), sign-in state, origin and file (S1), the failure's cause and stderr as text; Reconnect
// (`McpRestart`); "Use it in this project" (`/mcp enable|disable`, remembered for this project and applied when the
// next chat starts, never written to the config) on a trusted gesture; a project server waiting for approval links
// to Review. Signing in happens in a terminal (`hae mcp login`): no token passes through the page. A server added from
// the MCP Registry (MC4: `/mcp` data's `catalog`) says so, opens its recipe and has Remove (`catalog/remove`).
import { useState } from "react";
import type { McpFailure, McpStatus } from "../../gen";
import { trustedOk } from "../../dialogs/gesture";
import { commandFor } from "../../state/app";
import { catalogView } from "../../state/catalog";
import { openPage, refusalText } from "../../state/dialogs";
import { slot, useStore } from "../../state/store";
import { trustView } from "../../state/trust";
import { controller } from "../../start";
import { visible } from "../../text/visible";
import type { McpRow } from "./data";
import { removeAdded } from "./catalog/Catalog";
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

/** "From the registry: <name> <version>": opens the recipe (where a changed record says so). */
const RecipeLink = ({ name, version }: { name: string; version: string }) => (
  <button type="button" className="link cat-link" onClick={() => catalogView.setState((s) => ({ ...s, screen: "recipe", open: { name, version, back: "connections" } }))}>
    {visible(name)} {visible(version)}
  </button>
);

/** Remove a server the catalog added (`catalog/remove`, a person's gesture); any other is removed in a terminal. */
const RemoveButton = ({ local, onRemoved }: { local: string; onRemoved: () => void }) => (
  <button type="button" className="btn btn-danger btn-sm" aria-label={`Remove ${visible(local)}`} onClick={(e) => void removeAdded(local, e).then(onRemoved)}>
    Remove
  </button>
);

/** The "Add a server" row's control: opens the catalog's search in place of this section's body. */
export function AddServer() {
  return (
    <button type="button" className="btn btn-secondary btn-sm" onClick={() => catalogView.setState((s) => ({ ...s, screen: "search" }))}>
      Add a server
    </button>
  );
}

export function Connections({ servers, onChanged }: { servers: McpRow[] | null; onChanged: () => void }) {
  const live = useStore(slot, (s) => s.mcp);
  const changed = useStore(catalogView, (s) => s.changed);
  // Added from this page since this chat started: its `/mcp` cannot list them yet (a new chat loads the config).
  const added = useStore(catalogView, (s) => s.fresh);
  const fresh = added.filter((a) => !(servers ?? []).some((r) => r.server === a.local_name));
  const gone = useStore(catalogView, (s) => s.gone);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  if (servers === null) return null;
  if (!servers.length && !fresh.length) return <p className="fine2">No MCP servers configured. Add one from the MCP Registry below, or with hae mcp add in a terminal (https://github.com/rpribau/Haecceity/blob/main/docs/MCP.md).</p>;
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
                {r.catalog && (
                  <p className="d">
                    From the registry: <RecipeLink name={r.catalog.name} version={r.catalog.version} />
                  </p>
                )}
                {r.catalog && changed.includes(r.server) && <p className="swarn">Changed in the registry since you added it.</p>}
                {signIn && <How word="Sign in from a terminal, then Reconnect" text={`hae mcp login ${r.server}`} file={null} open />}
              </div>
              <div className="acts">
                {gone.includes(r.server) ? (
                  <span className="st">Removed: this chat keeps it until it ends</span>
                ) : r.catalog ? (
                  <RemoveButton local={r.server} onRemoved={onChanged} />
                ) : status?.type === "pending" ? (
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
        {fresh.map((a) => (
          <li key={a.local_name} className="server2">
            <div>
              <b>{visible(a.local_name)}</b> <span className="st">Starts in your next chat</span> <OriginChip origin="mcp_list" path={a.file} />
              <p className="d">
                From the registry: <RecipeLink name={a.name} version={a.version} />
              </p>
            </div>
            <div className="acts">
              <RemoveButton local={a.local_name} onRemoved={onChanged} />
            </div>
          </li>
        ))}
      </ul>
      <p className="fine2">
        The switch is remembered for this project and applied when the next chat starts; it never writes your config (<code>/mcp enable|disable</code>).
      </p>
    </>
  );
}
