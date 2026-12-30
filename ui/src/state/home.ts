// A chat with no folder (SIDEBAR.md §1, §8.2): the words of its place and of its asks. The engine says in an ask's
// `metadata.once` why a folder is asked for every time; the page only puts it in words.
import type { PermissionRequest } from "../gen";
import { commandFor, type Controller } from "./app";
import { metaText } from "./dialogs";
import { places } from "./places";
import type { Block } from "./slot";
import { createStore, slot } from "./store";

export const HOME_WORDS = {
  title: "Your home folder",
  asks: "Your home folder. The agent asks before it opens a folder, changes a file or runs a command.",
  /** [S107] */
  limit:
    "A command you allow can read and change files anywhere in your home folder, and runs in your home folder unless it names another. The ask shows the command and the folder it runs in. Going back does not put files back here.",
  tip: "This chat works from your home folder",
  needs: (line: string) => `Needs a project: ${line}`,
  /** [S106] */
  edit: "Going back will not undo this: in a chat with no folder Haecceity keeps no copy of a file.",
  back: "In a chat with no folder Haecceity keeps no copy of a file, so going back puts none back.",
  left: "this chat has no folder",
  gone: "The folder of this chat is not there",
};

/** The home folder as the engine names it, null until it said. The page never guesses it from a path's looks. */
export const home = createStore<{ path: string | null }>({ path: null });

export async function learnHome(controller: Controller): Promise<void> {
  const { data } = await commandFor(controller, "pwd");
  const { project_root, cwd } = (data ?? {}) as { project_root?: unknown; cwd?: unknown };
  if (project_root === null && typeof cwd === "string" && cwd.startsWith("/") && cwd !== "/") home.setState({ path: cwd });
}

/** A path as the person writes it, `~` for the home. Still hostile text: shown through `visible`. */
export function tilde(path: string, at = home.getState().path): string {
  return at !== null && (path === at || path.startsWith(`${at}/`)) ? `~${path.slice(at.length)}` : path;
}

const ONCE: Record<string, string> = {
  home: "Asked every time: a yes for the whole chat would open everything in it",
  keys: "Asked every time: this folder is never open for a whole chat",
  hidden: "Asked every time: this folder is never open for a whole chat",
  holds: "Asked every time: your keys are under this folder",
  pattern: "Asked every time: its name has *, ? or \\ in it, and a yes for the whole chat would open other folders too",
};
const NAMES_ONLY = "The names only, not what is inside the folders. Asked every time";

/** The tool whose call waits for `request`; a subagent's calls stand under their own. */
function toolOf(request: PermissionRequest, blocks: Block[] = slot.getState().blocks): string | undefined {
  for (const b of blocks) {
    if (b.kind !== "tool") continue;
    if (b.id === request.tool_call_id && !(request.child && blocks === slot.getState().blocks)) return b.name;
    for (const c of b.subagents ?? []) {
      const found = c.sessionId === request.session_id ? toolOf(request, c.blocks) : undefined;
      if (found) return found;
    }
  }
  return undefined;
}

export interface FolderWords {
  /** Null in a project, where today's title stands. */
  title: string | null;
  /** What the box and the answer for the whole chat show; null: the pattern itself. */
  folder: string | null;
  /** The file it is for, when it is not the folder itself. */
  file: string | null;
  once: string | null;
}

/** The words of an ask for a folder; null for any other ask. */
export function folderWords(request: PermissionRequest): FolderWords | null {
  if (request.permission !== "external_directory") return null;
  const why = metaText(request, "once") ?? "";
  const once = Object.hasOwn(ONCE, why) ? ONCE[why]! : null;
  if (!places.getState().noFolder) return { title: null, folder: null, file: null, once };
  const dir = metaText(request, "parentDir");
  const file = metaText(request, "filepath");
  const [pattern, ...others] = request.patterns;
  // The folder stands for the pattern only where they say the same.
  const same = dir !== null && !others.length && pattern === `${dir.replace(/\/+$/, "")}/*` && request.always.every((a) => a === pattern);
  const names = why === "home" && toolOf(request) === "list"; // R24: there `list` reads one level
  return {
    title: why === "keys" ? "Look into the folder of your keys?" : names ? "List your home folder?" : why === "home" ? "Work in your home folder?" : "Look into this folder?",
    folder: same ? tilde(dir) : null,
    file: file !== null && file !== dir ? tilde(file) : null,
    once: names ? NAMES_ONLY : once,
  };
}

/** Where a command of a chat with no folder runs. */
export function commandPlace(request: PermissionRequest): string | null {
  const at = places.getState().noFolder ? metaText(request, "workdir") : null;
  if (at === null) return null;
  const shown = tilde(at);
  return shown === "~" ? "In ~, your home folder" : `In ${shown}`;
}

/** An edit that going back cannot undo. */
export const notKept = (request: PermissionRequest): boolean => (request.metadata as { kept?: unknown } | null | undefined)?.kept === false;
