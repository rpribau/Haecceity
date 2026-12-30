# The desktop app

The app is [the page](page.md) in a window of its own. It has no link and no port. It exists for macOS, and as a [preview on Linux](#on-linux-a-preview).

The [install line](install.md) puts it in `~/Applications`. Open it from there and write: it starts with a new chat and asks for no folder. To open it on a project, run this in the project's folder:

```sh
hae app
```

If the app is already open, its window comes to the front with a new chat in that project.

<!-- figure: the app's window with two projects in the sidebar and a new chat with no folder -->

## Open a project

Opened from its icon, the app shows a new [chat with no folder](no-folder.md). That chat works from your home folder and asks before it opens a folder, changes a file or runs a command.

To work on a project, use **File › Open Folder…** (⌘O) or the folder icon at the top of the sidebar, and choose its folder. The project stays in the sidebar with its chats below it. **Open Recent** has the last ten. [Projects in the sidebar](projects.md) explains the list.

One window holds all your projects. **New Window** (⌘N) is a second view of the same projects, with a new chat of its own.

## Close and reload

If a turn is running or a terminal is open, closing the last window asks first and names the projects. Closing another window stops nothing. Chats are always saved.

**View › Reload** loads the page again. What is running goes on. When the page says **The engine stopped. Your chats are saved up to the last step.**, click **Start again**. It starts the agent of that project; the others were not touched.

## Update

When a new version is out, a line at the foot of the sidebar says so. **Update** installs it and opens the app again on the project you were in. [Updating](updating.md#in-the-desktop-app) says what stops and what to do if it fails.

## Keys and programs from your shell

Opened from its icon, the app does not come from a terminal, so it asks your login shell once for its variables. That is how it finds your exported keys and programs such as `npx`. If that fails, a new chat says so. Quit the app and run `hae app` in a terminal.

## What it does not do

- It does not save files from the page. Export a team's board with `hae team export` in a terminal.
- It does not offer yolo mode.
- It does not open your home folder as a project. A chat with no folder works from it.
- It is not signed by Apple. After an update macOS may ask again for access to Documents, Desktop or Downloads.
- If you move it out of `~/Applications`, neither **Update** nor the install line renews it, and uninstalling does not remove it.

## On Linux: a preview

The app is built and smoke-tested on CI under X11 only. Wayland is untested, and no person has tried it yet. It may not work on your computer; `hae serve --open` does the same work in a browser.

The install line puts it in your applications menu as `Haecceity`. It needs WebKitGTK 4.1:

```sh
sudo apt install libwebkit2gtk-4.1-0   # Ubuntu and Debian
```

The menu bar is at the top of each window, and the shortcuts use Ctrl instead of ⌘.
