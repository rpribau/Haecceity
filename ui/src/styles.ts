// Every stylesheet of the page, in one written order: of two rules with the same weight the later file wins, so this
// list, and not which module happens to be imported first, says which. No other module imports a stylesheet
// (tests/style-order.test.ts). A new file goes after the ones whose rules it overrides. The terminal's frame is its
// own document and imports its own (terminal/frame/main.ts).
import "./theme.css";
import "./base.css";
import "./views/layout.css";
import "./render/render.css";
import "./views/controls.css";
import "./views/composer.css";
import "./views/chat-place.css";
import "./dialogs/cards.css";
import "./pages/chats.css";
import "./views/chooser.css";
import "./views/snippets.css";
import "./views/update.css";
import "./pages/settings/knowledge/ask.css";
import "./pages/settings/models/models.css";
import "./pages/pages.css";
import "./pages/setup/setup.css";
import "./pages/settings/team/team.css";
import "./pages/settings/terminal/keys.css";
import "./pages/settings/safety/safety.css";
import "./pages/settings/signin/signin.css";
import "./pages/settings/web/sources.css";
import "./views/sidebar.css";
import "./pages/settings/settings.css";
import "./pages/settings/providers/providers.css";
import "./pages/settings/tools/tools.css";
import "./pages/settings/catalog/catalog.css";
import "./pages/knowledge.css";
import "./pages/team/team.css";
import "./terminal/terminal.css";
