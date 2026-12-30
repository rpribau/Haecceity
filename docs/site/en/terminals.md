# Terminals in the page

Click the terminal icon in the lower right corner of the chat, or press Ctrl+`. A shell opens under the chat, in the project's folder, or in your home folder in a chat with no folder. `/terminal` does the same.

It is your own shell with your own account. The first time, the page says so and asks.

<!-- figure: a terminal open under a chat, with two tabs -->

## What the agent can see

Nothing. The agent cannot type in the terminal and cannot read it. To show it something, select the text and click **Send to chat**. The page shows the exact lines before they are attached to your next message. Look for passwords in them, because they are saved with the chat.

The other way round, **Put in terminal** beside a command writes it at your prompt. It does not run until you press Enter. Read it first.

## Using it

- You can open up to eight, in tabs. Drag the edge of the pane to change its height.
- You see the terminals of the project you are in. Those of another project go on and are there when you return.
- Closing the pane or reloading the page keeps everything running.
- A terminal that no page shows ends after 15 minutes. All of them end when `hae serve` stops.
- Hold ⌘ (Ctrl) to open a link.
- There is no search in the output and no split view.

## Before you use one

Nothing asks before a command runs in this terminal, and the [isolation](isolation.md) does not apply to it.

Anyone who can use your paired page can open a terminal as you. The server prints a line the first time a page opens one.

The agent can change files that your shell reads when it starts, if you allowed it to edit them. A new terminal runs those files, as any terminal would.

To turn terminals off, use **Settings › Isolation › Terminals in the page**.

## When there is no icon

- `hae serve` runs on a port outside 29760 to 29775. Start it without `--port`.
- Terminals are turned off in the settings.
- The isolation does not exist on this system.

`/terminal` says which one it is.
