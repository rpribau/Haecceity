# Haecceity in your terminal

```sh
cd billing
hae
```

Type a message and press Enter. Press `?` on an empty message to see every key.

```text
  billing
  main · last session today

  hae knows 20 things here: 5 files and 0 sessions. /knowledge opens them.

▌ Ask · / commands · @ files or subagents · ? keys
  manual · demo · high                                                                         hae
```

The last line shows the [mode](permission-modes.md), the model, the thinking level, and later the outcome of the last turn. The program often says "session" where this documentation says "chat". They are the same thing.

## Keys

| Key | What it does |
|---|---|
| Enter | Send. While the agent works, put the message in the queue. |
| Shift+Enter, Alt+Enter, Ctrl+J | New line |
| Ctrl+S | [Steer](steer-and-queue.md): the agent follows the message now |
| Esc | Stop the turn, or leave a screen |
| Esc twice | [Go back](go-back.md) to an earlier message |
| Shift+Tab | Next mode |
| Tab | Next [agent of yours](subagents.md#your-own-agent). When something waits for you, move the keys to it. |
| Ctrl+T | Turn thinking on or off |
| Ctrl+O | Open or fold the details of a turn |
| Ctrl+G | The evidence behind the [outcome](check-the-work.md) of the last turn |
| Page Up, Page Down | Scroll |
| `[` and `]` | Previous and next turn, when the message is empty |
| Ctrl+C | Clear the message. On an empty one, quit. |
| Ctrl+D | Quit |

Some terminals do not report Shift+Enter. Ctrl+J works in all of them.

You can change most keys in the page, in **Settings › Terminal**, or in your [settings file](config.md#tui). This turns off Tab for agents and moves steering to F5:

```jsonc
{
  "tui": {
    "keybinds": { "agent_cycle": "none", "input_steer": "f5" }
  }
}
```

Esc, Ctrl+C and Ctrl+D always work.

## Start it another way

| Command | What it does |
|---|---|
| `hae --continue` | Opens the most recent chat of this project |
| `hae --session <id>` | Opens one chat by its id |
| `hae --model <provider/model>` | Uses another model this time |
| `hae --permission-mode plan` | Starts in another mode |

## Colors, motion and the mouse

These are in **Settings › Terminal** in the page, or in the settings file under `tui`:

- `"theme"`: `"auto"`, `"dark"` or `"light"`
- `"motion": "reduced"`: less movement on the screen
- `"ascii": true`: plain characters, for terminals that draw boxes badly
- `"mouse": false`: your terminal selects text with the mouse again. The wheel then no longer scrolls the chat.

## With a screen reader

```sh
HAE_SCREEN_READER=1 hae
```

Or set `"tui": { "screen_reader": true }` for good. Every line then starts with a word that says what it is, and nothing changes on the screen unless something happened:

```text
You: fix the rounding of the total
read src/export.py: ok
edit src/export.py: ok, 1 lines added, 1 removed
ran python3 -m unittest -q: ok
Answer: The total was rounded to whole units. It now keeps two decimals, and the tests pass.
Checked: python3 exited 0
Status: manual, demo, high
> Ready. Type a message and press Enter.
```

A question is one line that ends with its choices. Press Tab, then the number:

```text
Question: edit "src/export.py"? Choices: 1 once, 2 always, 3 no.
```

Nobody has used this mode with VoiceOver or NVDA yet. The lists behind `/model`, `/trust` and `/knowledge` still use columns.
