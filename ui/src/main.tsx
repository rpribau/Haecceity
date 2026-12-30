import "./styles"; // first: the order of the style files is written there
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { start } from "./start";
import { initTheme } from "./theme";
import { App } from "./views/App";

initTheme(); // before the first render: no flash of the other theme
const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
void start({ location: window.location, history: window.history, fetch: window.fetch.bind(window) });
