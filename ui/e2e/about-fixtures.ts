// A newer version as the engine tells it (UPDATE.md §7.1), and a page of one build with that engine.
import type { UpdateInfo } from "../src/gen/UpdateInfo";
import type { MockWireOptions } from "./mock-wire";
import { settingsOptions } from "./settings-fixtures";

export const UPDATES = {
  none: { latest: null, install: true, tell: false },
  new: { latest: "0.3.3", install: true, tell: false },
  "from source": { latest: "0.3.3", install: false, tell: false },
  "first start": { latest: null, install: true, tell: true },
} satisfies Record<string, UpdateInfo>;

export const aboutOptions = (webUi: string, update?: UpdateInfo, updateStart?: MockWireOptions["updateStart"]): MockWireOptions => ({ ...settingsOptions, version: "0.3.2", webUi, update, updateStart });
