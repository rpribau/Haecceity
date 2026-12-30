// The place of the chat on screen (SIDEBAR.md §1, §8.2, §8.3; the approved mock, ui-mock-3/sidebar.html): its label in
// the box, what an empty chat with no folder says, and the line over a chat whose folder is gone. The folder is the
// disk's own text: hostile, shown through `visible()` (R22).
import "./chat-place.css";
import { Icon } from "../icons/Icon";
import { controller } from "../start";
import { HOME_WORDS } from "../state/home";
import { places, projectOf, type PlacesState } from "../state/places";
import { connection, useStore } from "../state/store";
import { visible } from "../text/visible";
import { ShellUnread } from "./Connection";

/** The project on screen, when its folder is not there: its chats are read, and nothing is sent (R17). */
export const goneHere = (s: PlacesState) => {
  const p = s.many ? projectOf(s, s.shown) : undefined;
  return p?.gone ? p : undefined;
};

/** Where this chat works. A Haecceity of one project says it over the chats, as before. */
export function PlaceLabel() {
  const s = useStore(places, (s) => s);
  const open = useStore(connection, (c) => c.project);
  const listed = projectOf(s, s.shown);
  const project = listed ?? (open && { name: open.name, path: open.root });
  if (!s.noFolder && !(s.many && project)) return null;
  const name = s.noFolder ? "~" : visible(project!.name);
  const tip = s.noFolder ? HOME_WORDS.tip : `This chat works in ${visible(project!.path)}`;
  return (
    <span className="sb-place" title={tip}>
      <Icon name="folder" />
      <span aria-hidden="true">{name}</span>
      <span className="visually-hidden">{tip}</span>
    </span>
  );
}

/** Before the first message of a chat with no folder. */
export function EmptyHome() {
  return (
    <div className="empty-state empty-ready">
      <ShellUnread />
      <h2 className="hero sb-hero-home">
        <span aria-hidden="true">~</span>
        <span className="visually-hidden">{HOME_WORDS.title}</span>
      </h2>
      <p className="known">{HOME_WORDS.asks}</p>
      <p className="sb-limit">{HOME_WORDS.limit}</p>
    </div>
  );
}

export function GoneBanner() {
  const project = useStore(places, goneHere);
  if (!project) return null;
  return (
    <div className="connection-banner sb-gone" role="status">
      <span className="banner-dot" aria-hidden="true" />
      <span className="grow">The folder {visible(project.path)} is not there. You can read this chat; to go on, say where the folder is now.</span>
      <button type="button" className="btn btn-secondary btn-sm" onClick={() => controller?.findFolder(project.id)}>
        Find the folder…
      </button>
    </div>
  );
}

/** Whose page this is, beside its title, where Haecceity has more than one place to speak of (§8.5). */
export function useWhose(title: string): string {
  const s = useStore(places, (s) => s);
  const open = useStore(connection, (c) => c.project?.name);
  if (!["Knowledge", "Team", "Settings"].includes(title) || !(s.many || s.noFolder)) return "";
  if (s.noFolder) return title === "Settings" ? " · your own" : "";
  const name = projectOf(s, s.shown)?.name ?? open;
  return name ? ` · ${visible(name)}` : "";
}
