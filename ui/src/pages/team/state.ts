// The Team place's state (KNOWLEDGE-CORE-2 §10.3): the last `/team` status (the sidebar shows the place whenever the build
// has `/team`; with no team open the reply carries the start page's data, V0.3.1 §12), the open view, and the queues every command of the place goes through: one per command name (`team`, `kanban`, `card`,
// `ontology`, `directive`, `knowledge`), since a reply is matched by its name, so replies of a name come back in the
// order asked and a slow `/team` holds no `/card` (T93-003). Only `session/op` `Command` is used
// (TK5's Must-not: no other wire method), but for the exported board (`team/export`, 0.3.2 TX1).
import { app, commandInTurn, teamUpdates, type CommandReplyEvent } from "../../state/app";
import { createStore } from "../../state/store";
import { controller } from "../../start";
import { teamExport } from "../../wire/client";
import { parseStart, parseStatus, type TeamStart, type TeamStatus } from "./data";

export const VIEWS = ["map", "board", "triage", "directives", "ontology"] as const;
export type TeamView = (typeof VIEWS)[number];

export interface TeamState {
  status: TeamStatus | null;
  /** `/team` with no team open (V0.3.1 §12.4): the start page's data. */
  start: TeamStart | null;
  view: TeamView;
  /** A person opened in place (`person:<host>/<login>`), over the view. */
  person: string | null;
  /** The node the map opens on. */
  node: string | null;
}

export const team = createStore<TeamState>({ status: null, start: null, view: "map", person: null, node: null });

/** `/name args` for the place: one at a time per name; an engine refusal rejects with its text. */
export function teamCommand(name: string, args = ""): Promise<CommandReplyEvent> {
  const c = controller;
  if (!c) return Promise.reject(new Error("Not connected."));
  return commandInTurn(c, name, args).then((reply) => {
    if (reply.is_error) throw new Error(reply.text);
    return reply;
  });
}

/** `team/export`: the browser saves the board as the file the host made; its name. */
export async function exportBoard(repository: string | null): Promise<string> {
  const c = controller;
  if (!c) throw new Error("Not connected.");
  const { name, html } = await teamExport(c, repository === null ? {} : { repository });
  const url = URL.createObjectURL(new Blob([html], { type: "text/html" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
  return name;
}

/** The catalog has `/team` (a build with the team layer). */
export const hasTeam = () => app.getState().commands.some((c) => c.name === "team");

/** Reads `/team` again; the sidebar entry follows `status.team`. */
export function refreshTeam(): Promise<TeamStatus | null> {
  if (!hasTeam()) return Promise.resolve(null);
  return teamCommand("team").then(
    (reply) => {
      const status = parseStatus(reply.data);
      const start = parseStart(reply.data);
      team.setState((s) => ({ ...s, status, start }));
      return status;
    },
    () => null,
  );
}

/** Opens a view of the place (the sidebar, `/kanban`, a link inside it). */
export function showTeam(view: TeamView, opts: { person?: string | null; node?: string | null } = {}): void {
  team.setState((s) => ({ ...s, view, person: opts.person ?? null, node: opts.node ?? (view === "map" ? s.node : null) }));
}

export { teamUpdates };
