# When something fails

Run this first, in the project folder:

```sh
hae doctor
```

```text
ok    config      valid: /home/ana/.config/hae/hae.jsonc
fail  api key     nvidia: absent (tried NVIDIA_API_KEY)
                  fix: save a key: web page, Settings › Providers and keys, or hae key set nvidia; other ways and other providers: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md
warn  models      not checked: no key
ok    data dir    /home/ana/.local/share/hae writable
ok    state dir   /home/ana/.local/state/hae writable
ok    git         git version 2.54.0
ok    isolation   on: the commands the agent runs cannot read your stored keys or .env files, or change Haecceity's settings
ok    web bundle  web UI bf52e187777a (alpha), wire 1
ok    update      not checked yet
7 ok, 1 warn, 1 fail
```

Each line that says `warn` or `fail` has a `fix`. Inside a chat, `/doctor` checks the model and the servers of that chat.

## The model

| Message | What to do |
|---|---|
| `no API key found: set …` | [Save a key](keys.md) for that provider, or choose another model. |
| `authentication failed (401)` | The key is wrong or was revoked. Set it again. |
| `authentication failed (403)` | The key is right, but it may not use this model. |
| `model … unavailable (404)` | The name is wrong or the provider retired it. `hae models` lists what there is. |
| `rate limited` | Haecceity waits and tries again. If it happens often, lower **Requests a minute** in **Settings › Providers and keys**. |
| `no response within … ms` | The provider is slow to begin. Raise **Wait for the answer to start** in the same place. |
| `stream idle for … ms` | The answer stopped in the middle. Send the message again, or raise **Longest pause inside an answer**. |
| `context length exceeded` | Haecceity shortens the chat and goes on. If it repeats, start a new chat. |
| `the provider redirected … does not follow` | The address in your settings is old. Write the new one if you trust it. |
| `transport error` | No connection. Check the network, and that your [local server](local-models.md) is running. |

## The agent

| What you see | Why |
|---|---|
| It says something was refused in `hae run` | Nobody was there to answer. [Scripts](scripts.md#when-something-would-ask) explains what to allow. |
| `Operation not permitted` | The [isolation](isolation.md#what-stops-working) closed that file or program. |
| A program does not find its variables | The [isolation](isolation.md#env-files) hides `.env` files that you did not allow. |
| It stops and asks after the same call failed several times | It repeats itself. Say what to do instead, or change the model. |
| It says `this chat has no folder` | That command needs a project. [Move the chat](no-folder.md#move-it-into-a-project), or start one in a project. |
| It does not know the project | The chat has no folder: below the message box you see `~`. Start a new chat in the project. |
| It answers without doing the work | Some models are weak at using tools. Try another one. |
| A project's server or hook does not run | It [waits for your approval](project-code.md). Type `/trust`. |

## The page and the app

| What you see | What to do |
|---|---|
| **That pairing link was already used or has expired** | Press `p` and Enter in the terminal, and open the new link. |
| **This browser's pairing ended** | `hae serve` was started again. Open the link it printed. |
| `cannot listen on 127.0.0.1:…: Address already in use` | Another program has that port. Leave out `--port`. |
| **Reconnecting to** `hae serve` | It stopped. Start it again and open the new link. |
| `open http://127.0.0.1:…` | You typed `localhost`. Use the address it says. |
| **Not updated** or **Could not check for a new version** | [Updating](updating.md#when-it-does-not-work) has each message. |
| **folder not found** beside a project | Its folder was moved or renamed. Click **Find the folder…** and [say where it is](projects.md#when-a-folder-is-gone). |
| **That is your home folder. Chats with no folder already work from it.** | Your home folder cannot be a project. Choose a folder in it, or use [a chat with no folder](no-folder.md). |
| **Haecceity does not open this folder: it holds keys.** | Choose another folder. Keep your project out of folders such as `~/.config`. |
| **Four projects are working, and that is the most at once.** | Wait for one to finish, or stop one. |
| The page shows one project only | `hae serve` runs with a `--port` [outside its own sixteen](projects.md#where-only-one-project-is-shown). Leave out `--port`. |
| **Haecceity was updated. Start it again to open** … | Quit the app, or stop `hae serve`, and start it again. |
| The app does not find `npx` or your key | Quit it and run `hae app` from a terminal. |

## The terminal

| What you see | What to do |
|---|---|
| `command not found: hae` | [Add the folder to your PATH](install.md#if-the-terminal-says-command-not-found). |
| Shift+Enter sends the message | Your terminal does not report it. Use Ctrl+J. |
| Boxes and lines look broken | Set `"tui": { "ascii": true }`. |
| You cannot select text | Set `"tui": { "mouse": false }`, or hold the key your terminal uses for it, often Shift or Option. |
| `--yolo needs a git repository` | Yolo starts only where git can undo the changes. |

## Report a problem

Open an issue on [GitHub](https://github.com/rpribau/Haecceity/issues) with the output of `hae --version` and `hae doctor`, and what you did. Neither prints a key. Both can show paths with your user name. A log is in `~/.local/state/hae/log/`; read it before you attach it.

If you found a way around a protection, do not open an issue. Use **Report a vulnerability** in the **Security** tab of the repository.
