# Tus propios comandos y snippets

Los dos son un prompt que envías con `/nombre`. Un snippet es un texto que guardas para ti. Un comando es un archivo que un proyecto puede compartir, y puede hacer más.

## Guarda un snippet

```text
/snippet save errors Review $ARGUMENTS. List every error path that loses its cause, with file:line.
```

```text
    note     Saved as /errors.
```

Al usarlo, escribe lo que va en lugar de `$ARGUMENTS`:

```text
/errors src/export.py
```

En la página, usa **+ › New snippet…**, o **Save as snippet** en un mensaje que ya enviaste.

| Comando | Qué hace |
|---|---|
| `/snippet` | Los muestra |
| `/snippet save <name>` | Guarda tu último mensaje |
| `/snippet show <name>` | Muestra uno |
| `/snippet edit <name>` | Lo pone en el cuadro de mensaje para cambiarlo. Solo en la terminal. |
| `/snippet delete <name>` | Lo borra |

Un nombre lleva minúsculas, dígitos y `-`. Si un comando tiene el mismo nombre, gana el comando. `@src/export.py` dentro de un snippet adjunta ese archivo. Haecceity se niega a guardar algo que parece una clave.

Los snippets son archivos en `~/.config/hae/snippets/`.

## Escribe un comando

En la página: **Settings › Agents and commands › Add a command**. Es tuyo, en todos los proyectos. El siguiente chat lo ejecuta; la lista de comandos lo muestra después de reiniciar.

Un comando también puede ser un archivo. Ponlo en `.hae/commands/test.md` para compartirlo con el proyecto, o en `~/.config/hae/commands/test.md` para ti:

```markdown
---
description: Run the tests and fix what fails
---
Run `python3 -m unittest -q`. If anything fails, fix it and run the tests again. $ARGUMENTS
```

Reinicia Haecceity. Luego:

```text
/test only the export
```

También funciona en scripts: `hae run "/test only the export"`.

| En el texto | Se convierte en |
|---|---|
| `$ARGUMENTS` | Todo lo que va después del nombre |
| `$1` a `$9` | Una de esas palabras |
| `` !`git diff --stat` `` | La salida de ese comando |
| `@docs/style.md` | El contenido de ese archivo |

Solo se ejecuta un `` !`…` `` que el propio texto escribe; lo que escribes después del nombre nunca se ejecuta. Dentro de él, `$ARGUMENTS` y `$1` se pasan cada uno como una sola palabra.

Un comando de un proyecto que ejecuta algo con `` !`…` `` [espera tu aprobación](project-code.md).

En la parte entre las líneas `---` también puedes poner `agent` y `model`, para ejecutar el comando con otros.

Un archivo en una subcarpeta toma su nombre: `commands/git/ship.md` es `/git:ship`. Un proyecto no puede reemplazar un comando de Haecceity.

Haecceity también lee los comandos de `.claude/commands/` y `.opencode/commands/` de un proyecto.
