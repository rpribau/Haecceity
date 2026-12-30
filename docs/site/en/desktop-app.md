# The desktop app

The app is [the page](page.md) in a window of its own. It has no link and no port. It exists for macOS only.

The [install line](install.md) puts it in `~/Applications`. Open it from there, or from a project folder:

```sh
hae app
```

If that project already has a window, the window comes to the front.

<!-- figure: the app's window on a project, with the sidebar and one chat -->

## Open a project

The first time you open the app from its icon, it asks for a folder. Later it opens the last project. The **File** menu has **New Window**, **Open Folder…** and **Open Recent**. Each window is one project.

## Close and reload

If a turn is running or a terminal is open, closing the window asks first. Chats are always saved.

**View › Reload** starts the engine again. It also stops what was running, so it asks first. When the page says **The engine stopped. Your chats are saved up to the last step.**, click **Start again**.

## Update

When a new version is out, a line at the foot of the sidebar says so. **Update** installs it and opens the app again with the same folders. [Updating](updating.md#in-the-desktop-app) says what stops and what to do if it fails.

## Keys and programs from your shell

Opened from its icon, the app does not come from a terminal, so it asks your login shell once for its variables. That is how it finds your exported keys and programs such as `npx`. If that fails, a new chat says so. Quit the app and run `hae app` in a terminal.

## What it does not do

- It does not save files from the page. Export a team's board with `hae team export` in a terminal.
- It does not offer yolo mode.
- It is not signed by Apple. After an update macOS may ask again for access to Documents, Desktop or Downloads.
- If you move it out of `~/Applications`, neither **Update** nor the install line renews it, and uninstalling does not remove it.

On Linux, `hae app` tells you to use `hae serve --open`.
