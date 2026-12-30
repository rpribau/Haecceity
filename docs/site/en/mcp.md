# MCP servers

An MCP server gives the agent more tools: your issue tracker, a database, a browser.

## Add one in the page

Open **Settings › Connections › Add a server** and choose:

- **From the registry**: search the public list of servers and pick one. Only servers at an address are offered there.
- **At an address**: enter the name and the address someone gave you.
- **A program on this computer**: enter the name, the program and its arguments.

Haecceity shows what it will write and asks. If the server needs a key, open it in the list, and under **What it needs to sign in** click **Add its value**. If it has a sign-in page, click **Sign in**.

The server starts in your next chat.

## Add one from a shell

```sh
hae mcp add tickets https://mcp.example.com/mcp --header 'Authorization=Bearer {env:TICKETS_TOKEN}'
hae mcp add browser -- npx -y @playwright/mcp@latest
```

The first is a server at an address. The second is a program, with its command after `--`. `{env:TICKETS_TOKEN}` reads the key from a variable when Haecceity starts. A key written directly is refused:

```text
hae: header Authorization: looks like a secret. Write it as a reference, e.g. --header 'Authorization=Bearer {env:TICKETS_TOKEN}' …
```

For a server with a sign-in page, run `hae mcp login tickets`. Your browser opens. On a computer without one, add `--no-browser` and follow what it prints.

Then test it:

```sh
hae mcp test tickets
```

A server added this way starts after you approve it. Haecceity asks at the next start, or with `/trust`.

## Bring them from another tool

```sh
hae mcp import --dry-run
```

This lists the servers of Claude Code, Claude Desktop, Cursor, VS Code, OpenCode and Codex on this computer and writes nothing. Without `--dry-run` it asks and then copies them. Keys written in those files are not copied; it tells you which servers need one.

## Use them

You do not have to call a server. The agent sees its tools and uses them when they fit. In manual mode it asks each time.

| You want | Command |
|---|---|
| See the servers and their state | `/mcp` |
| Turn one off in this project | `/mcp disable tickets` |
| Start one again | `/mcp reconnect tickets` |
| Attach something from it | `@tickets:` in your message |
| Use a prompt it offers | `/tickets:triage` |
| Remove one | `hae mcp remove tickets` |

A prompt from a server is shown to you in full before it goes to the model, in every mode.

## When it does not start

`hae mcp get tickets --probe` starts it, lists its tools or prints the error, and stops it.

- **It takes too long.** A server has 15 seconds. The first run of an `npx` server downloads it. Raise its wait in **Settings › Connections**, or `startup_timeout_ms`.
- **It cannot read a file or a `.env`.** A server on this computer runs inside the [isolation](isolation.md).
- **It wants to sign in.** `/mcp` says `needs sign-in`. Use **Sign in** or `/mcp login tickets`.

## Before you add one

A server at an address receives what the agent sends it. A server on your computer runs with your account. What a server answers goes to the model, and a hostile answer can try to give it orders. Add the ones you trust.

A project can bring its own servers. They [wait for your approval](project-code.md).

Your servers are in `~/.config/hae/mcp.json`. The keys are not in it.
