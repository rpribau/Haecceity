# Your first chat

You need `hae` [installed](install.md), a project folder, and a key from a model provider. A model that runs on your own computer needs no key.

## 1. Open Haecceity in a project

```sh
cd billing
hae
```

If you prefer the browser, use `hae serve --open` instead. [The desktop app](desktop-app.md) opens on a chat with no folder: click **Open a folder…** in its sidebar and choose the project. The steps are the same there.

For work that is in no project, start [a chat with no folder](no-folder.md).

Haecceity works on the folder you open it in. When that folder is inside a git repository, it works on the whole repository.

## 2. Choose who answers

The first time, the set-up opens:

```text
  Haecceity
  hek-SEE-i-tee: the quality of being this one, and no other

  hae learns this project: what is in it, what happened in it, and who did what. It
  already knows billing. To talk, it needs a model.

▌ 1  NVIDIA                        needs a key
  2  OpenAI                        needs a key
  3  Anthropic                     needs a key
  4  OpenRouter                    needs a key
  5  A local server                not looked for
  6  Claude plan · experimental    claude not found
```

<!-- figure: the set-up in the page, on the step "Choose how to talk to a model" -->

1. Choose a provider with its number and press Enter.
2. Paste the key. It is not shown; you see only how many characters it has.
3. Choose **check it**. Haecceity asks the provider for its list of models. It sends no prompt.
4. Choose a model from the list.

The key is saved in a file that only your account can read. [Where your key goes](keys.md) has the details. `hae setup` opens these steps again whenever you want.

## 3. Ask something

Type a question about the project and press Enter:

```text
what does this project do
```

The agent can read the project without asking you. Try something it can answer from the files before you ask for a change.

## 4. Ask for a change

```text
the csv export rounds the total to whole units, fix it
```

In a new chat, Haecceity asks before every edit and every command. An edit looks like this:

```text
    read     src/export.py

  ? edit     waits for you · +1 −1
    file     ┃ /home/ana/billing/src/export.py
    diff     ┃ @@ -3,7 +3,7 @@
             ┃
             ┃  def total(lines):
             ┃      amount = sum(line["price"] * line["qty"] for line in lines)
             ┃ -    return round(amount)
             ┃ +    return round(amount, 2)
    always   would allow edits to any file for this chat
  o apply once   a always edits   r don't apply   f don't, say why
```

Press Tab to move the keys to the question, then `o` to apply this edit once. In the page, click **Apply once**.

After a refusal with `f` you can type the reason. The agent reads it and tries something else.

## 5. Read the last line

When the turn ends, Haecceity says what it saw:

```text
  The total was rounded to whole units. It now keeps two decimals, and the tests pass.

  ✓ checked  python3 exited 0
```

The paragraph is the model's own account. The last line is not: Haecceity writes it from its record of what changed and what ran. Here a program ran after the change and ended without an error. [Check what a turn did](check-the-work.md) explains each of these lines.

If you do not like the result, type `/undo`. The turn leaves the chat and the file goes back.

## 6. Leave and come back

Press Ctrl+D to leave. The chat is already saved. To continue the most recent one:

```sh
hae --continue
```

Next, read about the [permission modes](permission-modes.md), so that you can choose how much it may do without asking.
