# Skills

A skill is a folder with instructions for one kind of task. The model sees its name and description, and reads the rest when a task fits.

For something that every task needs, such as how to run the tests, use [AGENTS.md](memory.md#write-an-agentsmd) instead.

## Write one

Create `~/.config/hae/skills/release-notes/SKILL.md`. To share it with a project, use `.hae/skills/release-notes/SKILL.md` there.

```markdown
---
name: release-notes
description: Use when writing release notes. Says how this team words them and where they go.
---
Read `git log` since the last tag. Write one line for each change that a user can see.
Put the newest version first in `CHANGELOG.md`. Leave out refactors.
```

The name must be that of the folder. In the description, say when to use it: that is all the model sees when it decides.

The folder can hold more files, such as scripts or templates. Write `${SKILL_DIR}` in the text for the path of the folder.

`/skills` shows it:

```text
release-notes  ~/.config/hae/skills/release-notes/SKILL.md  ready
```

`/skills reload` finds a skill you added while a chat was open.

## Use it

Ask for the work, and the model loads the skill if it sees the match. Not every model does this well. To be sure, call it yourself:

```text
/release-notes for 1.4
```

A skill gives no permission. What it tells the agent to run still asks.

## Install one

```sh
hae skills search calendar
hae skills install owner/repo/path/to/skill
```

In the page, **Settings › Skills and plugins › Install a skill** does the same. It shows you the files and what the scan found before it installs, and it takes a folder's whole path, not `./folder`.

You can install from:

| Form | From |
|---|---|
| `official/<category>/<name>` | The optional skills of the hermes-agent project |
| `skills-sh/<owner>/<repo>/<skill>` | The skills.sh list |
| `owner/repo/path@ref` | A folder of a GitHub repository |
| `https://…/SKILL.md` | One file |
| `./folder` | Your computer |

Haecceity scans what it fetched and shows what it found:

```text
installed pdf-notes
  trust    local (scan at install: clean)
  license  not stated
  status   installed: approve it with /trust: not offered to the model until it is approved
```

Then approve it with `/trust`, or in **Review** in the page. The approval is for these exact files and this project. If a file changes, it asks again.

If the scan finds something dangerous, it does not install. The scan knows only some patterns, and a clean one proves nothing. Read the skill.

| Command | What it does |
|---|---|
| `hae skills list` | What is installed |
| `hae skills inspect <name>` | Its files and where it came from |
| `hae skills check` | Whether there is a newer version |
| `hae skills update` | Gets the newer versions |
| `hae skills uninstall <name>` | Removes one |

## Use skills you already have

Haecceity does not read the skills in your home that belong to other tools. Name the folder in your settings file:

```jsonc
{ "skills": { "paths": ["~/.claude/skills"] } }
```

In a project, it reads `.claude/skills/` and `.agents/skills/` without that.

A skill can say that it needs a program, a variable or a tool. `/skills` then shows `needs: …`, and the model is not offered it until you have them.
