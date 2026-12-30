# La página

En la carpeta de un proyecto, ejecuta:

```sh
hae serve --open
```

Tu navegador se abre en un chat nuevo de ese proyecto. La terminal muestra esto y queda ocupada mientras usas la página:

```text
Haecceity 0.3.2 · web UI (alpha) · project billing
Serving on http://127.0.0.1:29760 (this machine only)
Open this link once to pair your browser (valid 5 minutes):
  http://127.0.0.1:29760/#pair=…
Press p then Enter for a new link. Ctrl+C stops the server and saves every session.
```

Para terminar, presiona Ctrl+C en esa terminal. Los chats de todos los proyectos quedan guardados.

Si lo ejecutas en tu carpeta personal, la página se abre en [un chat sin carpeta](no-folder.md).

## El enlace

El enlace deja entrar a un navegador. Sirve una vez, durante cinco minutos. Después, ese navegador sigue conectado mientras `hae serve` esté corriendo, aunque recargues la página.

Si la página dice **That pairing link was already used or has expired**, presiona `p` y Enter en la terminal y abre el enlace nuevo. También necesitas el enlace nuevo cada vez que reinicias `hae serve`.

Si la terminal dice `paired a browser` y no fuiste tú, detén el servidor.

## Qué hay en la página

<!-- figure: la página con un turno terminado: la barra lateral a la izquierda, el chat, la línea del resultado, y el cuadro de mensaje con el modo y el modelo debajo -->

- **La barra lateral**: **Go to anything**, tus [proyectos](projects.md) con sus chats, los chats sin carpeta (**No folder**) y los lugares: **Knowledge**, **Team**, **Settings**, y **Review** cuando algo te espera.
- **El chat**: tu mensaje, debajo el trabajo, y una línea que dice [qué se observó](check-the-work.md).
- **El cuadro de mensaje**: con **+** para [adjuntar](attach.md), y debajo la carpeta en la que trabaja el chat, el modo, el agente, qué tan lleno está el contexto y el modelo.

Una pregunta de Haecceity se abre dentro del chat, en la línea que espera. Lo que estás escribiendo nunca se mueve hacia ella.

## Teclas

| Tecla | Qué hace |
|---|---|
| Enter | Envía. Mientras el agente trabaja, pone el mensaje en la cola. |
| Shift+Enter | Línea nueva |
| ⌘Enter (Ctrl+Enter) | [Steer](steer-and-queue.md): el agente sigue el mensaje ahora |
| Esc | Detiene el turno, o sale de un lugar |
| Shift+Tab | Siguiente [modo](permission-modes.md), con el cuadro vacío |
| `/` | Comandos |
| `@` | Archivos y subagentes |
| ⌘K (Ctrl+K) | Ir a lo que sea: un chat, un proyecto, un archivo del mapa, un ajuste, un comando |
| Ctrl+\` | Abre o cierra [la terminal](terminals.md) |
| F6 | Siguiente parte de la página |

La página usa el tema claro u oscuro de tu sistema. En ⌘K hay comandos para cambiarlo en este navegador.

## Varios chats y ventanas

Cada pestaña puede mostrar un chat distinto, y dos pestañas pueden mostrar el mismo. Puede haber hasta cuatro chats activos a la vez en cada proyecto; `--max-sessions` cambia ese número. Hasta cuatro proyectos pueden [trabajar al mismo tiempo](projects.md#varios-proyectos-a-la-vez). Un chat del que sales sigue corriendo y se guarda.

Si se cae la conexión, la página dice **Reconnecting to** `hae serve` y se pone al día sola. Tu borrador se conserva.

## En otra computadora

La página solo escucha en tu propia computadora. Para usar una remota, inícialo allá con un puerto fijo:

```sh
hae serve --port 29765
```

Desde tu computadora, redirige el puerto y abre el enlace que imprimió la terminal remota:

```sh
ssh -L 29765:127.0.0.1:29765 you@host
```

Sin `--port`, Haecceity toma el primer puerto libre entre 29760 y 29775. Los comandos del agente no se pueden conectar a esos dieciséis. Con otro puerto sí pueden. Ahí la página no tiene terminales y solo muestra el proyecto en el que la iniciaste. El servidor te avisa al arrancar.

Quien tenga tu navegador emparejado y llegue al puerto puede usar Haecceity como si fueras tú: los chats de todos tus proyectos, los nombres de tus carpetas y las terminales. No pongas el puerto detrás de un proxy público. Para que la página no recorra tus carpetas, desactiva **Folders in the page** en **Settings › Isolation**.
