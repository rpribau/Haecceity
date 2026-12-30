# Write while the agent works

You can type at any time. What happens depends on the key.

| You want | Terminal | Page |
|---|---|---|
| Send this after the turn | Enter | Enter, or **Queue** |
| Change what it is doing now | Ctrl+S | ⌘Enter (Ctrl+Enter), or **Steer** |
| Stop it | Esc | Esc, or **Stop** |

If your terminal keeps Ctrl+S for itself, type `/steer` and the text.

## Queue

A message in the queue starts when the turn ends:

```text
  … run      sleep 6 && echo done                                                               3s
    next     then write the notes                                                           queued
```

`/queue` lists what waits. In the page, each waiting message has a pencil to edit it and a cross to remove it. What is attached to a waiting message cannot be changed.

## Steer

Steering stops the call that is running and gives the agent your message inside the same turn:

```text
  run the slow tests                                                                             1
    run      sleep 6 && echo done                                              stopped by you · 4s
    steered  only look at src/export.py

  Understood. I only look at src/export.py now.
```

What was already finished stays. A command that was stopped may have done part of its work, and the agent is told to check.

Steer when it goes the wrong way. Queue when the next thing can wait.

## Stop

Esc ends the turn. The chat and the files stay as they are at that moment. Haecceity also stops every command and subagent the turn had started. Write a new message to go on, or [go back](go-back.md).

To stop only a command that was left in the background, such as a server, use `/tasks`:

```text
  /tasks
    note     background commands (left running by bash):
               1  npm run dev > /dev/null 2>&1 &      started 0:03 ago
             stop a background command with /tasks stop <n>
```
