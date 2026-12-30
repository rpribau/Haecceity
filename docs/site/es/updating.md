# Actualizar

Ejecuta esto en tu terminal:

```sh
hae update
```

```text
Updating hae 0.3.2 to 0.3.3.
hae-install: downloading Haecceity 0.3.3 for x86_64-unknown-linux-gnu
hae-install: checksum ok
hae-install: installed /home/ana/.local/bin/hae
…
Updated to 0.3.3. Quit hae in your other terminals, and hae serve, and start them again. If the desktop app is open, quit it and open it again.
```

Tus ajustes, claves y chats quedan como están. Un `hae` que esté abierto sigue con la versión anterior hasta que lo cierres.

Las versiones anteriores a la 0.3.2 no tienen este comando. Usa [la línea de instalación](#con-la-línea-de-instalación).

## En la app de escritorio

Haz clic en **Update**, en la línea que aparece al pie de la barra lateral o en **Settings › About**. Haecceity pregunta una vez y te dice qué se detiene: los turnos en curso. El mensaje que estés escribiendo no se conserva.

Después de **Update and open again**, descarga y comprueba la versión nueva, se cierra y se abre otra vez en el proyecto donde estabas. Tus chats se conservan. Abre desde la barra lateral el que tenías a la vista. Mientras diga **Updating to 0.3.3…**, no cierres ni recargues esa ventana: eso detiene la actualización.

En un navegador no hay botón **Update**. La página te muestra `hae update` para que lo copies, porque una página solo demuestra que se emparejó un navegador, no que seas tú quien lo pide. Quien inició `hae serve` tiene una terminal.

## Cómo te enteras

Cuando hay una versión nueva, Haecceity te lo dice la próxima vez que lo inicias:

```text
Haecceity 0.3.3 is out (you have 0.3.2). To update: hae update
```

| Dónde | Qué ves |
|---|---|
| La terminal y `hae serve` | Esa línea, cada vez que inicias, hasta que actualices |
| La página y la app | **0.3.3 is out** al pie de la barra lateral, con **What changed**, que abre esa versión en GitHub |
| **Settings › About** | La versión que tienes y la nueva |
| `hae --version` | Una línea más al final |
| `hae doctor` | La fila `update` |

Para saberlo, le pregunta a GitHub como máximo [una vez al día](privacy.md#la-pregunta-sobre-versiones-nuevas), cuando lo inicias. Lo que averigua aparece la siguiente vez que lo inicias, o cuando recargas la página. La primera vez que inicias Haecceity, te avisa de esto y no pregunta. `hae run` y `hae acp` nunca preguntan ni lo mencionan.

Solo te enteras de las versiones estables, no de las preliminares.

Para preguntar ahora, sin cambiar nada:

```sh
hae update --check
```

## Qué hace, paso a paso

1. Se asegura de que nadie haya reemplazado `hae` mientras estaba abierto.
2. Le pregunta a GitHub cuál es la versión estable más reciente. Si es la tuya, te lo dice y termina.
3. Descarga de GitHub el instalador de esa versión y lo ejecuta. Es el mismo script de la línea de instalación.
4. El script descarga la versión para tu computadora y compara su suma SHA-256 con la que se publicó.
5. Reemplaza `hae` en la carpeta donde está el tuyo, y la app de escritorio si la tienes.
6. Inicia una vez el `hae` nuevo para ver que responde con su versión.

La suma detecta una descarga dañada. Se publica en el mismo lugar que el programa, así que confías en GitHub y en la cuenta del proyecto, igual que con la línea de instalación.

## Lo que nunca hace

- **Nunca se actualiza por su cuenta.** Tú escribes el comando o haces clic en el botón. `hae update` se niega cuando lo inicia un comando del agente.
- **Nunca instala una versión anterior.**
- **Nunca reemplaza un `hae` que compilaste desde el código**, con `cargo install` o de otra forma. Ahí tampoco pregunta por versiones nuevas. Compila la nueva igual que compilaste la que tienes.
- **Nunca agrega la app de escritorio si no la tienes.** Eso vale también para Linux: 0.3.2 es la primera versión con app ahí ([preliminar](desktop-app.md#en-linux-versión-preliminar)); si tu `hae` no la tiene, ejecuta una vez la línea de instalación.

## Apaga la revisión

En **Settings › About**, apaga **Tell me when a new version is out**. En el [archivo de ajustes](settings.md#el-archivo) es así:

```jsonc
{ "update": { "check": false } }
```

O define una variable, con cualquier valor que no esté vacío:

```sh
export HAE_NO_UPDATE_CHECK=1
```

También está apagada donde existe la variable `CI`. Un proyecto no puede cambiarla. `hae doctor` te dice qué la apagó:

```text
ok    update      off (update.check)
```

`hae update` sigue funcionando, porque entonces eres tú quien pregunta.

## Cuando no funciona

| Dice | Qué hacer |
|---|---|
| `Could not check for a new version: no answer from GitHub.` | Revisa tu conexión e inténtalo otra vez. |
| `Could not check for a new version: too many requests from this network, try later.` | Espera, o usa la línea de instalación. |
| `Could not check for a new version: GitHub answered something unexpected.` | Inténtalo más tarde. Si sigue igual, usa la línea de instalación. |
| `Another hae is checking or updating now. Try again in a moment.` | Deja que el otro termine. El bloqueo que deja un programa que murió se toma de inmediato; si sigue sin que haya otro en marcha, espera quince minutos. |
| `hae was already updated. Quit this one and start it again.` | Haz eso: ciérralo y ábrelo otra vez. La versión nueva ya está en su lugar. |
| `Not updated: hae is still 0.3.2.` | Las líneas de arriba dicen por qué. Corrígelo y ejecuta `hae update` otra vez. |
| **Haecceity was updated.** | La app y `hae` son de dos versiones. Ejecuta `hae update` en una terminal, luego cierra la app y ábrela otra vez. Si no se resuelve, ejecuta la línea de instalación. |
| `The desktop app beside hae is 0.3.2, hae is 0.3.3` | Una actualización se quedó a la mitad. Ejecuta `hae update`: la termina. |

Si una actualización se queda a la mitad, todavía tienes un `hae` que funciona, el anterior o el nuevo: el archivo se reemplaza en un solo paso. Ejecuta `hae update` otra vez. Si solo la app de escritorio se quedó en la versión anterior, `hae update` y `hae doctor` lo dicen, y `hae update` la termina.

Detrás del proxy de una empresa que abre las conexiones cifradas, es posible que `hae update` no logre conectarse. La línea de instalación usa tu propia configuración de certificados.

## Con la línea de instalación

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | sh
```

Reemplaza `hae` por la versión estable más reciente y conserva tus ajustes, claves y chats. Antes, cierra la app de escritorio y todos los `hae`; después, ábrelos otra vez.

Para regresar a una versión anterior, nómbrala:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://raw.githubusercontent.com/rpribau/Haecceity/main/install.sh | HAE_VERSION=0.3.1 sh
```

Es posible que una versión anterior no abra los chats que escribió una más nueva. Un chat en el que [volviste atrás](go-back.md) necesita la 0.3.2 o una más nueva.

Lo que cambió en cada versión está en [GitHub](https://github.com/rpribau/Haecceity/releases). `hae --version` y **Settings › About** te dicen cuál tienes.
