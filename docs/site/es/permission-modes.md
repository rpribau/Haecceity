# Modos de permiso

El modo dice qué se ejecuta sin preguntarte. Presiona Shift+Tab con el mensaje vacío para pasar al siguiente, o escribe `/mode accept-edits`. En la página también puedes hacer clic en el nombre del modo, debajo del cuadro de mensaje.

| Modo | Se hace sin preguntar | Pregunta antes |
|---|---|---|
| **manual** | Leer y buscar en el proyecto | Cada edición, comando, consulta web y herramienta de un servidor |
| **accept-edits** | Lo mismo, y editar el proyecto | Comandos, consultas web, herramientas de servidores |
| **auto** | Casi todo | Solo [los casos de abajo](#lo-que-siempre-pregunta) |
| **plan** | Leer, y comandos que solo leen | No cambia nada. Termina con un plan que tú apruebas |
| **yolo** | Todo, menos una lista corta | [Esa lista](#yolo) |

[Un chat sin carpeta](no-folder.md) solo tiene manual y plan.

Un chat nuevo empieza en **manual**. Para empezar en otro modo, usa **Settings › Permissions** en la página, o la línea de comandos:

```sh
hae --permission-mode plan
```

## Responde una pregunta

Cuando algo necesita tu permiso, la línea que quiere ejecutarse se abre y espera:

```text
  ? run      waits for you
    runs     ┃ rm -r old/
    why      ┃ remove the old folder
  o run once   r don't run   f don't run, say why                                    tab to answer
```

En la terminal, presiona Tab para que las teclas pasen a la pregunta. Luego:

| Tecla | Respuesta |
|---|---|
| `o` | Sí, una vez |
| `a` | Sí, y no preguntes más por este tipo de cosas en este chat. No todas las preguntas la ofrecen: el permiso para tu carpeta personal, o para una carpeta de claves como `~/.ssh`, siempre vale una sola vez. La línea `always` dice exactamente qué permitiría. |
| `r` | No. El turno termina. |
| `f` | No, con un motivo. El agente lo lee y continúa. |

Lo que escribes antes de presionar Tab va a tu mensaje, no a la respuesta. Después de Tab, la terminal puede mostrar `wait…` un momento: mientras tanto ignora las teclas, para que una que ya venías presionando no apruebe nada.

En la página, los botones son **Run once** (o **Edit once**, **Fetch once**), **Allow** `…` **for this chat** y **Don't run…**.

Para retirar un "always", escribe `/permissions`. Los muestra con números; `/permissions revoke 1` quita uno.

## Primero un plan

Escribe `/plan` y la tarea:

```text
/plan make the export keep two decimals
```

El agente lee y busca, no cambia nada y termina con pasos numerados. Entonces eliges cómo empieza el trabajo:

```text
  1. Round to two decimals in src/export.py
  2. Run the tests

  ? plan     ready · the plan above, 2 lines · nothing changed while planning
    m        start, asking before edits and commands
    e        start, accepting edits, asking for commands
    a        start in auto: no asks, the guards stay
    r        keep planning
    f        keep planning, and say what to change
```

En modo plan, un comando solo se ejecuta si Haecceity puede ver que lee y nada más, como `ls`, `rg` o `git log`. Todo lo demás se rechaza.

## Lo que siempre pregunta

Esto pregunta en todos los modos menos en yolo:

- leer o cambiar un archivo fuera del proyecto. En [un chat sin carpeta](no-folder.md) son todos los archivos.
- leer o cambiar un archivo `.env`, salvo que [una regla tuya](permission-rules.md) lo permita
- un comando que le pasa código a un intérprete, como `cat <<EOF | sh`, o cuya sintaxis Haecceity no puede leer
- una dirección web que no salió de una búsqueda ni de una página que el agente leyó, y que podría llevarse tus datos
- cargar una skill que instalaste de otro lugar
- cambiar un archivo de una carpeta de claves, como `~/.ssh`, un archivo que tu shell ejecuta al empezar, como `~/.zshrc`, o cualquier cosa dentro de un archivo o carpeta de tu carpeta personal cuyo nombre empieza con punto, como `~/.config`. Ves las líneas del cambio y no se ofrece permitirlo todo el chat. Un proyecto que está dentro de una carpeta oculta trabaja con normalidad dentro de sí mismo.

Esto pregunta en todos los modos, incluido yolo:

- cambiar los ajustes de Haecceity, el `hae.jsonc` de un proyecto o los archivos de git que hacen que comandos posteriores ejecuten código (`.git/config`, `.git/hooks/`, `.gitattributes`)
- una llamada que el agente repite sin avanzar
- guardar una nota en la memoria del agente, o un snippet que propone
- buscar en los chats o los mapas de tus otros proyectos
- un plan, y una pregunta que el agente te hace

Ningún modo ejecuta [el código que trae un proyecto](project-code.md) antes de que lo apruebes.

## Yolo

Yolo aprueba todo lo que no está en la segunda lista de arriba: comandos, archivos fuera del proyecto y archivos `.env`. Solo se inicia desde la línea de comandos, en un repositorio de git y sin ser root:

```sh
hae --yolo
```

Para la página es `hae serve --yolo`. La app de escritorio no lo ofrece, y ningún chat sin carpeta lo tiene.

## El modo auto no es un sandbox

En modo auto, un comando corre con tu cuenta y sin preguntar. [El aislamiento](isolation.md) lo aparta de tus claves guardadas, tus archivos `.env` y algunos lugares más. Aun así puede cambiar o borrar tus otros archivos y usar la red. En un repositorio en el que no confías, quédate en manual o en plan.
