Create or update the file `AGENTS.md` at the project root: the instructions a coding agent reads at the start of every
session in this repository.

{existing}

Steps:
1. Learn the project from its files: the README, the build and package manifests (Cargo.toml, package.json,
   pyproject.toml, go.mod, Makefile and the like), CI or script files, and the layout of the main directories. Read
   other instruction files if present (CLAUDE.md, .cursorrules, .github/copilot-instructions.md) and keep what is
   still true.
2. Write `AGENTS.md` with short sections, only facts you checked in the files:
   - what the project is, in two or three sentences;
   - how to build, test (including one single test), lint and format, as exact commands;
   - the layout: where the main code, the tests and the docs live;
   - conventions a newcomer would get wrong (naming, error handling, test style, generated files not to edit).
3. Keep it under about 150 lines. No generic advice ("write clean code"), no secrets, no content of `.env` files.

You may only write `AGENTS.md`; the user is asked before the file is written. When it is written, say in one or two
sentences what it covers.
{focus}
