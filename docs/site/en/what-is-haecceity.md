# What Haecceity is

Haecceity is a program that puts an AI model to work on a project on your computer. You write what you want. The model reads your files, edits them and runs commands, and Haecceity decides what may run without asking you. It also builds a map of the project, so that the model can look things up instead of guessing. For work that is in no project, there is [a chat with no folder](no-folder.md).

The command is `hae`. The name is said hek-SEE-i-tee.

## Three ways to use it

| Where | How you open it | Good for |
|---|---|---|
| Your terminal | `hae` in a project folder | Working next to your shell and editor |
| Your browser | `hae serve --open` | The knowledge map, the team board, the settings page |
| A window on macOS (on Linux, a preview) | Its icon, or `hae app` | The same page as the browser, in a window of its own |

All three run the same engine. They use the same chats, the same settings and the same rules. There is also [`hae run`](scripts.md) for scripts, which takes one message and prints one answer.

## What it is not

- **It is not a model.** You bring one: a key for NVIDIA, OpenAI, Anthropic or OpenRouter, or a server on your own computer such as Ollama. [Choose a model](models.md) explains how.
- **It is not a service.** There is no Haecceity account and no Haecceity server. Your messages go from your computer to the provider you chose.
- **It is not a sandbox.** A command you allow runs with your account. [The isolation](isolation.md) closes some places to it, such as your saved keys and your `.env` files, and leaves the rest of your files open.
- **It is not finished.** This is an alpha. Commands, settings and file formats may change before version 1.0.

## Where it runs

| System | Terminal and page | Desktop app |
|---|---|---|
| macOS, Apple silicon or Intel | Yes | Yes |
| Linux, x86_64 or aarch64, glibc 2.35 or newer | Yes | [Preview](desktop-app.md#on-linux-a-preview): X11 only on CI, not tried by a person |
| Windows | No | No |

The page is tested in Chrome on macOS. Firefox, Safari and other systems have not been checked by a person.

The instructions Haecceity gives the model were tuned and measured on NVIDIA Nemotron models only. Other models work through the same interface, but how well they do the work has not been measured.

## Where to go next

- [Install it](install.md), then have [your first chat](first-chat.md).
- Read [Permission modes](permission-modes.md) before you let it work alone.
- Look up a word in the [glossary](glossary.md).
