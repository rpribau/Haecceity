# Privacy and security

There is no Haecceity server. The program has no account, no telemetry and no crash reports. It connects to the services below and to no other by itself.

| To whom | What | When |
|---|---|---|
| Your model's provider | Your messages, the files and outputs the agent read, your `AGENTS.md`, your memory, a short summary of the map, your key | Each step of a turn |
| The same provider | Your last message and the answer, for the [names on the map](knowledge-map.md#the-names-a-model-adds) | After a turn, unless you turn it off |
| Websites | The [question or the page](web.md#what-leaves-your-computer), and your IP address | When the agent searches |
| MCP servers at an address | What the agent sends to their tools | When it uses them |
| The MCP registry | The words you search for | When you search it in **Add a server** |
| GitHub or your Gitea | Reads issues; writes [work records](team-work.md#publish-what-you-worked-on) and what you comment | Only with a team |
| GitHub | [Which version is the newest](#the-question-about-new-versions) | At most once a day, unless you switch it off, and when you run `hae update` |
| GitHub | The download | When you install or update Haecceity, or install a skill |

A command that the agent runs can connect to anything. The isolation does not limit the network.

With a [model on your own computer](local-models.md) and the web off, a chat sends nothing out unless a command or a server does.

What a provider keeps, and for how long, is in its own terms. Haecceity cannot delete it.

## The question about new versions

Once a day, when you start it, Haecceity asks github.com which version is the newest.

- **What the request carries:** the name `Haecceity`. GitHub also sees your network address, as any site does.
- **What it does not carry:** your version, an account, a key, your GitHub sign-in, or anything about you, your projects or your chats.
- **When it is not made:** the first time you start Haecceity, which only tells you about it; in `hae run` and `hae acp`; and in a `hae` you built from source.

Nothing is installed unless you ask. To switch it off, turn off **Tell me when a new version is out** in **Settings › About**, or set `HAE_NO_UPDATE_CHECK=1`. [Updating](updating.md#switch-the-check-off) has both.

When you update, GitHub also sees which version you download.

## What stays

| Folder | What is in it |
|---|---|
| `~/.config/hae/` | Your settings, commands, skills and snippets |
| `~/.local/share/hae/` | Chats, maps, copies of files for going back, memory, saved keys, sign-ins |
| `~/.local/state/hae/` | Logs, approvals, the list of your projects, the list of web requests, the last answer about new versions |

Nothing in these folders is encrypted. Only your account can read the keys and the chats. A backup of your home copies them all.

Chats stay until you delete them. `/knowledge forget <chat>` deletes one with everything about it. A chat with no folder has to [move to a project](no-folder.md#move-it-into-a-project) first. To delete it all, see [Uninstall](install.md#uninstall).

## What protects you

- In manual mode, no file changes and no command runs [without your yes](permission-modes.md).
- The [isolation](isolation.md) keeps the agent's commands away from your keys, your chats, your `.env` files and Haecceity's settings.
- What a repository brings to run [waits for your approval](project-code.md).
- The page answers only on your own computer, and only to a browser you paired.
- A [chat with no folder](no-folder.md) asks before it looks into any folder. For your home folder and your folders of keys it asks every time.

## What does not

- **A model can be fooled.** A web page, a file or a server's answer can hold orders for it. Haecceity marks that text as data. That helps, and it does not always work. What counts is what you allow.
- **An allowed command has your rights.** It can read `~/.ssh`, delete your files and send things out, also in a chat with no folder.
- **A paired browser sees more than one project.** It can read the chats of all your projects, see the names of your folders and open one as a project. Turn off **Folders in the page** in **Settings › Isolation** to limit it to folders that have chats.
- **Secrets are found by their shape.** Haecceity hides what looks like a key in several places. It can miss one.
- **The page has no encryption.** It does not leave your computer. A program that runs as you could read its link before you use it. The terminal prints `paired a browser` each time.
- **The program is an alpha**, and no outside company has reviewed its security.

For work that must not touch the rest of your computer, run Haecceity in a virtual machine or with a separate user.
