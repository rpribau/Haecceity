# Start or join a team

A team shares what its members' chats worked on: which files, branches, commits and cards. It shares no conversation unless someone chooses a piece of one. Everything travels through one git repository of your own, on GitHub or on [your Gitea](team-gitea.md). There is no Haecceity server.

This part is experimental.

## Start one

1. On GitHub, create an empty repository for the team, for example `acme/team-knowledge`. A private one is the usual choice.
2. Open the page in one of the team's projects: `hae serve --open`.
3. Click **Team**, then **Sign in**. GitHub asks for a code that the page shows you.
4. Enter the address of the empty repository and click **Look at this repository**. Haecceity shows every step it would take and writes nothing yet.
5. Read it to the end and click **Start the team**.

<!-- figure: the Team place with the plan to start a team, read to its end -->

The result shows your **lead key**, a line that starts with `SHA256:`. You are the team's lead.

6. Add the public key it prints to your GitHub account, with type **Signing Key**. The others' programs then trust what you sign.
7. On GitHub, protect the branch `main` of the team repository: require a linear history and do not allow force pushes.

## Invite someone

Haecceity sends no invitations. Give the person write access to the team repository on GitHub, and send them its address and your lead key.

## Join one

1. Open the page in one of your projects and click **Team**.
2. Sign in, click **Invited to a team? Join it**, and enter the address and the lead key.
3. Read the plan and click **Join the team**.
4. Add the key it prints to your GitHub account as a **Signing Key**.

Open a new chat, and it is in the team.

## From a shell

The same with commands. To start:

```sh
hae forge login github.com
hae team init https://github.com/acme/team-knowledge --as github.com/ana
```

```text
team repository ready: https://github.com/acme/team-knowledge (branch main)
your lead key: SHA256:jCQ1KFxIedREiyimmz/f1/yCvuLhx0y8dYFC17ZHKQQ
```

To join:

```sh
hae forge login github.com
hae team join https://github.com/acme/team-knowledge --as github.com/luis --lead-key SHA256:jCQ1…
```

If the command does not say that it added the team to your settings, add it yourself and restart `hae`:

```jsonc
{ "team": { "repository": "https://github.com/acme/team-knowledge" } }
```

## Which projects belong to it

A team started from the page covers the repository you were in. One started with `hae team init` covers everything of the owner of the team repository, here `acme`. Only chats in those repositories can be published, and the board shows only their issues.

A lead adds more:

```sh
hae team roster scope add github.com/acme
hae team roster scope add repo:github.com/acme-labs/tools
```

## What the sign-in can do

GitHub is asked for `repo` and `read:org`. There is nothing narrower for private repositories, so the sign-in can read and write every repository you can. The token is in `~/.local/share/hae/forge-auth/`, and the agent's commands cannot read it.

To use a token of your own, put it in a variable and name it: `"forge": { "github.com": { "token_env": "GITHUB_TOKEN" } }`.

`hae forge status` shows where you are signed in. `hae forge logout github.com` signs you out.

## Limits

- One team per person.
- GitHub and Gitea 1.23 or newer. Not GitLab. Not a GitHub Enterprise on a private network.
- A team cannot be undone from Haecceity. Delete the repository on GitHub.
- When someone leaves, remove their access on GitHub and run `hae team remove <login>`. They keep the copy they have.
