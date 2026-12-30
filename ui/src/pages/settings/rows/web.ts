// Settings › Web (SETTINGS-UI.md §9.4 with [A9], [A15]). Owner of the words: ST6r.
import type { SectionDef } from "../sections";
import { Sources } from "../web/Sources";

export const web: SectionDef = {
  id: "web",
  group: "Tools",
  title: "Web",
  lede: "Searching the web and reading pages.",
  rows: [
    { id: "web.enabled", label: "Search the web and read pages", meaning: "The agent can look things up. Private addresses are never read.", key: "web.enabled" },
    { id: "web.index.record", label: "Remember the pages it read", meaning: "So it can search them again later without the web. Kept on this computer.", key: "web.index.record" },
    { id: "web.allow_domains", label: "Only these sites", meaning: "Empty: any public site.", key: "web.allow_domains", none: "Any public site" },
    { id: "web.deny_domains", label: "Never these sites", meaning: "", key: "web.deny_domains" },
    { id: "web.limits.searches_per_turn", label: "Searches in one turn", meaning: "", key: "web.limits.searches_per_turn" },
    { id: "web.limits.searches_per_session", label: "Searches in one chat", meaning: "", key: "web.limits.searches_per_session" },
    { id: "web.limits.fetches_per_turn", label: "Pages read in one turn", meaning: "", key: "web.limits.fetches_per_turn" },
    { id: "web.sources", label: "Where it searches", meaning: "Each source, on or off. A source that needs a key says so.", covers: ["web.sources.*"], control: Sources, more: true },
    { id: "web.fetch.timeout_s", label: "Longest wait for a page", meaning: "A page that takes longer is given up.", key: "web.fetch.timeout_s", more: true },
    { id: "web.index.max_gb", label: "Space for remembered pages, in GB", meaning: "The pages it read take at most this much of this computer.", key: "web.index.max_gb", more: true },
    { id: "web.cache.max_mb", label: "Space for the cache", meaning: "Recent answers, so the same one is not asked for twice.", key: "web.cache.max_mb", more: true },
    { id: "web.crawl.background", label: "Read more pages in the background", meaning: "While you are away, Haecceity reads pages linked from the ones it read.", key: "web.crawl.background", more: true },
    { id: "web.crawl.pages_per_day", label: "Pages read in the background in a day", meaning: "Used only while reading in the background is on.", key: "web.crawl.pages_per_day", more: true },
    { id: "web.crawl.pages_per_host_per_day", label: "Pages of one site in a day", meaning: "So that one site is not asked too often.", key: "web.crawl.pages_per_host_per_day", more: true },
    { id: "web.server.url", label: "Your own search server", meaning: "Your searches go to this address instead of the sources above.", key: "web.server.url", none: "None", more: true },
    { id: "web.server.key_env", label: "Your search server's key", meaning: "A variable of this computer.", key: "web.server.key_env", more: true },
    { id: "web.log", label: "Keep a list of web requests", meaning: "What the agent asked the web for, kept on this computer.", key: "web.log", more: true },
    { id: "web.lang", label: "Language of Wikipedia", meaning: "Such as es for Spanish. Empty: the language of your system.", key: "web.lang", none: "Your system's", more: true },
  ],
};
