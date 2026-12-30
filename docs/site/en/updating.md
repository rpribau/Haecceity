# Updating

Run this in your terminal:

```sh
hae update
```

```text
Updating hae 0.3.2 to 0.3.3.
hae-install: downloading Haecceity 0.3.3 for x86_64-unknown-linux-gnu
hae-install: checksum ok
hae-install: installed /home/ana/.local/bin/hae
…
Updated to 0.3.3. Quit hae in your other terminals, and hae serve, and start them again. If the desktop app is open, quit it and open it again.
```

Your settings, keys and chats stay as they are. A `hae` that is open keeps running the old version until you quit it.

Versions before 0.3.2 do not have this command. Use [the install line](#with-the-install-line).

## In the desktop app

Click **Update**, in the line at the foot of the sidebar or in **Settings › About**. Haecceity asks once and says what stops: the turns that are running. A message you are typing is not kept.

After **Update and open again**, it downloads and checks the new version, closes, and opens again on the project you were in. Your chats are kept. Open the one you were in from the sidebar. While you read **Updating to 0.3.3…**, do not close or reload that window: that stops the update.

In a browser there is no **Update** button. The page shows `hae update` to copy, because a page only proves that a browser was paired, not that you are the one asking. Whoever started `hae serve` has a terminal.

## How you find out

When there is a new version, Haecceity says so the next time it starts:

```text
Haecceity 0.3.3 is out (you have 0.3.2). To update: hae update
```

| Where | What you see |
|---|---|
| The terminal and `hae serve` | That line, at every start until you update |
| The page and the app | **0.3.3 is out** at the foot of the sidebar, with **What changed**, which opens the release on GitHub |
| **Settings › About** | The version you have and the new one |
| `hae --version` | One more line at the end |
| `hae doctor` | The `update` row |

To know, it asks GitHub at most [once a day](privacy.md#the-question-about-new-versions), when you start it. What it learns shows at the next start, or when you reload the page. The first time you start Haecceity it tells you about this and does not ask. `hae run` and `hae acp` never ask and never mention it.

You hear of stable versions only, not of pre-releases.

To ask now, without changing anything:

```sh
hae update --check
```

## What it does, step by step

1. It makes sure that nobody replaced `hae` while it was open.
2. It asks GitHub which stable version is the newest. If yours is, it says so and stops.
3. It downloads that version's installer from GitHub and runs it. It is the same script as the install line.
4. The script downloads the build for your computer and checks its SHA-256 sum against the one published with the release.
5. It replaces `hae` in the folder where yours is, and the desktop app if you have it.
6. It starts the new `hae` once to see that it answers with its version.

The sum finds a damaged download. It is published in the same place as the build, so what you trust is GitHub and the project's account, as with the install line.

## What it never does

- **It never updates by itself.** You type the command or click the button. `hae update` refuses when a command of the agent starts it.
- **It never installs an older version.**
- **It never replaces a `hae` you built from source**, with `cargo install` or another way. It never asks about new versions there either. Build the new version the way you built the one you have.
- **It never adds the desktop app if you do not have it.** That goes for Linux too: 0.3.2 is the first version with an app there (a [preview](desktop-app.md#on-linux-a-preview)); if your `hae` has none, run the install line once to get it.

## Switch the check off

In **Settings › About**, turn off **Tell me when a new version is out**. In the [settings file](settings.md#the-file) it is:

```jsonc
{ "update": { "check": false } }
```

Or set a variable, to any value that is not empty:

```sh
export HAE_NO_UPDATE_CHECK=1
```

It is also off where the variable `CI` is set. A project cannot change it. `hae doctor` names what switched it off:

```text
ok    update      off (update.check)
```

`hae update` still works, because then it is you who asks.

## When it does not work

| It says | What to do |
|---|---|
| `Could not check for a new version: no answer from GitHub.` | Check your connection and try again. |
| `Could not check for a new version: too many requests from this network, try later.` | Wait, or use the install line. |
| `Could not check for a new version: GitHub answered something unexpected.` | Try later. If it goes on, use the install line. |
| `Another hae is checking or updating now. Try again in a moment.` | Let the other one finish. A lock left by a program that died is taken at once; if this goes on with nothing running, wait fifteen minutes. |
| `hae was already updated. Quit this one and start it again.` | Do that. The new version is in place. |
| `Not updated: hae is still 0.3.2.` | The lines above it say why. Fix that and run `hae update` again. |
| **Haecceity was updated.** | The app and `hae` are of two versions. Run `hae update` in a terminal, then quit the app and open it again. If that does not help, run the install line. |
| `The desktop app beside hae is 0.3.2, hae is 0.3.3` | An update stopped half-way. Run `hae update`: it finishes it. |

If an update stops half-way, you still have a `hae` that works, the old one or the new one: the file is replaced in one step. Run `hae update` again. If only the desktop app stayed old, `hae update` and `hae doctor` say so, and `hae update` finishes it.

Behind a company proxy that opens encrypted connections, `hae update` may not get through. The install line uses your own certificate settings.

## With the install line

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh
```

It replaces `hae` with the newest stable version and keeps your settings, keys and chats. Quit the desktop app and every `hae` first, and start them again after.

To go back to an older version, name it:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | HAE_VERSION=0.3.1 sh
```

An older version may not open chats that a newer one wrote. A chat in which you [went back](go-back.md) needs 0.3.2 or newer.

What changed in each version is on [GitHub](https://github.com/rpribau/Haecceity/releases). `hae --version` and **Settings › About** say which one you have.
