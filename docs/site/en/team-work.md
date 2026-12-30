# Work with a team

Open **Team** in the page. It has five tabs: **Map**, **Board**, **Triage**, **Directives** and **Ontology**. In a chat, `/team` shows your role, what waits for you, and the last sync.

## Publish what you worked on

When a chat ends, Haecceity prepares a work record of it and asks you. Look at it exactly as it would leave:

```text
/team publish --view
```

Then send it with `/team publish`, or with **Publish it** in the page.

A work record holds:

- your account and the day
- the repository, the branch and its base, and the commits the chat made
- the files it read, edited or created, and the functions it edited
- the card it was about, and that card's title
- the last outcome, such as `checked`
- the topics and decisions a model named, as short labels

It never holds your messages, the answers, output of tools, the contents of files, how long you worked, or which model you used. If something in it looks like a key, it is not published, and Haecceity shows you the line.

`hae run` prepares no records.

A chat that waits stays in `/team` until you publish it. You cannot dismiss it.

### Take one back

`/team withdraw <record>` makes everyone's Haecceity forget it. The file stays in the history of the git repository.

### Publish without being asked

**Settings › Team and forges › At the end of a session** has three choices: ask, publish by itself, never. With the second one you do not see a record before it leaves, and git keeps it. Only you can change this. A lead cannot.

Under **More** in the same section are how often Haecceity looks for news, when a session ends or a card is stalled, how long details are kept, and the limits of the team's directions and repository.

## The board

**Board** shows the issues and pull requests of the team's repositories in five lanes. `/kanban` shows those of the project you are in, `/kanban --all` all of them.

Cards move by themselves:

| Lane | When |
|---|---|
| Done | The issue is closed or the pull request is merged. |
| Review | A pull request is open for it. |
| Doing | Its branch had a commit or a chat in the last seven days. |
| Next | Someone put it there. |
| Backlog | Everything else |

Drag a card to pin it to a lane, or type `/card pin 42 next`. **Unpin** lets it move again. Pinning does not close the issue.

Haecceity links a chat to a card when the name of the branch has its number, such as `fix-42`. Otherwise it may ask **On card #42 …?** after the first turn. `/card 42` links the chat yourself, and `/card unlink 42` takes that back.

`/card comment 42 <text>` and `/card close 42` write to GitHub or Gitea as you.

To give the board to someone without Haecceity, run `hae team export`. It writes one HTML file that opens in any browser.

## See what others did

Ask as you would about your own work:

```text
/knowledge made src/export.py
/knowledge open billing#42
```

The answer has your teammates' records too: who, when, which branch and which commits. The agent finds them the same way, so you can write "continue what Luis started on #42". A record does not say what was assumed or what is left. Write that in a comment on the issue.

## Directives

A directive is a short decision of a lead that reaches everyone's agent:

```text
/directive new Keep money in cents | Store every amount as whole cents, never as a decimal.
```

After the next sync, each agent sees its title at the start of every turn and can open the rest. It is guidance and gives no permission. `/team mute <id>` hides one for you. `hae run` ignores directives, except in `/review`.

## Words of the team

**Ontology** holds the terms the team agreed on, such as "Invoice" or "Tax form". The map links every card, file and chat that uses them. Anyone can propose one with `/ontology propose <word>`. A lead approves, renames and joins them.

## Share a piece of a chat

This is off. Turn it on in **Settings › Team and forges › Sharing from a chat**, for notes only or also for excerpts. Then:

```text
/team share note <id>
/team share turn 3
```

Haecceity shows the exact text and who can read it. The last line is the command that sends it. Read the text first: Haecceity does not know which words are names of people or clients.

A piece can be withdrawn, but it stays in the git history.

## What everyone can see

Everyone who can read the team repository can read every record. A lead sees the same as anyone else. Haecceity keeps no hours, no usage and no ranking of people.
