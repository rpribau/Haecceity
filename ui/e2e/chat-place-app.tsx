// The product's own page with one more word for the test: `sheet()` opens the sheets of a chat's place, as the sidebar's
// menu will (SB8). chat-place.spec.ts builds and serves it; it is not in the bundle.
import "../src/main";
import { openPlaceSheet, type PlaceSheet } from "../src/dialogs/PlaceSheets";

declare global {
  interface Window {
    sheet: (kind: PlaceSheet["kind"], chat: string, title: string) => void;
    backs: number;
  }
}
window.backs = 0;
window.sheet = (kind, chat, title) => openPlaceSheet({ kind, chat, title, back: () => void window.backs++ });
