# Attach files, folders and pictures

Write `@` and a path in your message:

```text
why does @src/export.py round the total?
```

The file goes with the message. A line under your message says what was sent:

```text
  what does this do
    file     src/export.py                                                                   321 B
    folder   docs                                                                      a list only
```

You do not have to attach files of the project. The agent can find and read them. Attaching saves it the search.

## Other ways

| Where | How |
|---|---|
| The page | **+** beside the message box, or drop a file on the chat, or paste a picture |
| The terminal | `/attach src/export.py`. `/attach clear` removes everything; `/attach drop 1` removes the first. |

What you attach this way waits above the message until you send it.

## What you can attach

| What | What the model gets |
|---|---|
| A text file | Its first 2,000 lines or 50 KB. A longer file is cut, and the message says so. |
| A folder | A summary: what is in it, its packages, its most connected files, its last changes. A folder outside the project is a list of names, and Haecceity asks first. |
| A picture | PNG, JPEG, GIF or WebP, up to 3.75 MB. In the page, a larger one from your computer is made smaller. |
| A web address | The text of the page, read when you send |
| `@server:` | What a connected [MCP server](mcp.md) offers |

One message carries up to ten things. PDF, office files, sound and video cannot be attached.

If something cannot go, the message is sent without it and says why.

## Pictures

The model must be one that reads pictures. If it is not, the page warns you before you send and offers **Change model**; the model gets only the name of the file. [Choose a model](models.md#pictures) says how to correct Haecceity about a model it does not know.

A photo keeps its own data, such as the place and time it was taken. Remove it first if you do not want to send it.

Sending pictures was not tried with a real service. If a provider refuses the message because of a picture, set `images` to `false` for that model or change the model, and go on.

## Secrets

Haecceity refuses a file from your computer whose name looks like a secret, and hides text that looks like a key. This works by shape and can miss one. Look at what you attach.
