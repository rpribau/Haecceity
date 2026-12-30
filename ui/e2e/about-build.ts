// The build of the bundle that `vite preview` serves, so that page and pretend engine are of one build.
import { readFileSync } from "node:fs";
import { join } from "node:path";

export { aboutOptions, UPDATES } from "./about-fixtures";
export const BUILD: string = JSON.parse(readFileSync(join(import.meta.dirname, "../../crates/hae-serve/web/BUILD.json"), "utf8")).sources_sha256.slice(0, 12);
