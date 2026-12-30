# Instrucciones y memoria

Haecceity empieza cada chat desde cero, salvo por lo que pones en unos cuantos archivos. Tú decides qué va en cada uno.

| Archivo | Para | Quién lo lee |
|---|---|---|
| `AGENTS.md` en el proyecto | Cómo compilar, probar y encontrar cosas en este proyecto | Cualquiera que abra el proyecto |
| `~/.config/hae/AGENTS.md` | Lo que quieres en todos los proyectos | Tú |
| `.hae/learned.md` en el proyecto | Lecciones cortas de chats que salieron mal | Cualquiera que abra el proyecto |
| Memoria | Datos que propuso el modelo y tú aprobaste | Tú, en todos los proyectos |

Todos se le envían al modelo con cada mensaje, así que mantenlos cortos.

`/memory` muestra cuáles están cargados.

## Escribe un AGENTS.md

```text
/init
```

El agente lee el proyecto y propone el archivo. Lo apruebas como cualquier otra edición. Si el archivo ya existe, `/init` propone cambios. `/init the tests and the release steps` le dice en qué fijarse.

Uno bueno es una página de datos que el código no muestra:

```markdown
# Billing

- Run the tests with `python3 -m unittest -q`. They need no network.
- Amounts are whole cents everywhere. Only `src/export.py` turns them into text.
- Never edit files in `migrations/` that are already on `main`.
```

También puedes tener uno en una subcarpeta. Se lee cuando inicias Haecceity dentro de ella. Haecceity no lee `CLAUDE.md`.

Para cargar otros archivos, agrégalos en **Settings › Memory and context › More instruction files**, o nómbralos en tu archivo de ajustes. Son archivos dentro del proyecto. No acepta direcciones web:

```jsonc
{ "instructions": ["docs/style.md"] }
```

## Memoria

En la terminal, el modelo puede proponer un dato para recordarlo. Nada se guarda hasta que lo apruebas:

```text
  /memory pending

    note     1 pending memory writes (written by the model; nothing is saved until you approve):
               1. add to MEMORY.md: "The export keeps two decimals because of the tax form."
             /memory approve <n> saves one for later sessions; /memory reject <n> drops it
```

`/memory approve 1` lo guarda, y el siguiente chat ya lo tiene. En la página, apruébalo en **Review**.

Los archivos están en `~/.local/share/hae/memory/`: `MEMORY.md` para notas sobre el trabajo, de hasta 2,200 caracteres, y `USER.md` sobre ti, de hasta 1,375. Puedes editarlos o borrarlos.

## Lecciones de un chat

Cuando un chat repitió el mismo error, escribe:

```text
/learn
```

El agente propone de una a tres líneas para `.hae/learned.md`, y ves el cambio antes de que se guarde. Rechaza las líneas que sean consejos generales. Solo se usan los primeros 4 KB del archivo.

`hae learn` imprime cuántas cosas salieron mal con cada modelo: herramientas que fallaron, rechazos, turnos que no terminaron. No contiene texto de tus chats.

## Tono

Para cambiar cómo te escribe Haecceity, crea `~/.local/share/hae/memory/SOUL.md` con unas pocas líneas, por ejemplo `Answer in Spanish. Keep it to one paragraph unless I ask for more.` Afecta el tono y el estilo, no las herramientas ni los permisos. No se midió qué tanto lo siguen los modelos.
