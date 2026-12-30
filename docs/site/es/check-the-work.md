# Revisar qué hizo un turno

Cada turno termina con una línea que escribe Haecceity, no el modelo:

```text
  ✓ checked  python3 exited 0
```

| La línea dice | Qué pasó |
|---|---|
| **verified** | Se ejecutó la verificación que declaraste, y pasó. |
| **checked** | Después del último cambio corrió un programa y terminó sin error. Ese programa lo eligió el modelo. |
| **unchecked** | Cambiaron archivos y después del último cambio no se ejecutó nada. |
| **failing** | Falló el último programa después del cambio, o falló tu verificación. |
| **no change** | No cambió ningún archivo. |

`checked` no prueba que el trabajo esté bien. Solo dice que algo se ejecutó y pasó. Mira qué se ejecutó. Ctrl+G en la terminal, o la misma línea en la página, abre la evidencia:

```text
  ✓ checked  python3 exited 0
    change   step 3 · src/export.py · exit 0
    run      step 3 · src/export.py · exit 0
    check    none
    changed  1 file
```

## Declara tu propia verificación

Una verificación es un comando que tiene que pasar cuando termina un turno. Haecceity lo ejecuta por su cuenta. Ponlo en **Settings › Checks**, o en tu [archivo de ajustes](settings.md):

```jsonc
{
  "verify": {
    "command": "npm test",
    "protected": ["tests/*"]
  }
}
```

`protected` nombra los archivos que un turno no debería tocar. Haecceity no impide el cambio; marca el turno, para que notes cuando el agente "arregló" una prueba en vez del código.

La verificación tiene 5 minutos. `timeout_ms` cambia ese tiempo.

Un proyecto también puede declarar una verificación. En ese caso [espera tu aprobación](project-code.md), como cualquier otro código del proyecto.

Para que se le recuerde al modelo cuando olvida verificar, enciende **Settings › Checks › Remind the model to check**.

## Mira los cambios

| Comando | Muestra |
|---|---|
| `/diff` | Los cambios que no has agregado a git con `git add` |
| `/diff all` | También los que ya agregaste |
| `/diff session` | Todas las ediciones que hizo el agente en este chat |
| `/diff --stat` | Solo los nombres y la cantidad de líneas |

## Pide una revisión

```text
/review
```

El modelo lee tus cambios sin commit y enumera los problemas. No puede editar. `/review main` revisa todo lo que cambió desde el branch `main`. `/security-review` busca solo vulnerabilidades.

Si revisa el mismo modelo que escribió el código, se le pueden pasar los mismos errores. Si puedes, elige antes otro modelo con `/model`.

## El trace

Haecceity escribe un trace de cada chat en `~/.local/share/hae/traces/`: el tipo de cada llamada, las rutas, los comandos sin secretos y cómo terminó cada uno. No guarda la salida ni el texto del modelo. `/trace` muestra el último turno, y `hae trace show <id>` un chat completo.
