# Skills

Una skill es una carpeta con instrucciones para un tipo de tarea. El modelo ve su nombre y su descripción, y lee el resto cuando la tarea coincide.

Para algo que hace falta en todas las tareas, como la forma de ejecutar las pruebas, usa [AGENTS.md](memory.md#escribe-un-agentsmd).

## Escribe una

Crea `~/.config/hae/skills/release-notes/SKILL.md`. Para compartirla con un proyecto, usa `.hae/skills/release-notes/SKILL.md` dentro de él.

```markdown
---
name: release-notes
description: Use when writing release notes. Says how this team words them and where they go.
---
Read `git log` since the last tag. Write one line for each change that a user can see.
Put the newest version first in `CHANGELOG.md`. Leave out refactors.
```

El nombre tiene que ser el de la carpeta. En la descripción, di cuándo usarla: es lo único que ve el modelo al decidir.

La carpeta puede contener más archivos, como scripts o plantillas. Escribe `${SKILL_DIR}` en el texto donde vaya la ruta de la carpeta.

`/skills` la muestra:

```text
release-notes  ~/.config/hae/skills/release-notes/SKILL.md  ready
```

`/skills reload` encuentra una skill que agregaste con el chat abierto.

## Úsala

Pide el trabajo, y el modelo carga la skill si nota que coincide. No todos los modelos lo hacen bien. Para estar seguro, llámala tú:

```text
/release-notes for 1.4
```

Una skill no da permisos. Lo que le pide ejecutar al agente sigue preguntando.

## Instala una

```sh
hae skills search calendar
hae skills install owner/repo/path/to/skill
```

En la página, **Settings › Skills and plugins › Install a skill** hace lo mismo. Muestra los archivos y lo que encontró la revisión antes de instalar, y pide la ruta completa de una carpeta, no `./carpeta`.

Puedes instalar desde:

| Forma | De dónde |
|---|---|
| `official/<category>/<name>` | Las skills opcionales del proyecto hermes-agent |
| `skills-sh/<owner>/<repo>/<skill>` | La lista de skills.sh |
| `owner/repo/path@ref` | Una carpeta de un repositorio de GitHub |
| `https://…/SKILL.md` | Un archivo |
| `./folder` | Tu computadora |

Haecceity revisa lo que descargó y muestra lo que encontró:

```text
installed pdf-notes
  trust    local (scan at install: clean)
  license  not stated
  status   installed: approve it with /trust: not offered to the model until it is approved
```

Luego apruébala con `/trust`, o en **Review** en la página. La aprobación vale para esos archivos exactos y para este proyecto. Si cambia un archivo, vuelve a preguntar.

Si la revisión encuentra algo peligroso, no la instala. La revisión solo conoce algunos patrones, y que salga limpia no prueba nada. Lee la skill.

| Comando | Qué hace |
|---|---|
| `hae skills list` | Lo que está instalado |
| `hae skills inspect <name>` | Sus archivos y de dónde vino |
| `hae skills check` | Si hay una versión más nueva |
| `hae skills update` | Descarga las versiones más nuevas |
| `hae skills uninstall <name>` | Quita una |

## Usa skills que ya tienes

Haecceity no lee las skills de tu carpeta personal que son de otras herramientas. Nombra la carpeta en tu archivo de ajustes:

```jsonc
{ "skills": { "paths": ["~/.claude/skills"] } }
```

En un proyecto lee `.claude/skills/` y `.agents/skills/` sin necesidad de eso.

Una skill puede decir que necesita un programa, una variable o una herramienta. En ese caso `/skills` muestra `needs: …`, y no se le ofrece al modelo hasta que los tengas.
