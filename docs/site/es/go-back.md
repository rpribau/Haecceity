# Volver atrás en un chat

Para deshacer el último turno, escribe:

```text
/undo
```

El turno sale del chat, los archivos que editó el agente vuelven a como estaban y tu mensaje regresa al cuadro para que lo cambies:

```text
  Took back turn 1. 1 file put back.
    commands 1 ran, and what it did stays.
  ctrl+z or /redo brings it back until you send a message.
```

## Volver más atrás

Escribe `/rewind`, o presiona Esc dos veces en la terminal. Elige un mensaje. Haecceity te muestra qué va a cambiar antes de hacer nada:

```text
  Go back to before turn 2: "fix the rounding of the total"

  1 turn leaves this chat.
    put back src/export.py

  Going back does not undo
    commands 1 ran. What it did stays.

▌ go back: the chat and the files
  enter goes back · ←→ chat only, files only · esc the list
```

Con ← y → puedes volver atrás en el chat y conservar los archivos, o restaurar los archivos y conservar el chat.

En la página, cada mensaje tuyo tiene **Edit** y **Go back**.

## Los cuatro comandos

| Comando | Qué hace |
|---|---|
| `/undo` | Deshace el último turno y sus ediciones |
| `/rewind` | Vuelve a antes del mensaje que elijas |
| `/redo` | Recupera lo que deshiciste, hasta que envías un mensaje |
| `/retry` | Cambia la última respuesta por una nueva. En la página, **Try again**. |

Cuando envías el siguiente mensaje, los turnos que quitaste se pierden. `/retry` reemplaza la respuesta en el momento. Si quieres conservar las dos, [haz un branch](past-chats.md#branch) antes.

## Qué archivos vuelven

Solo los que el agente cambió con sus herramientas de edición. Haecceity copia cada uno antes del cambio y guarda la copia con el chat: hasta 256 MB por chat, y hasta 30 días después de la última vez que lo usaste.

Esto se queda como está:

- lo que hizo un comando: archivos que escribió o borró, commits, paquetes que instaló
- lo que se envió a otro servicio
- un archivo que tú o un comando cambiaron después del agente. En la página puedes elegir **Put these back too**.
- los archivos `.env`, los que están dentro de `.git` y los que deciden qué se ejecuta después, como un hook o una configuración
- los archivos fuera del proyecto y los de más de 4 MB

En [un chat sin carpeta](no-folder.md) todos los archivos están fuera de un proyecto. Ahí volver atrás quita los mensajes y no restaura ningún archivo, y la pregunta antes de cada cambio lo dice.

Si tus reglas dicen `"edit": "ask"`, Haecceity no guarda copias ni restaura ningún archivo.

Si algo es importante, haz un commit antes de poner al agente a trabajar. Git cubre lo que esto no cubre.

Un chat en el que volviste atrás solo se puede abrir con la versión 0.3.2 o una más nueva.
