# Where your key goes

Save the key once:

```sh
hae key set openai
```

It asks for the key and does not show what you type. In the page, use **Settings › Providers and keys › Set up a model**.

The key is saved in `~/.local/share/hae/model-keys/keys.json`. Only your account can read that file. The file is not encrypted.

## Where to get one

| Provider | Where keys are made |
|---|---|
| NVIDIA | build.nvidia.com, under API keys |
| OpenAI | platform.openai.com, under API keys |
| Anthropic | console.anthropic.com, under API keys |
| OpenRouter | openrouter.ai, under Keys |

## Use a variable instead

If your shell already exports the key, you have nothing to do:

```sh
export OPENAI_API_KEY=<your key>
hae --model openai/gpt-5.6
```

A variable wins over the saved key. On macOS, a command the agent runs can read the environment of `hae`, and so a key you exported. A saved key is closed to those commands while the [isolation](isolation.md) is on.

## See, replace, remove

```text
$ hae key list
anthropic            none
nvidia               none
openai               key file, saved 2026-12-29
openrouter           none
key file: ~/.local/share/hae/model-keys/keys.json
```

`hae key list` says where each key comes from and never prints one. `hae key set openai` again replaces a key. `hae key remove openai` removes it. After you replace a key, revoke the old one at the provider.

## In a script

Send the key through standard input:

```sh
printf %s "$KEY" | hae key set openai
```

A key given as an argument is refused, because your shell's history would keep it:

```text
$ hae key set openai sk-…
hae: a key is never given as an argument; what you typed is now in your shell's history: revoke that key
```

## What Haecceity does with it

- It sends the key only to the address it was saved for. If the provider's address changes in your settings, the saved key is not used until you save it again.
- A key from a variable is never sent to an address that was set from the settings page, by this or any later start. Save a key for that address instead. To trust the addresses again, delete the folder `page-addresses` next to your settings file.
- It does not send a key over plain `http` to another computer.
- It removes the key variables from the environment of every command, hook and server it starts.
- A project cannot set a provider or read a key variable in its own settings. A repository you clone cannot choose where your key goes.

Do not write a key inside `hae.jsonc`. It works, but the agent can then no longer read or edit that file for you, and a backup or a shared dotfiles folder would carry the key. If you must name one there, name the variable: `"api_key": "{env:MY_KEY}"`.

The key file is in clear text in any backup of your home folder. Leave `~/.local/share/hae/model-keys/` out of file sync.
