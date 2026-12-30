# Projects in the sidebar

A project is a folder you opened. [The desktop app](desktop-app.md) and [the page](page.md) keep one list of them at the left, each with its chats below. Chats that belong to no project stand apart, under [**No folder**](no-folder.md).

<!-- figure: the sidebar with three projects, one folded, and No folder at the end -->

## Open a folder

- **In the app**, click the folder icon at the top of the sidebar, or use **File › Open Folder…** (⌘O). The system's own window for choosing a folder opens.
- **In a browser**, click the same icon. The page shows [its own list of folders](#choose-a-folder-in-a-browser).
- **From a terminal**, run `hae app` or `hae serve` in the folder.

The folder goes to the top of the list, and a new chat opens in it. When the folder is inside a git repository, the project is the whole repository.

Opening a folder does not approve what is in it. [Code the project brings](project-code.md) waits for you as always.

Some folders cannot be a project: your home folder and the ones above it, folders with your keys such as `~/.ssh` and those that hold one (also the folders your shell reads at start, and those of messengers and wallets), your browsers' folders and Haecceity's own.

## Choose a folder in a browser

The list starts at the home folder of the computer where `hae serve` runs, and its first line says which computer that is. Folders that already have chats come first.

- Type some letters to narrow the list. ↑ and ↓ move, Enter goes in, Backspace goes one folder up.
- Click **Open this folder** when you are in the one you want.

It shows the names of folders and nothing else: no files, no hidden folders, no folders of keys. No model sees the list. The terminal of `hae serve` prints each folder that a page opens:

```text
opened ~/code/new-thing as a project, from the page
```

On macOS the system may ask once before Haecceity looks into Desktop, Documents or Downloads.

If you see only folders that have chats, **Folders in the page** or **Terminals in the page** is off in **Settings › Isolation**. To add a folder then, run `hae` in it once and send a message.

## Use the list

| You want | Do this |
|---|---|
| A new chat in a project | The plus beside its name |
| Hide a project's chats | Click its name. A chat in it that waits for you or runs still shows. |
| See older chats | **195 more** under the chats, or **Find a chat…** in the project's **…** menu |
| Another order | **Move up** and **Move down** in the **…** menu |
| Take a project off | **Take off the list** in the **…** menu. Its folder and chats stay, and **Undo** brings it back. |
| Go anywhere | ⌘K (Ctrl+K) finds chats and projects by name |

A dot beside a chat says that it waits for you, runs or failed. In the app, a mark shows a chat that is open in your other window; a click on it brings that window to the front.

## Several projects at once

A chat goes on working while you look at another project. At most four projects work at once, besides the chats with no folder. For a fifth the page says:

```text
Four projects are working, and that is the most at once. Wait for one, or stop one.
```

A project where nothing runs rests after a minute. It wakes when you open one of its chats.

**Knowledge**, **Team** and **Settings** show the project of the open chat. The name is in their title, for example **Settings · billing**.

If the agent of one project stops by a fault, the others go on. **Start again** starts that one.

## When a folder is gone

If you moved or renamed a project's folder, the sidebar says **folder not found**. You can still read its chats, but not go on with them.

Click **Find the folder…** and choose where it is now. Its chats go with it. Haecceity reads the folder again for the map, and asks again about the code you had approved there.

## Where only one project is shown

With `hae serve --port` and a number outside 29760 to 29775, the page usually serves the one project it was started in. The agent's commands can reach such a port, so the page gives no access to your other projects there. [The page](page.md#on-another-computer) has more about ports.
