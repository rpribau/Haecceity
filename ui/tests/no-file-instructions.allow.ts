// What no-file-instructions.test.ts lets through: a text that names a file, a key of the settings file or a terminal
// command, and why it may. Before adding one, name the place in the page instead ("Settings › Web"). `in` holds, per
// file, a piece of each sentence (one shorter than 20 characters must be the whole text). An entry whose text is gone
// fails the test: remove it with the text.
export interface Allowed {
  why: string;
  in: Record<string, string[]>;
}

export const ALLOWED: Allowed[] = [
  // --- For good: SETTINGS-UI.md §12's table, `[A4]`, `[A5]`.
  {
    why: "W27: a page that is not paired cannot pair itself; the person who started hae serve is at that terminal.",
    in: {
      "ui/src/dialogs/FirstRun.tsx": ["Ask for a new one in the terminal running hae serve", "Open the link from your terminal"],
      "ui/src/wire/pair.ts": ["Restart hae serve to pair this one", "p and Enter in the terminal running hae serve"],
      "crates/hae-serve/src/http.rs": ["restart hae serve to pair another"],
    },
  },
  {
    why: "DA3 (DA0's approved words): an app started from its icon that could not read the shell's settings has them only when it is started from a shell.",
    in: { "ui/src/views/Connection.tsx": ["quit Haecceity and run hae app in a terminal."] },
  },
  {
    why: "UP1 (UPDATE.md §8, the approved words): said once at the first start, with the setting's name beside Settings, since a terminal shows it too.",
    in: {
      "crates/hae-host/src/update.rs": ["Once a day Haecceity asks GitHub whether a new version is out."],
      "ui/src/views/Update.tsx": ["Once a day Haecceity asks GitHub whether a new version is out."],
    },
  },
  {
    why: "[U21] of UPDATE.md: a page in a browser never starts an update; the person at hae serve has the terminal for it.",
    in: { "ui/src/pages/settings/About.tsx": ["To update, run this in a terminal."], "ui/src/views/Update.tsx": ["To update, run hae update in a terminal."] },
  },
  {
    why: "UP2 (UPDATE.md §8, the approved words): the desktop app's own update failed; the command shows the installer's whole answer.",
    in: { "ui/src/views/Update.tsx": ["in a terminal to see why."] },
  },
  {
    why: "T140-002: an update stopped half way leaves an old app that cannot talk to its engine, so no page of it can finish; hae update does.",
    in: {
      "ui/src/dialogs/FirstRun.tsx": ["In a terminal, run hae update."],
      "ui/src/pages/settings/About.tsx": ["In a terminal, run hae update."],
    },
  },
  {
    why: "TX1: the app's window refuses every download, so the board's file has only the command there.",
    in: { "ui/src/pages/team/Board.tsx": ["Run hae team export in a terminal."] },
  },
  {
    why: "W3: the port, the live chats and the log level are fixed when the process starts; folded, for who starts it.",
    in: { "ui/src/pages/settings/Settings.tsx": ["If you start Haecceity from a terminal"] },
  },
  {
    why: "[A4]: the isolation is never turned off, and nothing is started outside it, from the page.",
    in: {
      "crates/hae-config/src/settings.rs": ["The isolation can be turned off only in your settings file, by hand.", "Something is started outside the isolation only in your settings file, by hand."],
      "crates/hae-host/src/settings.rs": ["runs outside the isolation, so what it starts is changed in your settings file, by hand."],
      "crates/hae-core/src/isolation.rs": ["isolation.outside: {kind}:{name} starts inside the isolation", "isolation.outside: hook:{id} runs with PATH=","isolation.outside: {kind}:{name} runs `{word}` with PATH="],
      "crates/hae-host/src/doctor.rs": ['remove "isolation": {"children": "off"} from your settings file'],
    },
  },
  {
    why: "T141-004, T141-005: which Claude login is used, and whether messages go through the claude program, are never changed from the page.",
    in: {
      "crates/hae-host/src/settings.rs": ["The folder the Claude login is read from is changed in your settings file, by hand.", "Claude Code is a different program, started on this computer with your Claude login, that sends your messages to Anthropic. It is chosen in your settings file, by hand."],
    },
  },
  {
    why: "[A5], [A15]: a variable that holds a key, and the address of a provider this computer gives a key, are never changed from the page.",
    in: {
      "crates/hae-config/src/settings.rs": [
        "The variables read for a key are changed in your settings file, by hand.",
        "A file read for a key is changed in your settings file, by hand.",
        "A source's key is a variable of this computer, named in your settings file by hand.",
        "A search server's key is a variable of this computer, named in your settings file by hand.",
        "A forge's token variable is named in your settings file, by hand.",
      ],
      "crates/hae-host/src/settings.rs": [
        "The variables read for a key are changed in your settings file, by hand.",
        "A file read for a key is changed in your settings file, by hand.",
        "A forge's token variable is named in your settings file, by hand.",
        "This forge's token comes from a variable, so how it is reached is changed in your settings file, by hand.",
        "A search server's key is a variable of this computer, named in your settings file by hand.",
        "A source's key is a variable of this computer, named in your settings file by hand.",
      ],
      "ui/src/pages/settings/providers/Sheet.tsx": ["A file read for a key is changed in your settings file, by hand."],
      "crates/hae-web/src/registry.rs": ["web.sources.{id}.key_env: {env:?} is not an environment variable name", "needs a key: set web.sources.{id}.key_env"],
      "crates/hae/src/forge_cmd.rs": ['set forge."{}".token_env = "{}" in your own config', 'set forge.{}.token_env = "{}" in your own config'],
    },
  },
  {
    why: "E3, §10.4: a note of the loader about a file someone wrote by hand (a project's, a plugin's, their own); no write of the page can cause one.",
    in: {
      "crates/hae-config/src/legacy.rs": ["read under the old name for this release; rename to .hae/ and hae.jsonc"],
      "crates/hae-config/src/load.rs": [
        "tui.permission_mode: {why}",
        "sentinel.json(c) is read under the old name for this release",
        "team.chats.share is ignored under a session",
        "team.chats.share counts only in your own config file",
        "{section}.{key} can only be switched off here",
        "ignored (defined by your config)",
        "skills.paths from a project config is ignored",
        "lsp.enabled from a project config is ignored",
        "models.{id}.options from a project config is ignored",
        "is defined by your config; the project entry is ignored",
        "from a project config is ignored (extensions.project is false)",
        "{source}: verify.command {why}",
        "default_agent from a project config is ignored",
        "ui from a project config is ignored",
        "tui.keybinds from a project config is ignored",
        "tui.permission_mode from a project config is ignored",
        "hooks and LSP server settings from a project config are ignored",
        "skills.paths entry {entry} is outside the project",
        "hooks.{id}.tools applies to pre_tool and post_tool hooks only",
        "isolation.outside entry {entry} is not mcp:<name>",
        "isolation.outside: {entry} is defined by a project config",
        "models.{id}.options.{key} is set by hae itself",
        'tui.theme{}; it takes "dark"',
        'tui.motion{}; it takes "full"',
        "plugins.paths entry {entry} is outside the project",
        "plugin '{name}' is defined by your config",
        "is defined by your config; only the project's permission rules",
        "forge.{host}.ca_file {path:?} is ignored",
        "is on another provider than your config's model",
      ],
      "crates/hae-config/src/web.rs": ["(only your config sets the allow list)"],
      "crates/hae-core/src/commands/mod.rs": ["command task of your config runs instead of the built-in /task"],
      "crates/hae-core/src/run.rs": ["is on another provider than this session and was set by the project"],
      "crates/hae-web/src/registry.rs": ["web.sources.{id}.key_env in a project config is ignored", "web.sources.{id}.enabled: true in a project config is ignored"],
    },
  },
  {
    why: "§7.4, [A13]: the file itself cannot be written (a link, broken, not an object), so nothing but a hand puts it right.",
    in: {
      "ui/src/pages/team/words.ts": ["the first step below is the line to add by hand"],
      "crates/hae-config/src/mcp_write.rs": ["is a symbolic link; edit it yourself", "is not plain JSON; edit it by hand"],
      "crates/hae-config/src/write.rs": ["is a symbolic link; edit it yourself", "is not an object; edit it yourself"],
      "crates/hae-core/src/team_start.rs": ["could not be written: add this line to it by hand", "could not be written. Add {line} by hand", "\"team\": {{ \"repository\": \"{}\" }}"],
      "crates/hae-host/src/settings.rs": ["your settings file does not load; put it right by hand"],
      "crates/hae-tui/src/team/start.rs": ["not changed: add the line of step 1 by hand"],
    },
  },
  {
    why: "What hae team init and hae team join print in a shell: the line to add, or (init at a terminal, T78-001) the line it just wrote and where; Team in the page and /team start do it by themselves.",
    in: { "crates/hae/src/team_cmd.rs": ["in your settings file so hae uses this team", "restart a running hae to use the team"] },
  },
  {
    why: "D5, §12: a project's own file is shared through git; the page never writes it.",
    in: {
      "ui/src/pages/settings/Layers.tsx": ["notes about settings written by hand: a project's, a plugin's"],
      "crates/hae-config/src/mcp_write.rs": ["the project has a hae.jsonc; add the server there by hand"],
      "crates/hae/src/mcp_cmd.rs": ["is defined by a project config; edit that file", "a project's file is not imported as yours"],
    },
  },
  {
    why: "It says which surfaces may send a writing command (a person's own), not what to do in a terminal.",
    in: {
      "crates/hae-core/src/commands/config.rs": ["/config set changes your settings, so only a person can use it"],
      "crates/hae-core/src/commands/mod.rs": ["acts for you, so only a person can use it"],
      "crates/hae-core/src/commands/team.rs": ["writes to a forge and your settings, so only a person can use it"],
    },
  },
  {
    why: "The answer of the typed /config line (the terminal's own way): the person has just typed the key.",
    in: { "crates/hae-core/src/commands/config.rs": ["set <key> <json> saves one to your config", "saved to {shown}. New chats use it", "tui.permission_mode cannot be yolo"] },
  },
  {
    why: "A fact with no instruction, or a value --json prints: where a key or a server is defined, or which file is meant.",
    in: {
      "crates/hae/src/key_cmd.rs": ["your config"],
      "crates/hae/src/main.rs": ["{} (your mcp.json, every project)"],
      "crates/hae/src/mcp_cmd.rs": ["your config", "or pass --literal to copy it in clear (mcp.json, mode 0600)"],
    },
  },
  {
    why: "The model reads it, not a person: the system prompt.",
    in: { "crates/hae-core/src/prompt.rs": ["You are Haecceity, a general-purpose AI agent running in a terminal harness"] },
  },
  {
    why: "A line of the log file, for who reads logs.",
    in: { "crates/hae-knowledge/src/extract/walk.rs": ["knowledge.exclude {g:?} ignored", "the walk stopped at {} files (knowledge.max_files)"] },
  },
  {
    why: "E12: a front end with no trust screen (a script, an editor); never the page.",
    in: { "crates/hae-core/src/run.rs": ["trust decisions are taken only on the TUI's trust screen"] },
  },
  {
    why: "It names the place in the page first; the command is the terminal's way to the same thing.",
    in: {
      "crates/hae-core/src/commands/doctor.rs": ["save a key: web page, Settings › Providers and keys"],
      "crates/hae-core/src/permission.rs": ["Save the key in the web page instead (Settings › Providers and keys"],
      "crates/hae-core/src/commands/mcp.rs": ["sign in from the web page (Settings › Connections › {shown}), or with"],
      "crates/hae-core/src/team_start.rs": [
        "they join from Team › Join, or with hae team join",
        "first: web page, Settings › Team and forges › Sign in, or hae forge login {host}",
        "(you sign in to a forge in Settings › Team and forges, or with hae forge login)",
      ],
      "crates/hae-forge/src/lib.rs": ["needs sign-in (web page: Settings › Team and forges, or hae forge login <host>)"],
      "crates/hae-host/src/doctor.rs": ["save a key: web page, Settings › Providers and keys", "hae key set keeps it where those commands cannot read it"],
      "crates/hae-mcp/src/lib.rs": ["Web page: Settings › Connections › {shown} › Sign in. Or run"],
      "crates/hae-provider/src/error.rs": ["save one in the web page (Settings › Providers and keys)"],
      "crates/hae-team/src/repo.rs": ["needs sign-in (web page: Settings › Team and forges › {host}, or hae forge login {host})", "needs sign-in (web page: Settings › Team and forges, or hae forge login)"],
    },
  },
  {
    why: "ST7c: what the page never shows: the command a terminal's Team screen offers to copy (the page signs in itself), and hae forge login's own way out for a Gitea too old to sign in to, a token of a variable ([A5]).",
    in: {
      "crates/hae-forge/src/auth.rs": ["(hae forge login <host> --pat-env VAR)"],
      "crates/hae-team/src/start.rs": ["hae forge login {}"],
    },
  },
  {
    why: "Not a setting: the terminal's command for the team, the map, a server or a skill; the page has its own place and words for what it can do.",
    in: {
      "crates/hae-config/src/child.rs": ["hae doctor says more"],
      "crates/hae-config/src/mcp_write.rs": ["is already defined (`hae mcp get {0}` shows where)"],
      "crates/hae-core/src/commands/card.rs": ["not joined to the team (hae team join)"],
      "crates/hae-core/src/commands/doctor.rs": ["`hae extensions` shows its source"],
      "crates/hae-core/src/commands/knowledge.rs": ["`hae knowledge forget <key>`"],
      "crates/hae-core/src/commands/team.rs": ["not joined (hae team join)", "not joined to the team (hae team join)"],
      "crates/hae-core/src/knowledge.rs": ["`hae knowledge forget {}` removes it"],
      "crates/hae-core/src/skill.rs": ["more lines: hae skills inspect {name}"],
      "crates/hae-core/src/team.rs": ["team configured but not joined: run hae team join", "not joined to the team (hae team join)", "has no readable roster yet (hae team sync)", "the next sync sends it (hae team sync; /team outbox lists what is kept)"],
      "crates/hae-core/src/team_start.rs": ["hae team roster scope add {}/{}"],
      "crates/hae-knowledge/src/query.rs": [". Read one with `more`: hae knowledge more {} {}"],
      "crates/hae-knowledge/src/sqlite/mod.rs": ["a session or `hae knowledge build` updates it"],
      "crates/hae-skills/src/cli.rs": ["hae skills: {line}"],
      "crates/hae-skills/src/store.rs": ["use `hae skills update {name}` or uninstall it first"],
      "crates/hae-team/src/build.rs": ["with the one `hae team init` printed"],
      "crates/hae-team/src/lib.rs": ["no publishing key: run `hae team join` first", "hae team: {}", "no identity file: run `hae team join`", "hae team: publish {} packet(s)"],
      "crates/hae-team/src/repo.rs": [
        "already holds a team; use `hae team join`",
        "hae team init",
        "members compare this fingerprint when they join",
        "This repository is a Haecceity team knowledge repository",
        "a lead runs `hae team init` first",
        "hae team join",
        "the identity file is not pushed yet ({reason}): run `hae team join` again",
        "ask a lead to vouch for it: `hae team roster add",
      ],
      "crates/hae-team/src/start.rs": ["one commit `hae team init` pushed to {branch}", "one commit `hae team join` pushed to {branch}"],
    },
  },

  // --- Until the second step (SETTINGS-UI-AUDIT.md §4.3, §4.4).
  {
    why: "Second step: GitHub Enterprise as a forge's kind has no control in the page yet.",
    in: { "crates/hae/src/forge_cmd.rs": ["for GitHub Enterprise Server set"] },
  },
  {
    why: "Second step, ST6a (W11): a provider's address and a provider of your own are not in the page yet.",
    in: {
      "ui/src/pages/setup/Setup.tsx": ["A server elsewhere is set in your config.", "your config"],
      "crates/hae-core/src/commands/doctor.rs": ["set providers.{}.base_url"],
      "crates/hae-provider/src/registry.rs": ["set providers.{id}.base_url"],
      "crates/hae-tui/src/first_run.rs": ["A server elsewhere is set in your config."],
      "crates/hae/src/key_cmd.rs": ["has no http or https address (providers.{id}.base_url)"],
    },
  },
  {
    why: "Second step, ST6a: a provider's own settings (providers.<id>.settings) are not in the page yet.",
    in: {
      "crates/hae-provider/src/claude_code/extra_usage.rs": [
        "Set providers.{PROVIDER}.settings.extra_usage to 'ask' or 'stop'",
        'set providers.{PROVIDER}.settings.extra_usage to "notify"',
        "set providers.{PROVIDER}.settings.extra_usage_allowed_until",
        'set providers.{PROVIDER}.settings.extra_usage to "ask"',
      ],
      "crates/hae-provider/src/claude_code/mod.rs": [
        "(setting `providers.claude-subscription.settings.{setting}`)",
        "Claude request cancelled while waiting for a free Claude Code slot",
        "Claude Code call waiting {} s for a free slot",
      ],
    },
  },
  {
    why: "Second step: the registry's address (mcp_catalog.url) has no control yet; the page also finds this refusal by these words (T54-012).",
    in: {
      "ui/src/state/catalog.ts": ["mcp_catalog.url is refused"],
      "crates/hae-host/src/catalog.rs": ["no registry was asked. Fix it in your config", "the catalog asks no registry until it is fixed"],
      "crates/hae-host/src/doctor.rs": ["set mcp_catalog.url to an https address, or remove it"],
    },
  },
  {
    why: "Second step, ST6b, ST6c: a row with page: false (one model's numbers, language servers, hooks, checks, project extensions, a server's sign-in app, the team's limits, your own search server).",
    in: {
      "crates/hae-core/src/commands/doctor.rs": ["set models.<id>.context_window and max_output_tokens", "install it or set lsp.servers.<id>.command"],
      "crates/hae-core/src/commands/memory.rs": ["(not loaded: extensions.project is off)"],
      "crates/hae-core/src/commands/trace.rs": ["it comes when a turn completes (verify.report on)"],
      "crates/hae-core/src/run.rs": ["verify.command finished", "verify.command not approved; no declared check this session"],
      "crates/hae-core/src/team_start.rs": ["is above team.max_clone_mib ({} MiB); not cloned"],
      "crates/hae-mcp/src/auth.rs": ["set mcp.<name>.oauth.client_id to a client you registered"],
      "crates/hae-team/src/repo.rs": ["above team.max_clone_mib ({max_mib}); not cloned"],
      "crates/hae-tui/src/render.rs": ["verify.command (the check run at turn end)"],
      "crates/hae-web/src/adapters/remote.rs": ["web.server.url is not set", "the request is not addressed to web.server.url"],
      "crates/hae-web/src/registry.rs": ["web.server.url is not set"],
      "crates/hae/src/main.rs": ["the declared check (verify.command or --check) failed", "off (extensions.project is false)"],
    },
  },
  {
    why: "A headless run's line about a server nobody approved: /trust comes first, and the rule is for a script, where nobody can type it.",
    in: { "crates/hae/src/main.rs": ["approve it in the TUI: /trust, or with a permission rule in your own config"] },
  },
];
