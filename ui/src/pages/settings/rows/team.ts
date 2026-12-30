// Settings › Team and forges (SETTINGS-UI.md §9.6 with [A5], [A11]). Owner of the words: ST6d.
import type { SectionDef } from "../sections";
import { ForgeList, YourTeam } from "../team/Forges";

export const team: SectionDef = {
  id: "team",
  group: "Team",
  title: "Team and forges",
  lede: "Sharing your work with your team, and the forges you sign in to.",
  rows: [
    { id: "team.repository", label: "Your team", meaning: "A team shares what each person worked on, through a repository on a forge.", key: "team.repository", none: "No team yet", control: YourTeam },
    {
      id: "team.publish",
      label: "At the end of a session",
      meaning: "What happens to what you worked on when a session ends.",
      key: "team.publish",
      choices: {
        ask: ["Ask me", "Haecceity shows what it would publish, and you choose."],
        auto: ["Publish by itself", "Published to the team's repository without asking."],
        off: ["Do not publish", "Nothing leaves this computer."],
      },
    },
    { id: "team.level", label: "What is published", meaning: "What a published session holds.", key: "team.level", choices: { work: "What was worked on", notes: "Also the notes" } },
    { id: "team.chats.share", label: "Sharing from a chat", meaning: "What you may share from a chat, piece by piece.", key: "team.chats.share", choices: { off: "Nothing", notes: "Notes", excerpts: "Notes and excerpts" } },
    { id: "team.redact", label: "Never published: files", meaning: "Files with these names never leave this computer, whatever else is set.", key: "team.redact" },
    { id: "team.redact_labels", label: "Never published: words", meaning: "Text with these words is left out of what is published, whatever else is set.", key: "team.redact_labels" },
    { id: "forges", label: "Forges", meaning: "github.com, and your own Gitea.", covers: ["forge.*"], control: ForgeList, wide: true },
    { id: "team.sync_minutes", label: "Look for news every", meaning: "How often Haecceity syncs with the team's repository.", key: "team.sync_minutes", more: true },
    { id: "team.idle_minutes", label: "A session ends after", meaning: "Without a message from you.", key: "team.idle_minutes", more: true },
    { id: "team.stalled_days", label: "A card is stalled after", meaning: "Days without news before a card is marked as stalled.", key: "team.stalled_days", more: true },
    { id: "team.detail_days", label: "Details are kept for", meaning: "The files and functions a record names stay on this computer this long.", key: "team.detail_days", more: true },
    { id: "team.directives_unattended", label: "The team's directions in runs without a person", meaning: "Also steer runs that a script starts, with nobody watching.", key: "team.directives_unattended", more: true },
    { id: "team.directives_tokens", label: "Room for the team's directions", meaning: "How much of the instructions they may take.", key: "team.directives_tokens", more: true },
    { id: "team.max_clone_mib", label: "Largest team repository", meaning: "A larger one is not downloaded.", key: "team.max_clone_mib", more: true },
    { id: "team.max_packets_per_day", label: "Most packets in a day", meaning: "The most records taken from one person in a day.", key: "team.max_packets_per_day", more: true },
    { id: "team.board_write", label: "Mirror the board to the forge", meaning: "", key: "team.board_write", more: true },
  ],
};
