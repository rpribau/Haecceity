// The sections of Settings in the rail's order, one file each ([A19]). A later package adds a section with one file
// here and one line below (and its id in `SETTINGS_SECTIONS`, src/state/dialogs.ts): docs/design/notes/ST5.md.
import type { SectionDef } from "../sections";
import { about } from "./about";
import { agents } from "./agents";
import { appearance } from "./appearance";
import { code } from "./code";
import { connections } from "./connections";
import { isolation } from "./isolation";
import { knowledge } from "./knowledge";
import { layers } from "./layers";
import { memory } from "./memory";
import { models } from "./models";
import { overview } from "./overview";
import { permissions } from "./permissions";
import { providers } from "./providers";
import { server } from "./server";
import { skills } from "./skills";
import { team } from "./team";
import { terminal } from "./terminal";
import { verify } from "./verify";
import { web } from "./web";

export const ROW_FILES: SectionDef[] = [overview, models, providers, permissions, isolation, connections, skills, web, knowledge, memory, team, appearance, about, verify, agents, code, terminal, server, layers];
