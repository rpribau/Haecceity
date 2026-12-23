// The Team place's state (KNOWLEDGE-CORE-2 §10.3): the last `/team` status (the sidebar shows the place whenever the build
// has `/team`; with no team open the reply carries the start page's data, V0.3.1 §12), the open view, and the one queue every command of the place goes through, so replies (all
// named after their command: `team`, `kanban`, `card`, `ontology`, `directive`, `knowledge`) come back in the order
// they were asked. Only `session/op` `Command` is used (TK5's Must-not: no other wire method).
import { app, commandFor, teamUpdates, type CommandReplyEvent } from "../../state/app";
import { createStore } from "../../state/store";
import { controller } from "../../start";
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

let queue: Promise<unknown> = Promise.resolve();

/** `/name args` for the place: one at a time; an engine refusal rejects with its text. */
export function teamCommand(name: string, args = ""): Promise<CommandReplyEvent> {
  const c = controller;
  if (!c) return Promise.reject(new Error("Not connected."));
  const next = queue.then(() => commandFor(c, name, args));
  queue = next.catch(() => {});
  return next.then((reply) => {
    if (reply.is_error) throw new Error(reply.text);
    return reply;
  });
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
