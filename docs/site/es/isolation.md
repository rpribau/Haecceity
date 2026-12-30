# Qué puede tocar el agente

Un comando que ejecuta el agente es un programa en tu computadora, iniciado con tu cuenta. El aislamiento son los límites que macOS o Linux le ponen a ese programa. Está encendido de fábrica. Compruébalo con `hae doctor`:

```text
ok    isolation   on: the commands the agent runs cannot read your stored keys or .env files, or change Haecceity's settings
```

Cubre todos los programas que Haecceity inicia para el agente: comandos, trabajos en segundo plano, hooks, servidores MCP y servidores de lenguaje. Actúa sobre el archivo mismo, así que no importa cómo escriba la ruta el comando.

## Cerrado

Un comando **no puede leer**:

- tus claves de proveedor guardadas, tus sesiones de GitHub, Gitea y servidores MCP, ni la clave de tu equipo
- tus chats ni los archivos del mapa de conocimiento
- el resto de las carpetas de datos y de estado de Haecceity (`~/.local/share/hae`, `~/.local/state/hae`): salidas guardadas de herramientas, memoria, registros, aprobaciones. Los archivos de una skill sí se pueden leer
- los archivos `.env` que no permitiste
- las carpetas de tus navegadores, con sus sesiones y su historial

Un comando **no puede cambiar**:

- los ajustes de Haecceity, sus datos ni el programa `hae`
- la app de escritorio
- tus ajustes globales de git
- `~/Library/LaunchAgents` en macOS

Un comando **tampoco puede** escribir en tus terminales abiertas ni leerlas, ni en tus sesiones de `tmux` y `screen`, ni conectarse a la página de `hae serve`.

## Abierto

Un comando **puede**:

- leer y cambiar todos tus demás archivos, dentro y fuera del proyecto, incluidos `~/.ssh` y `~/.zshrc`
- usar la red
- pedirle algo a un programa que corre fuera de los límites, como Docker

Lo mismo vale en [un chat sin carpeta](no-folder.md), con una diferencia: un comando que no nombra una carpeta corre en tu carpeta personal, así que un `rm -r *` descuidado la alcanza completa. La pregunta antes del comando muestra la carpeta.

El aislamiento protege los secretos de Haecceity y unos cuantos más. No es un sandbox. Si un comando se ejecuta o no, lo decide el [modo de permiso](permission-modes.md).

Las herramientas con las que el agente lee y edita archivos no son comandos. Preguntan antes de salir del proyecto, menos en yolo. Sin proyecto, preguntan por cada carpeta.

## Archivos .env

Un archivo `.env` solo le llega al modelo si tú lo permites. Vale para `.env`, `prod.env`, `.env.local` y parecidos, en cualquier carpeta. `.env.example` está abierto.

- Cuando un comando nombra el archivo, Haecceity te pregunta. Tu permiso vale para ese comando y ese archivo.
- Cuando un comando llega al archivo sin nombrarlo, el sistema se lo niega y el comando sigue:

```text
grep: ./.env: Operation not permitted
```

Un programa que carga `.env` por su cuenta tampoco lo recibe. Los scripts de Node con `dotenv` muchas veces no dicen nada y corren sin las variables. Pide al agente que nombre el archivo en el comando, o [permítelo con una regla](permission-rules.md#deja-que-el-agente-use-un-archivo-env).

Un archivo `.env` que alguna vez estuvo en un commit todavía se puede sacar de git. Cambia las claves que tenía.

## Lo que deja de funcionar

| Ves "Operation not permitted" en | Qué hacer |
|---|---|
| `git config --global …`, `git lfs install` | Ejecútalo tú, o configúralo en el proyecto con `git config` |
| `sudo`, `crontab`; en macOS `open`, `launchctl`, `brew services`, `diskutil` | Ejecútalo tú |
| `swift build` y otros comandos de paquetes de `swift` en macOS | Agrega `--disable-sandbox` |
| Chromium, Electron o Playwright iniciados por una prueba | Inícialos con `--no-sandbox` |
| Una herramienta que necesita la sesión de tu navegador | Ejecútala tú |

## Cuando está apagado

Haecceity lo dice al arrancar, y la terminal muestra `isolation off` en su última línea:

```text
isolation: off: <reason>. Commands the agent runs can read your stored keys and .env files and change Haecceity's settings; hae doctor says more.
```

Los motivos más comunes:

| Motivo | Significado |
|---|---|
| `Haecceity runs as root` | Es común en contenedores. Inícialo con un usuario normal. |
| `Linux … is too old, it needs 5.14` | Ubuntu 20.04, Debian 11 y RHEL 8 son demasiado viejos. |
| `turned off in your settings` | El ajuste de abajo. |
| `Haecceity already runs inside a sandbox` | Se inició dentro de otro sandbox. |

En Linux se probó con Ubuntu 22.04 y 24.04. Otros sistemas con kernel 5.14 o posterior tienen lo necesario, pero no se han probado.

## Apágalo

Por una vez:

```sh
HAE_ISOLATION=off hae
```

Para siempre, en tu archivo de ajustes:

```jsonc
{ "isolation": { "children": "off" } }
```

La página puede volver a encenderlo (**Settings › Isolation › Turn it on**), pero nunca apagarlo. Un proyecto no puede cambiarlo.

La razón para apagarlo es la velocidad en Linux, donde cada archivo que abre un programa tarda un poco más. En nuestra medición, una búsqueda en 20,000 archivos tardó 0.36 segundos en vez de 0.06; una compilación tardó casi lo mismo. En macOS cuesta unos 10 milisegundos por comando.

## Deja salir un programa

Un servidor MCP que tiene que iniciar sesión en tu navegador no puede hacerlo adentro. Nómbralo en tu archivo de ajustes:

```jsonc
{ "isolation": { "outside": ["mcp:github"] } }
```

Las formas son `mcp:<servidor>`, `lsp:<servidor>` y `hook:<nombre>`. Ese programa corre entonces con todos tus permisos. Haecceity solo lo acepta si está instalado donde tu cuenta no puede escribir, como `/usr/bin`. Un programa en `~/.local/bin` o en la carpeta de Homebrew arranca adentro de todos modos, y Haecceity dice por qué al iniciar. En la página, **Settings › Isolation** muestra lo que está afuera y **Move inside** regresa uno adentro; nunca saca ninguno.
