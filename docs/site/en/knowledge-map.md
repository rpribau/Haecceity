# The knowledge map

Haecceity keeps a map of your project: its files, functions, documents, commits, and your past chats about them. The agent asks it where something is defined or what uses it, and gets a file and a line back.

You do not have to do anything. The first chat in a project builds the map in the background, and the next chat uses it. No model and no key are needed for it.

## Look at it

In the page, click **Knowledge** in a chat of the project. In the terminal, type `/knowledge`:

```text
    billing                                                                                project
    53 things from 5 files, 1 commit and 9 sessions; read just now

    holds 5
▌     Code                  1 package, 13 things                                                 ›
      Documents             1 document area, 3 things                                            ›
      Conversations         9 sessions                                                           ›
      History               1 commit                                                             ›
      Examples              0 fixtures
```

Move with the arrow keys. Enter or → opens a thing, ← goes back, and typing finds one by name.

<!-- figure: the map in the page, with a package open and the inspector beside it -->

## Ask it

```text
/knowledge open src/export.py
```

```text
file export.py (file:src/export.py)  src/export.py
  in module src (mod:src)  src
  -defines-> (2)
  · symbol export_csv (sym:src/export.py::export_csv)  src/export.py:9-13
  · symbol total (sym:src/export.py::total)  src/export.py:4-6
  <-imports- (1)
  · file test_export.py (file:tests/test_export.py)  tests/test_export.py
```

An arrow to the right says what this thing does to another. An arrow to the left says what others do to it: here, `test_export.py` imports `export.py`.

| You want | Command |
|---|---|
| Find a thing by its words | `/knowledge find invoice total` |
| How two things connect | `/knowledge path export_csv -> README.md` |
| Which chats changed a file or made a commit | `/knowledge made src/export.py` |
| What past chats did about it | `/knowledge recent src/export.py` |
| The lines of a function | `/knowledge show export_csv` |
| All your projects on this computer | `/knowledge me` |
| Counts, size and last build | `/knowledge status` |

From a shell, the same words work after `hae knowledge`: `hae knowledge open src/export.py`. The exceptions are `path`, `recent`, `reject` and `rebuild`, which are only in a chat.

`find` looks for words and for parts of names. It does not know synonyms and does not correct typing errors. For text inside files, use a normal search.

## Keep an idea

```text
/note the export keeps two decimals because of the tax form
```

A note is yours. It stays on the map beside the turn it came from, and it is never sent to a model as an instruction. `/note` lists the notes of the chat.

## What it reads

Haecceity reads functions, types and calls in Rust, TypeScript, JavaScript, Python, Go, Bash, Swift, C, C++, C#, Java, Kotlin, Ruby and PHP, and the headings and links of Markdown. For other files it keeps only the name. It respects `.gitignore` and reads the last 500 commits.

Calls between functions are matched by name, without a compiler. Some are missing and some are wrong.

A change made outside Haecceity appears when the next chat starts.

## The names a model adds

After a turn that did some work, Haecceity makes one more request to your model. It asks for the decisions, problems and topics of that turn, to put them on the map. The request takes about 2,500 tokens and carries your message and the answer, without the output of tools. `hae run` never makes it.

To turn it off, use **Settings › Knowledge and chats › Describe each turn on the map**. The rest of the map stays.

To remove a name that is wrong, select it in the page and click **Reject**.

## Forget a chat

```text
/knowledge forget ses_00006b342021e12dbf17
```

In the page, use **Forget this chat…** in the **…** menu of the chat.

Haecceity says what will be deleted, asks once, and then deletes the chat from this computer: the chat itself, its pictures, its trace, its notes on request, and its place on the map. It cannot delete what you published to a team, what your provider received, or your backups. It tells you so.

[A chat with no folder](no-folder.md) has no map, so it cannot be forgotten there. Move it to a project first.

## Where it is

One folder per project under `~/.local/share/hae/knowledge/`. It is never sent anywhere by itself. If you delete it, the next chat builds it again from your files, git and your chats. Only the names a model added are lost. The map belongs to the folder's path: if you move the folder, Haecceity [builds a new one](projects.md#when-a-folder-is-gone).

To leave folders out, use **Folders left out** in **Settings › Knowledge and chats**. To turn the map off, use **The map of this project** in the same place.
