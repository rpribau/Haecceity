// Settings › Checks (SETTINGS-UI.md §9.3). Owner of the words: ST6c.
import type { SectionDef } from "../sections";

export const verify: SectionDef = {
  id: "verify",
  group: "More settings",
  title: "Checks",
  lede: "How Haecceity proves the work did what it says.",
  rows: [
    { id: "verify.command", label: "The check that proves the project works", meaning: "A command Haecceity runs at the end of a turn, such as the tests.", key: "verify.command", none: "None", example: "cargo test" },
    { id: "verify.report", label: "Say what was proved after each turn", meaning: "One line under each answer: what ran, and whether it passed.", key: "verify.report" },
    { id: "verify.remind", label: "Remind the model to check", meaning: "When a turn changed files and ran no check, Haecceity reminds the model once.", key: "verify.remind" },
    { id: "verify.protected", label: "Files a turn must not change", meaning: "A turn that changes one of these fails its check.", key: "verify.protected", example: "tests/**" },
    { id: "verify.deliverables", label: "Files that must exist at the end", meaning: "A turn that ends without one of these fails its check.", key: "verify.deliverables", example: "docs/report.md" },
    { id: "verify.ignore", label: "Files that do not count", meaning: "Changes to these are not counted as work.", key: "verify.ignore", example: "target" },
    { id: "verify.timeout_ms", label: "How long the check may run", meaning: "A check that takes longer is stopped.", key: "verify.timeout_ms" },
    { id: "verify.trace", label: "Keep a record of each chat's work", meaning: "The record the check is judged from.", key: "verify.trace", more: true },
    { id: "verify.strict", label: "Fail a run without a person when nothing was checked", meaning: "A run started by a script, with nobody watching, then fails when no check ran.", key: "verify.strict", more: true },
  ],
};
