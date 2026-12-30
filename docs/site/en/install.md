# Install and uninstall

Run this line in your terminal:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh
```

It downloads the build for your computer, checks its SHA-256 sum against the one published with the release, and puts `hae` in `~/.local/bin`. It does not use `sudo` and does not edit your shell's files. It needs `curl` and `tar` in the system's folders: it takes no tool from your own folders, from snap or from Homebrew.

On macOS it also installs the desktop app, as `Haecceity` in the Applications folder of your home (`~/Applications`). On Linux it installs it too, as a [preview](desktop-app.md#on-linux-a-preview) (CI under X11 only, Wayland untested, not tried by a person), with an entry in your applications menu.

Then check it:

```sh
hae --version
```

## If the terminal says "command not found"

`~/.local/bin` is not on your `PATH`. The script prints the line to add to your shell's startup file (`~/.zshrc` on macOS, usually `~/.bashrc` on Linux):

```sh
export PATH="$HOME/.local/bin:$PATH"
```

Open a new terminal afterwards.

## Options

Put these before `sh`, at the end of the line:

| Option | What it does |
|---|---|
| `HAE_VERSION=0.3.1` | Installs that version instead of the latest one |
| `HAE_INSTALL_DIR=/opt/tools` | Puts `hae` in another folder |
| `HAE_NO_APP=1` | Leaves the desktop app out, and removes one that the script installed before |

For example:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | HAE_NO_APP=1 sh
```

## When the script stops

| It says | What to do |
|---|---|
| `… is a link, so nothing was installed: remove it and run the install line again` | You made `~/.local/bin/hae` a link yourself. Remove the link. The script never writes through one. |
| `this Linux uses musl; the release binaries need glibc 2.35 or newer` | Alpine and other musl systems have no build. [Build it from source](#build-it-from-source). |
| `checksum mismatch for …` | The download is damaged or is not the published file. Nothing was installed. Try again later. |
| `macOS marked … as downloaded and may refuse to open it` | The script prints an `xattr` command that removes the mark. Run it if you trust the release. |

The desktop app is not signed by Apple. That is why it comes with the install line and not as a download for your browser, which macOS would block.

## Build it from source

You need [rustup](https://rustup.rs) and a C compiler:

```sh
git clone https://github.com/rpribau/Haecceity && cd Haecceity
cargo install --path crates/hae --locked
```

This installs `hae` in `~/.cargo/bin`. It does not install the desktop app.

## Uninstall

Quit the desktop app, then run the script with `--uninstall`:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh -s -- --uninstall
```

It removes `hae` and the app. It keeps your settings, chats, knowledge maps and saved keys, and prints where they are and the command that deletes them:

```text
hae-install: your settings, sessions, knowledge stores and sign-in tokens were kept, in:
hae-install:   /home/ana/.config/hae
hae-install:   /home/ana/.local/share/hae
hae-install:   /home/ana/.local/state/hae
hae-install: to delete them too:  rm -rf "/home/ana/.config/hae" "/home/ana/.local/share/hae" "/home/ana/.local/state/hae"
```

Deleting `~/.local/share/hae` also deletes your saved keys and every chat.
