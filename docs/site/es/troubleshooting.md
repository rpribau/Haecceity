# Cuando algo falla

Primero ejecuta esto, en la carpeta del proyecto:

```sh
hae doctor
```

```text
ok    config      valid: /home/ana/.config/hae/hae.jsonc
fail  api key     nvidia: absent (tried NVIDIA_API_KEY)
                  fix: save a key: web page, Settings › Providers and keys, or hae key set nvidia; other ways and other providers: https://github.com/rpribau/Haecceity/blob/main/docs/PROVIDERS.md
warn  models      not checked: no key
ok    data dir    /home/ana/.local/share/hae writable
ok    state dir   /home/ana/.local/state/hae writable
ok    git         git version 2.54.0
ok    isolation   on: the commands the agent runs cannot read your stored keys or .env files, or change Haecceity's settings
ok    web bundle  web UI bf52e187777a (alpha), wire 1
ok    update      not checked yet
7 ok, 1 warn, 1 fail
```

Cada línea que dice `warn` o `fail` trae un `fix`. Dentro de un chat, `/doctor` revisa el modelo y los servidores de ese chat.

## El modelo

| Mensaje | Qué hacer |
|---|---|
| `no API key found: set …` | [Guarda una clave](keys.md) para ese proveedor, o elige otro modelo. |
| `authentication failed (401)` | La clave está mal o fue revocada. Guárdala otra vez. |
| `authentication failed (403)` | La clave está bien, pero no puede usar este modelo. |
| `model … unavailable (404)` | El nombre está mal o el proveedor lo retiró. `hae models` muestra los que hay. |
| `rate limited` | Haecceity espera y lo intenta otra vez. Si pasa seguido, baja **Requests a minute** en **Settings › Providers and keys**. |
| `no response within … ms` | El proveedor tarda en empezar. Sube **Wait for the answer to start** en el mismo lugar. |
| `stream idle for … ms` | La respuesta se detuvo a la mitad. Envía el mensaje otra vez, o sube **Longest pause inside an answer**. |
| `context length exceeded` | Haecceity acorta el chat y sigue. Si se repite, empieza un chat nuevo. |
| `the provider redirected … does not follow` | La dirección de tus ajustes es vieja. Escribe la nueva si confías en ella. |
| `transport error` | No hay conexión. Revisa la red, y que tu [servidor local](local-models.md) esté corriendo. |

## El agente

| Qué ves | Por qué |
|---|---|
| Dice que algo se rechazó en `hae run` | No había nadie que respondiera. En [Scripts](scripts.md#cuando-algo-preguntaría) está qué permitir. |
| `Operation not permitted` | El [aislamiento](isolation.md#lo-que-deja-de-funcionar) cerró ese archivo o programa. |
| Un programa no encuentra sus variables | El [aislamiento](isolation.md#archivos-env) oculta los archivos `.env` que no permitiste. |
| Se detiene y pregunta después de que la misma llamada falló varias veces | Se está repitiendo. Dile qué hacer en su lugar, o cambia de modelo. |
| Dice `this chat has no folder` | Ese comando necesita un proyecto. [Mueve el chat](no-folder.md#muévelo-a-un-proyecto), o empieza uno en un proyecto. |
| No conoce el proyecto | El chat no tiene carpeta: debajo del cuadro de mensaje ves `~`. Empieza un chat nuevo en el proyecto. |
| Responde sin hacer el trabajo | Algunos modelos usan mal las herramientas. Prueba con otro. |
| No se ejecuta un servidor o un hook del proyecto | [Espera tu aprobación](project-code.md). Escribe `/trust`. |

## La página y la app

| Qué ves | Qué hacer |
|---|---|
| **That pairing link was already used or has expired** | Presiona `p` y Enter en la terminal, y abre el enlace nuevo. |
| **This browser's pairing ended** | `hae serve` se reinició. Abre el enlace que imprimió. |
| `cannot listen on 127.0.0.1:…: Address already in use` | Otro programa tiene ese puerto. Quita `--port`. |
| **Reconnecting to** `hae serve` | Se detuvo. Inícialo otra vez y abre el enlace nuevo. |
| `open http://127.0.0.1:…` | Escribiste `localhost`. Usa la dirección que indica. |
| **Not updated** o **Could not check for a new version** | En [Actualizar](updating.md#cuando-no-funciona) está cada mensaje. |
| **folder not found** junto a un proyecto | Su carpeta se movió o cambió de nombre. Haz clic en **Find the folder…** y [di dónde está](projects.md#cuando-una-carpeta-ya-no-está). |
| **That is your home folder. Chats with no folder already work from it.** | Tu carpeta personal no puede ser un proyecto. Elige una carpeta dentro de ella, o usa [un chat sin carpeta](no-folder.md). |
| **Haecceity does not open this folder: it holds keys.** | Elige otra carpeta. No pongas tu proyecto en carpetas como `~/.config`. |
| **Four projects are working, and that is the most at once.** | Espera a que uno termine, o detén uno. |
| La página solo muestra un proyecto | `hae serve` corre con un `--port` [fuera de sus dieciséis](projects.md#donde-solo-se-ve-un-proyecto). Quita `--port`. |
| **Haecceity was updated. Start it again to open** … | Cierra la app, o detén `hae serve`, y vuelve a iniciar. |
| La app no encuentra `npx` o tu clave | Ciérrala y ejecuta `hae app` desde una terminal. |

## La terminal

| Qué ves | Qué hacer |
|---|---|
| `command not found: hae` | [Agrega la carpeta a tu PATH](install.md#si-la-terminal-dice-command-not-found). |
| Shift+Enter envía el mensaje | Tu terminal no lo distingue. Usa Ctrl+J. |
| Los recuadros y las líneas se ven rotos | Pon `"tui": { "ascii": true }`. |
| No puedes seleccionar texto | Pon `"tui": { "mouse": false }`, o mantén presionada la tecla que usa tu terminal para eso, casi siempre Shift u Option. |
| `--yolo needs a git repository` | Yolo solo arranca donde git puede deshacer los cambios. |

## Reporta un problema

Abre un issue en [GitHub](https://github.com/rpribau/Haecceity/issues) con la salida de `hae --version` y `hae doctor`, y lo que hiciste. Ninguno de los dos imprime una clave. Los dos pueden mostrar rutas con tu nombre de usuario. Hay un log en `~/.local/state/hae/log/`; léelo antes de adjuntarlo.

Si encontraste la forma de saltarte una protección, no abras un issue. Usa **Report a vulnerability** en la pestaña **Security** del repositorio.
