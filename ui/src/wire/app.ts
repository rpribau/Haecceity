// The page inside the desktop app (DESKTOP-APP.md §3.2, DA3). The window gives it `window.ipc` to speak, and `/rx` to
// ask for the engine's lines; there is no server, no port, no link and no token. Everything here is private to the
// window, so nothing of it is in the browser's path.
import type { SocketFactory, SocketLike } from "./client";

const ipc = (globalThis as { ipc?: { postMessage(message: string): void } }).ipc;

/** Whether this page is in the app's window. */
export const inApp = typeof ipc?.postMessage === "function";

// WebKit asks the window whether it may go to the address of a clicked `target=_blank` link before it asks for a new
// window, and the window goes nowhere: such a link did nothing. `window.open` asks for the new window alone, which the
// window hands to the system's opener. A person's click only (T131-003).
if (inApp)
  document.addEventListener("click", (e) => {
    const link = e.isTrusted && !e.defaultPrevented && (e.target as Element).closest<HTMLAnchorElement>('a[target="_blank"][href]');
    if (!link) return;
    e.preventDefault();
    window.open(link.href, "_blank", "noopener,noreferrer");
  });

/** Why no more lines come (the body of a 410). `version`: the window and the engine are not of one version. */
export type End = { end: "stopped"; detail: string } | { end: "version"; engine: string | null; app: string };

/** What runs in this window's engine: what the window asks about before it closes. */
export interface Running {
  turns: number;
  terminals: number;
  /** An ask waits for the person. */
  waiting: boolean;
  /** Where a turn runs, when the window carries several places. */
  places?: string[];
}

/** One of the page's verbs, to the window. */
export const say = (message: string): void => ipc?.postMessage(message);

let said = "";
/** A new engine: what runs is told again even if it is the same. */
export const freshRunning = (): void => void (said = "");
/** Tells the window what runs, when it changed. */
export function sayRunning(now: Running): void {
  const message = `s${JSON.stringify(now)}`;
  if (message === said) return;
  said = message;
  say(message);
}

/** The window keeps the theme: the page's own store ends with it. */
export const keepTheme = (theme: "system" | "dark" | "light"): void => ipc?.postMessage(`t${theme}`);

/** A new version is installed. The window looks for itself, and opens again only when its engine is another one; what
 * runs is asked about first, but for the turns here that the person was `told` stop (UPDATE.md §5.4). */
export const openAgain = (told: boolean): void => ipc?.postMessage(told ? "utold" : "u");

/** The person asks for the engine again, or a place's; false: the window did not start one. A place's may run already
 * (409): another window of the app asked first. */
export const startEngine = (place?: string): Promise<boolean> =>
  fetch(place ? `/start?p=${place}` : "/start", { method: "POST" }).then(
    (r) => r.status === 204 || (!!place && r.status === 409),
    () => false,
  );

const text = (v: unknown): string => (typeof v === "string" ? v : "");
function readEnd(body: string): End {
  let v: Partial<Record<string, unknown>> | null;
  try {
    v = JSON.parse(body) as typeof v;
  } catch {
    v = null; // an end all the same
  }
  return v?.end === "version" ? { end: "version", engine: text(v.engine) || null, app: text(v.app) } : { end: "stopped", detail: text(v?.detail) };
}

/** Until everything the last lines set off is done. A message and not a timer or a frame: in a hidden window a timer
 * comes late and a frame never. */
const settled = () =>
  new Promise<void>((done) => {
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      port1.close();
      done();
    };
    port2.postMessage(null);
  });

export interface AppSocketDeps {
  /** After each answer, once its lines are handled. */
  after(): void;
  /** The login shell did not say its environment (DA2b). */
  unread(): void;
}

/** Asks the window for lines, one request at a time, until they end (null: until `alive` says no). */
export async function listen(deps: AppSocketDeps, line: (l: string) => void, alive: () => boolean): Promise<End | null> {
  for (;;) {
    try {
      const answer = await fetch("/rx");
      if (answer.headers.get("x-hae-shell") === "unread") deps.unread();
      const body = await answer.text();
      if (answer.status !== 200) return readEnd(body);
      for (const l of body.split("\n")) if (l && alive()) line(l);
      if (!alive()) return null;
      await settled();
      deps.after();
    } catch {
      return { end: "stopped", detail: "" }; // the window did not answer: the same to the person
    }
  }
}

/** What stands for the WebSocket: lines out by `ipc`, lines in by asking `/rx`. */
export const appSocket =
  (deps: AppSocketDeps): SocketFactory =>
  () => {
    freshRunning();
    const socket: SocketLike & { readyState: number } = {
      readyState: 0,
      send: (line) => say(`w${line}`),
      close: () => void (socket.readyState = 3),
      onopen: null,
      onmessage: null,
      onclose: null,
      onerror: null,
    };
    const run = async () => {
      socket.readyState = 1;
      socket.onopen?.({});
      const end = await listen(deps, (l) => socket.onmessage?.({ data: l }), () => socket.readyState === 1);
      if (!end) return;
      socket.readyState = 3;
      socket.onclose?.({ code: 1006, end });
      deps.after();
    };
    queueMicrotask(() => void run());
    return socket;
  };

const RELEASE = /^(\d{1,6})\.(\d{1,6})\.(\d{1,6})(-[0-9A-Za-z.-]{1,40})?$/;
/** Whether version `a` is later than `b`; both match `RELEASE`. */
function later(a: string, b: string): boolean {
  const [x, y] = [RELEASE.exec(a)!, RELEASE.exec(b)!];
  for (const i of [1, 2, 3]) if (x[i] !== y[i]) return Number(x[i]) > Number(y[i]);
  if (!x[4] || !y[4]) return !x[4] && !!y[4];
  return x[4].localeCompare(y[4], "en", { numeric: true }) > 0;
}

const INSTALL = "curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | ";
/** The install line for the later of the two versions. It installs the last stable release, so a pre-release is named.
 * The line is for a shell: a version that is not one is left out. */
export function installLine(...versions: (string | null)[]): string {
  const known = versions.filter((v): v is string => !!v && RELEASE.test(v));
  const newest = known.reduce((a, b) => (later(b, a) ? b : a), known[0] ?? "");
  return `${INSTALL}${newest.includes("-") ? `HAE_VERSION=${newest} ` : ""}sh`;
}
