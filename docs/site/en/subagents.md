# Subagents and your own agents

## Hand a search to a subagent

```text
/task where is the total computed
```

A subagent called `explore` searches the project and reports back. Your chat gets the report and not the twenty files it had to open:

```text
    explore  where is the total computed                                 41s · 16.5k tokens · by you
             12 calls · read 6 files · changed nothing                               ctrl+o report

  The total is computed in src/export.py:4 (total).
```

`explore` can only read, search and use the knowledge map. It sees the text of your task and nothing else of the chat, so say what to look for and where.

The model can also start a subagent by itself. On NVIDIA's Nemotron models it is not offered `explore`, but `/task` works. How often other models do it, and whether it helps, has not been measured.

`/tasks` shows the subagents of this chat with their time and tokens. Esc stops all of them.

## Your own agent

In the page: **Settings › Agents and commands › Add an agent**. It is yours, in every project. New chats use it; the list of agents to choose from shows it after a restart.

An agent can also be a Markdown file. This one goes in `~/.config/hae/agents/reviewer.md`, or in `.hae/agents/reviewer.md` inside a project:

```markdown
---
description: Reviews one file for mistakes. Read-only.
mode: subagent
steps: 20
permission:
  edit: deny
  bash: deny
---
You review the code you are pointed at. Answer in at most 15 lines,
each finding with a path:line reference. Do not change anything.
```

Restart Haecceity, then call it by name:

```text
@reviewer check the error paths of src/export.py
```

`mode` says where the agent can be used:

| `mode` | You can |
|---|---|
| `subagent` | Call it with `@name` or `/task @name`. The model can call it too. |
| `primary` | Choose it for a whole chat: Tab in the terminal, `/agent <name>`, or `hae --agent <name>` |
| `all` | Both. This is the value when you leave `mode` out. |

The text below the second `---` replaces Haecceity's own instructions for that agent.

| Field | Meaning |
|---|---|
| `description` | What the model reads when it chooses an agent |
| `model` | A model for this agent. Without it, the model of the chat. |
| `permission` | Rules in the form of [your own rules](permission-rules.md) |
| `steps` | The most steps in one turn. A subagent without it stops at 50. |
| `temperature`, `top_p` | Passed to the model |
| `instructions` | `false` leaves out `AGENTS.md` and the like |
| `hidden`, `disable` | Leave it out of the lists, or turn it off |

`/agents` lists the agents Haecceity found.

## What a subagent may do

A subagent follows the mode of the chat, its own rules, and every `ask` and `deny` of the agent that called it. When it needs your yes, the question names it. It cannot start another subagent and cannot ask you an open question.

Nothing of it is saved but a summary. You cannot resume it.

## Limits

One turn can start 8 subagents. Together they can use 200,000 tokens, and each one can run for 10 minutes. At the limit it writes down what it found and ends.

Subagents that only read run three at a time. On NVIDIA and on local servers they run one at a time. A subagent that can write or run commands always runs alone.

Change these limits in your settings file under [`subagents`](config.md#subagents).

You change these limits in **Settings › Agents and commands**. Raising one asks you first.
