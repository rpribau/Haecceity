// The app's lines by place and the window's own words (SIDEBAR.md §2.3, §5.1 S6, §7.3); a place's address and why its
// connection closed, in a browser. Private to a page and a window, or a `hae serve`, of one version.
import type { PlacesRefusal } from "../gen";
import { freshRunning, listen, say, type AppSocketDeps, type End } from "./app";
import type { SocketFactory, SocketLike } from "./client";

/** Why a place's lines ended. `asleep`: nothing ran in it; `full`: as many work as may at once. */
export type PlaceEnd = End | { end: "asleep" } | { end: "full" };

export type Word =
  | { place: string; end: PlaceEnd }
  | { for: "open" | "move" | "find"; picked: { id: string; name: string; path: string } | { why: PlacesRefusal } }
  | { go: string }
  | { elsewhere: string[] };

/** `-` or eight lowercase hex digits (R1). */
export const isPlace = (id: unknown): id is string => typeof id === "string" && /^(-|[0-9a-f]{8})$/.test(id);
const isChat = (id: unknown): id is string => typeof id === "string" && /^[A-Za-z0-9_-]{1,64}$/.test(id);

/** The window carries lines by place. It says so before the page loads (`haePlaces`, an initialization script): one that
 * does not has one engine, and its lines name none. */
export const windowHasPlaces = (): boolean => (globalThis as { haePlaces?: unknown }).haePlaces === true;

const text = (v: unknown): string => (typeof v === "string" ? v : "");

/** One of the window's words; null for anything else. */
export function readWord(json: string): Word | null {
  let v: Record<string, unknown> | null;
  try {
    v = JSON.parse(json) as typeof v;
  } catch {
    return null;
  }
  if (typeof v !== "object" || v === null) return null;
  if (isPlace(v.place)) {
    if (v.end === "stopped") return { place: v.place, end: { end: "stopped", detail: text(v.detail) } };
    if (v.end === "version") return { place: v.place, end: { end: "version", engine: text(v.engine) || null, app: text(v.app) } };
    return v.end === "asleep" || v.end === "full" ? { place: v.place, end: { end: v.end } } : null;
  }
  if (isPlace(v.go)) return { go: v.go };
  if (Array.isArray(v.elsewhere)) return { elsewhere: v.elsewhere.filter(isChat) };
  const p = v.picked as Record<string, unknown> | null | undefined;
  if (typeof p !== "object" || p === null || (v.for !== "open" && v.for !== "move" && v.for !== "find")) return null;
  if (isPlace(p.id)) return { for: v.for, picked: { id: p.id, name: text(p.name), path: text(p.path) } };
  return typeof p.why === "string" ? { for: v.for, picked: { why: p.why as PlacesRefusal } } : null;
}

/** A place in the app: one request for lines serves them all, each line with its place's id. A word about a place that
 * has a socket here closes that socket; every other word goes to `word`. */
export function appPlaces(deps: AppSocketDeps & { word(w: Word): void }): (place: string) => SocketFactory {
  type Socket = SocketLike & { readyState: number };
  const open = new Map<string, Socket>();
  let listening = false;
  const close = (place: string, end: PlaceEnd): boolean => {
    const socket = open.get(place);
    if (!socket) return false;
    open.delete(place);
    socket.readyState = 3;
    socket.onclose?.({ code: 1006, end });
    return true;
  };
  const line = (l: string) => {
    const at = l.indexOf("\t");
    const [place, rest] = [l.slice(0, at), l.slice(at + 1)];
    if (place !== "!") return open.get(place)?.onmessage?.({ data: rest });
    const word = readWord(rest);
    if (word && !("place" in word && close(word.place, word.end))) deps.word(word);
  };
  const ask = async () => {
    if (listening) return;
    listening = true;
    const end = await listen(deps, line, () => true);
    listening = false;
    for (const place of [...open.keys()]) close(place, end!);
    deps.after();
  };
  return (place) => () => {
    freshRunning();
    const socket: Socket = {
      readyState: 0,
      send: (l) => say(`w${place}\t${l}`),
      close: () => {
        socket.readyState = 3;
        if (open.get(place) === socket) open.delete(place);
      },
      onopen: null,
      onmessage: null,
      onclose: null,
      onerror: null,
    };
    open.set(place, socket);
    queueMicrotask(() => {
      if (socket.readyState !== 0) return;
      socket.readyState = 1;
      socket.onopen?.({});
      void ask();
    });
    return socket;
  };
}

/** The system's folder picker: to open a project, for a chat that moves, or for where a gone one is now. */
export const askPicker = (what: "open" | "move" | { find: string }): void => say(what === "open" ? "p" : what === "move" ? "pm" : `pf${what.find}`);
/** The chat this window shows. */
export const sayShown = (chat: string): void => void (isChat(chat) && say(`o${chat}`));
/** Brings the window that shows this chat to the front. */
export const askForward = (chat: string): void => void (isChat(chat) && say(`f${chat}`));

/** In a browser a place is one WebSocket: `/ws` the home engine, `/ws?place=<id>` a project. */
export const placeUrl = (url: string, place: string): string => (place === "-" ? url : `${url}?place=${place}`);

/** The close reason of a place's WebSocket is the one word of its end. */
export function endOf(reason: string | undefined): PlaceEnd | undefined {
  if (reason === "stopped") return { end: "stopped", detail: "" };
  if (reason === "version") return { end: "version", engine: null, app: "" };
  return reason === "asleep" || reason === "full" ? { end: reason } : undefined;
}
