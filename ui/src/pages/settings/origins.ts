// The word of each origin (§10.1, the mock's words): the chip of a row and of an entry of a list.
import type { Origin } from "./data";

/** §10.1, with the mock's words: the chip's word for each origin (none for the default). */
export const ORIGIN_WORDS: Record<Origin, string> = {
  default: "Default",
  user: "Yours",
  mcp_list: "Yours",
  hae_config: "Fixed when Haecceity started",
  hae_config_content: "Fixed when Haecceity started",
  command_line: "Fixed when Haecceity started",
  plugin: "From a plugin",
  imported: "From another tool's file in this project",
  project: "Set by this project",
};
