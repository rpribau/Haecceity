// The product's own page with one more word for the test: `choose()` opens the folder chooser over the pretend folders of
// chooser-fixtures.ts, as the sidebar's button will (SB8). chooser.spec.ts builds and serves it; it is not in the bundle.
import "../src/main";
import { openChooser } from "../src/views/FolderChooser";
import { folderHost, GONE, places, type FolderHost } from "./chooser-fixtures";

export interface ChooseOptions {
  as?: "open" | "move" | "find";
  machine?: string;
  browse?: boolean;
  why?: FolderHost["why"];
  refuse?: FolderHost["refuse"];
}
declare global {
  interface Window {
    choose: (options?: ChooseOptions) => void;
    /** What the chooser gave back, in order. */
    chose: unknown[];
    askedOfHost: FolderHost["asked"];
  }
}

window.chose = [];
window.choose = ({ as = "open", machine = "marlin", browse = true, ...over } = {}) => {
  const list = places({ machine, ...(as === "find" && { projects: [places().projects[0]!, GONE] }) });
  const host = folderHost(list, { why: { "~/Desktop": "refused" }, ...over });
  window.askedOfHost = host.asked;
  openChooser({
    client: host,
    places: list,
    browse,
    move: as === "move",
    find: as === "find" ? GONE : undefined,
    done: (place) => window.chose.push(place),
    cancel: as === "move" ? () => window.chose.push("back to the move") : undefined,
  });
};
