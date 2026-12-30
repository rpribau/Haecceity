// What the two tests of the places share: three places and a wait.
import { PlacesHost } from "../e2e/places-host";
import type { TermState } from "../src/terminal/state";
import { app } from "../src/state/app";
import { openPage } from "../src/state/dialogs";
import { NO_PLACES, places } from "../src/state/places";
import { emptySlot } from "../src/state/slot";
import { connection, slot } from "../src/state/store";
import { terminals } from "../src/terminal/state";

export const [TAMARIND, HARBOUR] = ["3fa9c1d2", "0b77e1aa"];
const chat = (id: string, said: string, updated_ms = 1) => ({ id, title: said, updated_ms, history: [{ role: "user", content: said }] }) as never;

export const threePlaces = () =>
  new PlacesHost([
    { id: "-", sessions: [chat("ses_loose", "sort the invoices")] },
    { id: TAMARIND!, name: "tamarind", sessions: [chat("ses_tam", "fix the parser")], options: { attach: { hold: true } as never } },
    { id: HARBOUR!, name: "har\u202ebour", sessions: [chat("ses_har", "draw the map")], options: { attach: { hold: true } as never } },
  ]);

export const until = async (what: string, done: () => unknown) => {
  const by = Date.now() + 3000;
  while (!done()) {
    if (Date.now() > by) throw new Error(`no ${what}: ${JSON.stringify([connection.getState(), slot.getState().sessionId, places.getState(), app.getState().toasts])}`);
    await new Promise((r) => setTimeout(r, 5));
  }
};

export function reset(): void {
  localStorage.clear();
  sessionStorage.clear();
  slot.setState(emptySlot);
  places.setState(NO_PLACES);
  terminals.setState({ info: null, tabs: [], open: false } as Partial<TermState>);
  connection.setState({ status: "connecting", message: undefined, retry: undefined, end: undefined, project: undefined });
  app.setState({ toasts: [], sessions: [], panel: null, query: "", update: null });
  openPage(null);
}
export const toasts = () => app.getState().toasts.map((t) => t.text);
