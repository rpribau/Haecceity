# Scripts, CI and editors

## Run one turn

```sh
hae run "what does this project do"
```

The answer goes to standard output. Notes about tools go to standard error:

```text
[tool] read
[tool] edit
[tool] bash
The total was rounded to whole units. It now keeps two decimals, and the tests pass.
[verdict] checked: python3 exited 0
```

`hae run` starts in **auto** mode: edits and commands run without a question. Choose another mode when you do not want that:

```sh
hae run --permission-mode plan "how would you add a date filter to the export"
```

## When something would ask

Nobody is there to answer, so Haecceity refuses, tells the model, and goes on:

```text
[permission] rejected external_directory /private/etc/* (use --auto to allow)
```

`--auto` says yes to most of these. It still refuses `.env` files, Haecceity's own settings and [code of the project](project-code.md) that you have not approved. It never overrides a `deny` rule.

`--auto` with a repository or a prompt you do not trust means that a stranger's text can run commands with your account. Use a container or a separate user for that.

## Fail when the work is not done

```sh
hae run --check "npm test" "fix the failing test in src/parse.ts"
```

Haecceity runs the check after the turn. The exit code tells your script what happened:

| Code | Meaning |
|---|---|
| 0 | The turn finished. With `--check`, the check passed. |
| 1 | The turn failed or could not start |
| 2 | The command line is wrong |
| 3 | Haecceity stopped a turn that repeated itself without progress |
| 4 | The check failed |

Without `--check`, code 0 only means that the turn ended. It says nothing about the result.

If `hae` is ended by a signal, the code is 128 plus the number of the signal.

## In CI

Give the key as a variable, and the settings as text:

```sh
export OPENAI_API_KEY="$CI_OPENAI_KEY"
export HAE_CONFIG_CONTENT='{"model":"openai/gpt-5.6"}'
hae run --check "npm test" "$PROMPT"
```

A project's own check does not count here until you approve it, so declare it with `--check`.

## Read the events

`--format json` prints one JSON object a line:

```text
{"type":"session_started","protocol_version":5,"session_id":"ses_00006b34203bc3da0182","agent":"build","model":"gpt-5.6",…}
{"type":"turn_started"}
{"type":"text_delta","text":"This project exports invoices to CSV."}
{"type":"turn_finished","reason":{"type":"completed"}}
```

New kinds of event can appear in later versions. Ignore the ones you do not know.

## Slash commands from a script

Most commands work here too, and need no model:

```sh
hae run "/permissions"
hae run "/kanban --all"
```

`hae commands` lists them. Those with `run` in the third column work.

## In an editor

`hae acp` speaks the [Agent Client Protocol](https://agentclientprotocol.com/), so an editor that supports it can be the front end. For Zed, add this to its `settings.json`:

```json
{
  "agent_servers": {
    "Haecceity": { "type": "custom", "command": "hae", "args": ["acp"], "env": {} }
  }
}
```

You answer the questions in the editor. Code that a project brings must still be approved in `hae` or in the page. This was not tried in Zed itself.
