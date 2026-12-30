// The store of the places: the projects, their chats and each place's state (SIDEBAR.md §2.4, §5). A place is a
// project of the list or the home folder, whose chats have no folder; each has an engine of its own. The views read
// this store and act through the controller (`PlacesVerbs`); only the controller writes it.
//
// Every name, title and path here is the disk's or a chat's own: hostile text, shown through `visible` (R22), and a path
// is sent back exactly as it came.
import type { ChatState, FoldersInfo, PlaceChat, PlaceEdit, PlaceProject, PlacesListResult, PlacesRefusal } from "../gen";
import { createStore } from "./store";

/** The id the list gives a project, or `HOME`. */
export type PlaceId = string;
/** The place whose chats have no folder. */
export const HOME: PlaceId = "-";

/** What this page knows of a place's engine. Not in `live`: asleep, or never asked. */
export interface PlaceLive {
  /** `stopped`: it died, and only the person starts it again (`startPlace`). */
  state: "starting" | "awake" | "stopped";
  /** `stopped`: what it said last (its stderr: through `visibleLines`). */
  detail: string;
  /** What its chats do, by chat id; a chat at rest is not here. */
  chats: Record<string, ChatState>;
}

/** What the picker or the chooser gave for a chat that moves or a folder that was gone; for `open` the page goes there
 * by itself. */
export interface Picked {
  for: "move" | "find";
  /** Absent: refused, and `why` says it. */
  place?: { id: PlaceId; name: string; path: string };
  why?: PlacesRefusal;
}

export interface PlacesState {
  /** False: this Haecceity serves one place, as before; the sidebar is then today's, and nothing below is filled but
   * `noFolder`. */
  many: boolean;
  /** The chat on screen has no folder. */
  noFolder: boolean;
  /** The place on screen; everything outside this store (the slot, the models, the terminals) is of it. */
  shown: PlaceId;
  /** Null until it was read. */
  list: PlacesListResult | null;
  live: Record<PlaceId, PlaceLive>;
  /** The chats that this app's other windows show. */
  elsewhere: string[];
  /** The sheet that asked takes it and calls `takePicked`. */
  picked: Picked | null;
  /** The page's own folder chooser; null in the app, which has the system's. */
  folders: FoldersInfo | null;
}

export const NO_PLACES: PlacesState = { many: false, noFolder: false, shown: HOME, list: null, live: {}, elsewhere: [], picked: null, folders: null };
export const places = createStore<PlacesState>(NO_PLACES);

export const takePicked = (): Picked | null => {
  const { picked } = places.getState();
  if (picked) places.setState({ picked: null });
  return picked;
};

export const projectOf = (s: PlacesState, id: PlaceId): PlaceProject | undefined => s.list?.projects.find((p) => p.id === id);

/** Where a chat stands; undefined when the list has not got it (nothing was said in it yet). */
export function placeOfChat(s: PlacesState, chat: string): PlaceId | undefined {
  const c = s.list?.chats.find((c) => c.id === chat);
  return c && (c.place ?? HOME);
}

/** The chats of a place, newest first. */
export const chatsOf = (s: PlacesState, id: PlaceId): PlaceChat[] => s.list?.chats.filter((c) => (c.place ?? HOME) === id) ?? [];

/** The dot of a chat; for the chat on screen the slot knows it sooner. */
export const stateOfChat = (s: PlacesState, id: PlaceId, chat: string): ChatState | null => s.live[id]?.chats[chat] ?? null;

/** A chat of it runs or waits: it is not taken off the list ("Stop its chats first"). */
export const works = (s: PlacesState, id: PlaceId): boolean => Object.values(s.live[id]?.chats ?? {}).some((c) => c !== "failed");

/** What a person can do with the places; the controller of `start.ts` has these. One that can fail for a reason the
 * person must read rejects with it (`errorText`); the others say it in a toast. The three that ask for a folder show the
 * system's picker in the app and the page's chooser in a browser, which calls `cancel` when it is left. */
export interface PlacesVerbs {
  /** Shows a chat of any place, and wakes its engine; one that another window shows is brought to the front there. */
  openChat(chat: string): Promise<void>;
  /** A new chat in a place, or in the one on screen. */
  newChat(place?: PlaceId): Promise<void>;
  /** The folder becomes a project, and a new chat opens in it. */
  openFolder(cancel?: () => void): void;
  /** A folder for a chat that moves; it comes back in `picked`. */
  chooseForMove(cancel?: () => void): void;
  /** Where the folder of a gone project is now; it comes back in `picked`. */
  findFolder(place: PlaceId, cancel?: () => void): void;
  /** Order, folding, off the list and back. Rejects. */
  editPlace(place: PlaceId, op: PlaceEdit): Promise<void>;
  /** A chat with no folder goes to a project, once. Rejects. */
  moveChat(chat: string, to: PlaceId): Promise<void>;
  /** **Start again**, for one place. */
  startPlace(place: PlaceId): Promise<void>;
  refreshPlaces(): Promise<void>;
}
