# Un chat sin carpeta

Úsalo para lo que no es de ningún proyecto: ordenar tus descargas, leer un contrato, hacer una pregunta. La app de escritorio se abre en un chat así. En [la página](page.md), haz clic en el signo más que está arriba de la barra lateral, **New chat**.

El chat trabaja desde tu carpeta personal. Debajo del cuadro de mensaje ves `~`, y en la barra lateral el chat está en **No folder**.

<!-- figure: el chat vacío sin carpeta: el signo ~, las dos frases, y Manual debajo del cuadro de mensaje -->

## Qué pregunta

Al principio, el agente no tiene abierto nada de tu carpeta personal. Va preguntando:

| Qué quiere | Qué ves | ¿Se puede permitir para todo el chat? |
|---|---|---|
| Mirar en una carpeta | **Look into this folder?** | Sí. Vale para la carpeta y todo lo que contiene. |
| Ver qué hay en tu carpeta personal | **List your home folder?** Recibe solo los nombres, no lo que hay dentro de las carpetas. | No, pregunta cada vez |
| Mirar donde hay claves, como `~/.ssh` o `~/.config` | **Look into the folder of your keys?** o **Look into this folder?**, con el motivo | No, pregunta cada vez |
| Cambiar un archivo | Primero la carpeta, luego el cambio con sus líneas | No. Te muestra cada cambio y te pregunta. |
| Usar una herramienta de uno de tus servidores | La herramienta y lo que envía | No, pregunta cada vez |
| Ejecutar un comando | **Run this command?** con el comando y la carpeta en la que corre | Algunos comandos, como `ls` o `mkdir`. En una carpeta nueva vuelve a preguntar. |

El agente no puede buscar en toda tu carpeta personal. Tiene que nombrar una carpeta, y te pregunta por esa.

Lo que permitiste para el chat termina cuando el chat se cierra. Un chat que ninguna página muestra se cierra a los diez minutos sin trabajo. Cuando lo abres otra vez, vuelve a preguntar.

## Qué puede hacer un comando permitido

Un comando que permites puede leer y cambiar archivos en cualquier parte de tu carpeta personal, no solo en la carpeta en la que corre. Corre en tu carpeta personal, salvo que nombre otra. La pregunta muestra el comando y la carpeta: lee las dos cosas. `rm -r *` en `~` borra tus archivos, no los de un proyecto.

[El aislamiento](isolation.md) lo aparta de tus claves guardadas, tus chats, tus archivos `.env` y las carpetas de tus navegadores, igual que en un proyecto. De `~/.ssh` no lo aparta.

## Lo que no tiene

- **Accept edits y Auto.** Solo están los [modos](permission-modes.md) **Manual** y **Plan**. Si en tus ajustes los chats empiezan en otro modo, este empieza en Manual y te lo dice.
- **Una copia de los archivos que cambia.** [Volver atrás](go-back.md) quita los mensajes y no restaura ningún archivo. La pregunta lo dice debajo de cada cambio.
- **El mapa de conocimiento, la memoria del proyecto y el equipo.** **Knowledge** y **Team** están desactivados en la barra lateral.
- **Instrucciones de tu carpeta personal.** No se lee un `AGENTS.md`, un `hae.jsonc` ni un `.mcp.json` que esté en `~`. Sí están tus propios ajustes, servidores, comandos y skills, y también `~/.config/hae/AGENTS.md`.
- **Los comandos sobre un repositorio.** `/init`, `/diff`, `/review` y `/security-review` responden `this chat has no folder`.
- **Tus reglas con una ruta relativa.** Una [regla](permission-rules.md) como `"edit": { "src/*": "allow" }` se cuenta desde un proyecto, así que aquí no se aplica.
- **Forget this chat.** Mueve antes el chat a un proyecto y olvídalo ahí.

## Muévelo a un proyecto

1. En la barra lateral, abre el menú **…** del chat y elige **Move to a project…**. Está desactivado mientras el chat trabaja o te espera.
2. Elige el proyecto, u **Open a folder…** para uno nuevo.
3. Haz clic en **Move**.

A partir de tu siguiente mensaje, el agente trabaja en esa carpeta, con las reglas de ese proyecto. Lo que permitiste en el chat se pregunta otra vez. Los archivos que creó se quedan donde están.

Un chat se mueve una sola vez. No puede regresar ni pasar a otro proyecto.

## En la terminal

Iniciar `hae` en tu carpeta personal es otra cosa. Ahí tu carpeta personal es el proyecto: el agente lee todo lo que contiene sin preguntar, incluida `~/.ssh`. Inicia `hae` en la carpeta de un proyecto, o usa la página o la app para un chat sin carpeta.
