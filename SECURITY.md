# Security policy

## Supported versions

Only the latest 0.3.x release gets security fixes. Older releases do not: upgrade first, then check whether the
problem is still there.

| Version | Supported |
|---|---|
| latest 0.3.x | yes |
| anything older | no |

## Reporting a vulnerability

Please report it privately, through GitHub's private vulnerability reporting: open the repository's **Security**
tab, choose **Report a vulnerability**, and fill in the form. Only the maintainers see the report. There is no
security e-mail address; do not open a public issue, pull request or discussion about it.

A useful report says:

- the version (`--version` prints it) and the operating system;
- what an attacker can do, and what they need first (a project they make you open, a web page the agent reads, a
  server it connects to);
- the smallest steps that show it, with the config used. Never include a real API key: replace every key with a
  placeholder.

## What to expect

- We answer within 7 days to say we have the report and whether we can reproduce it.
- While we work on it we tell you what we found and when we expect a fix, at least every 14 days.
- When the fix is released we publish a GitHub security advisory and credit you by the name you choose, unless you
  ask us not to.
- Please give us 90 days, or until the fix is released if that comes first, before you talk about it in public.

This is a project kept by a small team in its spare time: these are goals, not guarantees.

## In scope

The code in this repository, as released:

- the agent binary: its permission and trust rules, sandboxing of the commands and tools it runs, its handling of
  API keys and other secrets (a key reaching a log, a trace, a child process or a model, including a key written in
  your config file, which is closed to the model while it holds one), the config loader (what a project's own config
  can and cannot do); the filter that hides held secret values in tool results is best effort, not a boundary, and a
  value it misses is not by itself in scope;
- the local web UI and its server (`serve`: pairing, the wire on 127.0.0.1, the embedded page);
- the MCP and ACP clients, the provider clients (TLS, redirects, where requests go), the web engine (fetching,
  prompt injection defences that the docs promise), the skills store, the team and forge layers.
- the isolation of the commands the agent runs (macOS and Linux, 0.3.1): a command, hook or server started under it that
  reads a stored key, a sign-in, a team's publishing key, a session, the knowledge store or a `.env` file nobody
  allowed, or writes such a file, Haecceity's config, data or state folder or the running `hae`, is in scope however it got there, as is an isolation that is
  off while Haecceity says it is on. What it does not claim is listed in its known limits
  ([docs/PROVIDERS.md](docs/PROVIDERS.md#the-isolation-of-the-agents-commands)).

## Out of scope

- Model behaviour by itself (a model that writes bad code or ignores an instruction), unless the tool lets it get
  past a permission or trust rule it documents.
- Problems in a third-party dependency that the project uses as documented: report them to that project (tell us
  too if the project ships a vulnerable version).
- Anything that needs an attacker who already controls your account, your machine, or your global config.
- Commands you approved yourself, or that ran in a mode you chose (`--auto`, `--yolo`), when they did what the
  approval or the mode says.
- The routes the isolation's known limits name (a program outside it acting on request, what a program you listed in
  `isolation.outside` starts by name itself, what such a program reads from the project as configuration or code
(`git`'s settings and hooks beyond the ones Haecceity switches off for a listed hook, a `Makefile`, a script), a file
you run later, a
  key in `hae`'s own environment, a paired browser's token, the clipboard), and any system or session where
  Haecceity says the isolation is off (Windows, a Linux kernel older than 5.14, root, `HAE_ISOLATION=off`).
- The eval suite (`eval/`) and the sandbox scripts (`sandbox/`): they are development tools, not shipped.
