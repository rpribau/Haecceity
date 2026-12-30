# Instalar y desinstalar

Ejecuta esta línea en tu terminal:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh
```

Descarga la versión para tu computadora, compara su suma SHA-256 con la que se publicó y pone `hae` en `~/.local/bin`. No usa `sudo` ni modifica los archivos de tu shell. Necesita `curl` y `tar` en las carpetas del sistema: no toma herramientas de tus carpetas, de snap ni de Homebrew.

En macOS también instala la app de escritorio, con el nombre `Haecceity`, en la carpeta de aplicaciones de tu usuario (`~/Applications`). En Linux también la instala, como [versión preliminar](desktop-app.md#en-linux-versión-preliminar) (probada en CI solo bajo X11, Wayland sin probar, no la ha usado ninguna persona), con una entrada en tu menú de aplicaciones.

Después compruébalo:

```sh
hae --version
```

## Si la terminal dice "command not found"

`~/.local/bin` no está en tu `PATH`. El script imprime la línea que debes agregar al archivo de inicio de tu shell (`~/.zshrc` en macOS, casi siempre `~/.bashrc` en Linux):

```sh
export PATH="$HOME/.local/bin:$PATH"
```

Luego abre otra terminal.

## Opciones

Se escriben antes de `sh`, al final de la línea:

| Opción | Qué hace |
|---|---|
| `HAE_VERSION=0.3.1` | Instala esa versión y no la más reciente |
| `HAE_INSTALL_DIR=/opt/tools` | Pone `hae` en otra carpeta |
| `HAE_NO_APP=1` | No instala la app de escritorio, y quita la que el script haya instalado antes |

Por ejemplo:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | HAE_NO_APP=1 sh
```

## Cuando el script se detiene

| Dice | Qué hacer |
|---|---|
| `… is a link, so nothing was installed: remove it and run the install line again` | Tú convertiste `~/.local/bin/hae` en un enlace. Bórralo. El script nunca escribe a través de un enlace. |
| `this Linux uses musl; the release binaries need glibc 2.35 or newer` | Para Alpine y otros sistemas con musl no hay versión lista. [Compílalo desde el código](#compílalo-desde-el-código). |
| `checksum mismatch for …` | La descarga está dañada o no es el archivo publicado. No se instaló nada. Inténtalo más tarde. |
| `macOS marked … as downloaded and may refuse to open it` | El script imprime un comando `xattr` que quita esa marca. Ejecútalo si confías en la versión publicada. |

Apple no firmó la app de escritorio. Por eso llega con la línea de instalación y no como una descarga del navegador, que macOS bloquearía.

## Compílalo desde el código

Necesitas [rustup](https://rustup.rs) y un compilador de C:

```sh
git clone https://github.com/rpribau/Haecceity && cd Haecceity
cargo install --path crates/hae --locked
```

Así `hae` queda en `~/.cargo/bin`. La app de escritorio no se instala.

## Desinstalar

Cierra la app de escritorio y ejecuta el script con `--uninstall`:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh -s -- --uninstall
```

Borra `hae` y la app. Conserva tus ajustes, tus chats, los mapas y las claves guardadas, y te dice dónde están y con qué comando borrarlos:

```text
hae-install: your settings, sessions, knowledge stores and sign-in tokens were kept, in:
hae-install:   /home/ana/.config/hae
hae-install:   /home/ana/.local/share/hae
hae-install:   /home/ana/.local/state/hae
hae-install: to delete them too:  rm -rf "/home/ana/.config/hae" "/home/ana/.local/share/hae" "/home/ana/.local/state/hae"
```

Si borras `~/.local/share/hae`, también se van tus claves guardadas y todos los chats.
