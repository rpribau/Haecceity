// Settings › Skills and plugins (SETTINGS-UI.md §9.4). Owner of the words: ST6b.
import { InstallSkill, PluginSwitches, Under } from "../Skills";
import type { SectionDef } from "../sections";

export const skills: SectionDef = {
  id: "skills",
  group: "Tools",
  title: "Skills and plugins",
  lede: "Instructions and tools you install for the agent.",
  rows: [
    { id: "skills", label: "Skills", meaning: "", block: "skills" },
    { id: "skills.paths", label: "More skill folders", meaning: "The skills in these folders are offered in every chat.", key: "skills.paths", example: "~/my-skills" },
    { id: "skills-install", label: "Install a skill", meaning: "From the Hermes hub, GitHub or a folder; scanned before it is kept.", control: InstallSkill },
    { id: "plugins.disabled", label: "Plugins turned off", meaning: "Folders that bundle agents, commands, skills, servers and hooks.", key: "plugins.disabled", control: Under, below: PluginSwitches },
    { id: "plugins.paths", label: "More plugin folders", meaning: "The plugins in these folders are loaded into every chat, and their programs run with no question.", key: "plugins.paths", example: "~/my-plugins", more: true },
  ],
};
