# Hooks y plugins

Un hook es un comando de shell que Haecceity ejecuta en un momento fijo, haga lo que haga el modelo. Úsalo para una regla que debe cumplirse siempre.

## Bloquea un comando

Pon esto en `~/.config/hae/hae.jsonc`:

```jsonc
{
  "hooks": {
    "no-force-push": {
      "event": "pre_tool",
      "tools": ["bash"],
      "command": "grep -q 'git push.*--force' && { echo 'force-push is not allowed here' >&2; exit 2; }; exit 0"
    }
  }
}
```

Empieza un chat nuevo. Cuando el agente lo intente:

```text
  ✗ run      git push --force origin main                                            failed · 0.1s
             Blocked by hook no-force-push: force-push is not allowed here
```

`/hooks` muestra los hooks activos.

Para bloquear un comando o preguntar por él, una [regla de permiso](permission-rules.md) es más sencilla. Usa un hook cuando necesites revisar algo más que el comando.

## Los cuatro momentos

| `event` | Cuándo | Código de salida 2 |
|---|---|---|
| `session_start` | Empieza un chat | Igual que 0: lo que imprime se agrega a las instrucciones del chat |
| `pre_tool` | Antes de que se ejecute una herramienta | La herramienta no se ejecuta. El modelo recibe el texto del error. |
| `post_tool` | Después de que se ejecutó una herramienta | El modelo recibe el texto del error junto con el resultado |
| `turn_end` | El turno está por terminar | El modelo recibe el texto del error y sigue, como máximo tres veces |

Con el código 0 no pasa nada, salvo que `session_start` agrega su texto. Cualquier otro código se muestra como error y no bloquea nada. Un hook que debe bloquear tiene que terminar con 2.

El hook recibe un objeto JSON por su entrada:

```json
{"hook_event_name":"pre_tool","cwd":"/home/ana/billing","tool_name":"bash","tool_input":{"command":"git push --force origin main"}}
```

`tools` limita un hook a algunas herramientas, con `*` como comodín. `timeout_ms` vale 60000 si no lo pones.

Un hook no puede aprobar una llamada ni cambiarla. Los hooks corren dentro del [aislamiento](isolation.md).

Los hooks de un proyecto [esperan tu aprobación](project-code.md).

También puedes añadir, cambiar y apagar tus propios hooks en la página, en **Settings › Code helpers › Hooks**. Te muestra el comando antes de guardarlo. Un hook de un proyecto o de un plugin allí solo se muestra.

## Plugins

Un plugin es una carpeta que reúne comandos, agentes, skills, hooks y servidores. Para compartirlos, copias una sola carpeta.

```text
~/.config/hae/plugins/acme-python/
├── plugin.jsonc
├── commands/unit.md
└── hooks/syntax.sh
```

`plugin.jsonc` lleva el nombre y, dentro de `config`, los hooks y servidores:

```jsonc
{
  "name": "acme-python",
  "description": "Test command and a syntax check",
  "config": {
    "hooks": {
      "syntax": { "event": "post_tool", "tools": ["edit", "write"], "command": "\"$HAE_PLUGIN_DIR/hooks/syntax.sh\"" }
    }
  }
}
```

Las carpetas `commands/`, `agents/` y `skills/` contienen los mismos archivos que [los tuyos](commands-and-snippets.md).

Copia la carpeta a `~/.config/hae/plugins/`, reinicia y compruébalo:

```text
$ hae extensions
KIND     NAME           SOURCE                                              STATUS
command  unit           ~/.config/hae/plugins/acme-python/commands/unit.md  ok (plugin acme-python)
hook     syntax         ~/.config/hae/plugins/acme-python/plugin.jsonc      trusted (plugin acme-python)
plugin   acme-python    ~/.config/hae/plugins/acme-python                   ok
```

No hay una lista de plugins ni un comando para instalarlos o actualizarlos. Para apagar uno: su interruptor en **Settings › Skills and plugins**, o `"plugins": { "disabled": ["acme-python"] }`.

Un plugin en tu carpeta personal corre con tu cuenta, como si lo hubieras escrito tú. Léelo antes de copiarlo. Un plugin no puede cambiar tus permisos, tu modelo ni tus claves.

De un plugin de Claude Code, Haecceity lee los agentes, los comandos y las skills. No carga sus hooks ni sus servidores.

## Errores de tu compilador

Haecceity puede pedirle los errores a un servidor de lenguaje después de cada edición y pasárselos al modelo. Enciéndelo en **Settings › Code helpers › Check the code after each edit**. En la misma sección puedes apagar un servidor o añadir el tuyo. Usa `rust-analyzer`, `clangd`, `pyright`, `typescript-language-server` o `gopls` si los tienes instalados, y no descarga nada. En nuestras pruebas con C y C++ no hubo una diferencia medible.
