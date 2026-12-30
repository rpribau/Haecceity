# Copy, context and side questions

## Copy an answer

```text
/copy
```

This puts the last answer on your clipboard, as Markdown. `/copy 2` takes the one before it, and `/copy code` the last code block.

In the terminal, the text goes through your terminal program, which works over ssh too. Haecceity cannot tell whether the terminal accepted it. If nothing pastes, use `/export`. Above about 55,000 bytes it refuses and says the same.

## Ask something on the side

```text
/btw which test covers this
```

The model answers from the chat while the agent goes on working:

```text
    aside    which test covers this
             tests/test_export.py, in test_export_keeps_cents.
             8,260 tokens · the agent does not see this
```

The answer is not saved and the agent never sees it. It has no tools, so it can only use what is already in the chat. It costs tokens that `/usage` does not count. It is not offered on `claude-subscription`.

## See what fills the context

A model can read a limited amount of text at once: its context window. Everything in the chat takes part of it.

```text
  /context

    note     context: 8260 / 128000 tokens (6%)
             by part (estimated: characters / 4, so the parts do not add up to the line above):
               system prompt               1,246
                 of it: knowledge map         99
               tools (16)                  5,774
               your messages                   7
               answers and thinking           50
               tool results                  153
```

When it is nearly full, Haecceity replaces the older part of the chat with a summary and goes on. You can do that yourself, and say what to keep:

```text
/compact keep the decision about the date format
```

For a new subject, a new chat is better: `/new`.

## See what runs

`/tasks` lists the subagents of the chat and the commands that were left running. `/tasks stop 1` stops the first command.

## See the tokens

```text
  /usage

    note     session: 32800 in, 240 out (0 reasoning), 33040 total
             last step: 8200 in, 60 out (0 reasoning), 8260 total
             context: 8260 / 128000 tokens (6%)
             cost not available (no price table for the provider yet)
```

Haecceity does not know prices. Look at your provider's page for the cost.

Every command is in the [list of slash commands](slash-commands.md).
