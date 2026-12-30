# Tus propias reglas de permiso

Las reglas deciden de una vez lo que de otro modo responderías cada vez. Agrégalas en **Settings › Permissions › Your rules**, o escríbelas en tu [archivo de ajustes](settings.md), `~/.config/hae/hae.jsonc`:

```jsonc
{
  "permission": {
    "bash": {
      "git status *": "allow",
      "npm test *": "allow",
      "git push *": "deny",
      "rm *": "ask"
    },
    "webfetch": "allow"
  }
}
```

Se aplican a los chats nuevos. `/permissions` muestra el modo y todas las reglas vigentes.

## Las tres respuestas

| Respuesta | Significado |
|---|---|
| `allow` | Se ejecuta sin preguntar |
| `ask` | Te pregunta, también en modo auto |
| `deny` | Nunca se ejecuta, en ningún modo, tampoco en yolo |

Cuando una llamada se niega, el agente se entera y continúa:

```text
[tool error] bash: Permission denied: bash git push origin main
```

## Qué puedes nombrar

| Nombre | Abarca | El patrón se compara con |
|---|---|---|
| `bash` | Comandos | Cada comando de la línea. `git status && git push` son dos. |
| `edit` | Crear y cambiar archivos | La ruta desde la raíz del proyecto |
| `read`, `list` | Leer un archivo, ver una carpeta | La ruta |
| `grep`, `glob` | Buscar dentro de archivos, buscar archivos por nombre | Lo que se busca |
| `webfetch` | Abrir una página web | La dirección |
| `web_search` | Una búsqueda web | Las palabras que se buscan |
| `external_directory` | Cualquier archivo fuera del proyecto | La carpeta, por ejemplo `/etc/*` |
| `task` | Iniciar un [subagente](subagents.md) | El nombre del subagente |
| `skill` | Cargar una [skill](skills.md) | El nombre de la skill |
| `<servidor>_<herramienta>` | Una herramienta de un [servidor MCP](mcp.md) | Siempre `*` |
| `*` | Todo | |

`"edit": "deny"` es la forma corta de `"edit": { "*": "deny" }`.

## Cómo funcionan los patrones

`*` equivale a cualquier texto, con todo y diagonales. `?` equivale a un carácter. Un patrón que termina en espacio y `*`, como `git status *`, también coincide con el comando sin nada después.

Cuando coinciden varias reglas, gana la última del archivo. Pon primero la general:

```jsonc
{ "permission": { "bash": { "*": "ask", "git log *": "allow" } } }
```

## Deja que el agente use un archivo .env

Los archivos `.env` están cerrados para el agente. Para abrir los de un proyecto, escribe la ruta completa:

```jsonc
"permission": {
  "read": {
    "/home/ana/shop/*.env": "allow",
    "/home/ana/shop/*.env.*": "allow"
  }
}
```

Con esta regla el agente puede leer esos archivos, y también cualquier comando. Lo que un programa puede leer, lo puede imprimir, y lo que imprime le llega al modelo.

## Efectos que conviene conocer

- El permiso para todo el chat no se ofrece para tu carpeta personal, una carpeta que la contiene, una carpeta de claves o que tiene una adentro, ni una carpeta con `*`, `?` o `\` en el nombre. Una regla tuya de `external_directory` sí las abre.
- Mirar dentro de una carpeta oculta de tu carpeta personal, como `~/.cargo`, también pregunta cada vez. Una regla tuya de `external_directory` la abre.
- Un patrón con una ruta relativa se cuenta desde el proyecto. En [un chat sin carpeta](no-folder.md) nunca se aplica: escribe la ruta completa.
- Con `"edit": "ask"`, Haecceity no guarda copia de los archivos que cambia, así que [volver atrás](go-back.md) no puede restaurarlos.
- Un `deny` sobre un comando se fija en sus palabras. `"rm *": "deny"` no detiene un script que borra archivos.
- Un proyecto puede tener reglas en su propio `hae.jsonc`. Solo pueden hacer las cosas más estrictas. Haecceity ignora una regla que afloje las tuyas y lo dice al arrancar.

## Dónde se cambian las reglas

En la página, **Settings › Permissions**, o en el archivo de ajustes. En la página, agrega una regla en **Add a rule**, súbela o bájala, o quítala. Un cambio que hace que Haecceity pregunte menos espera a que lo confirmes. Un cambio ahí vuelve a escribir la lista completa, así que no se conservan las notas escritas entre tus reglas en el archivo.

**Rules of an agent**, en la misma página, guarda las reglas de un agente. Un agente tuyo puede llevar [sus propias reglas](subagents.md#tu-propio-agente).
