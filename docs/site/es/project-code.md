# El código que trae un proyecto

Un repositorio puede traer sus propios servidores MCP, hooks, comandos y plugins. Son programas que escribió otra persona y que correrían en tu computadora. Haecceity los encuentra y no los ejecuta hasta que apruebas cada uno.

Puedes empezar a trabajar de inmediato. El agente funciona sin lo que está en espera.

## Mira qué espera

En la terminal, un chat vacío lo muestra, y la última línea lo cuenta (`2 waits`):

```text
  Waiting for you
  ?  Project code: docs            not run yet, /trust
  ?  Project code: fmt             not run yet, /trust
```

En la página aparece **Review** en la barra lateral, con un número.

Escribe `/trust`, elige un elemento y presiona Enter:

```text
  ? mcp      docs · from hae.jsonc · 1 of 2
    runs     ┃ MCP server docs from hae.jsonc
             ┃ command: npx -y docs-mcp
             ┃ mcp_project_server: docs
             ┃ content not bound: updates are not checked
    read     all 4 lines shown; the choice is open

▌ don't run it   run for this session   approve and remember
```

<!-- figure: Review en la página, con un hook abierto, su comando, su archivo y los tres botones -->

## Decide

Abre un elemento y léelo hasta el final. Muestra el comando, la carpeta donde corre, los archivos que nombra y las variables que recibe. No muestra los valores de variables ni de encabezados.

| Terminal | Página | Efecto |
|---|---|---|
| **don't run it** | **Don't run it** | No se ejecuta. Es la opción marcada al abrir. |
| **run for this session** | **Run in this session** | Se ejecuta hasta que salgas. |
| **approve and remember** | **Approve and remember** | Se ejecuta cada vez que abras este proyecto. |

En la terminal, muévete con ← y → y presiona Enter. Las opciones para aprobar funcionan solo cuando ya viste el elemento completo.

Una aprobación vale exactamente para lo que viste. Si cambia el comando o uno de sus archivos, vuelve a esperar y te dice qué cambió. Si lees `content not bound: updates are not checked`, el elemento descarga código cada vez, como hace `npx`, y ese código puede cambiar sin que Haecceity lo note.

## Qué cuenta como código del proyecto

- los servidores MCP del `hae.jsonc`, `.mcp.json`, `.cursor/mcp.json` o `.vscode/mcp.json` del proyecto
- los hooks y servidores de lenguaje del `hae.jsonc` del proyecto
- el comando de verificación del proyecto, `verify.command`
- los comandos del proyecto que contienen un comando de shell
- los plugins de `.hae/plugins/`
- las skills que instalaste con `hae skills install`

Tus propios ajustes, hooks y skills no esperan.

## Lo que un proyecto nunca puede hacer

Los archivos de un proyecto no pueden definir un proveedor ni su dirección, leer una variable con clave, aflojar una regla de permiso, apagar el aislamiento ni elegir el agente con el que empiezas. Haecceity ignora un ajuste así e imprime un aviso.

El texto es distinto del código. El `AGENTS.md` de un proyecto y sus otras instrucciones le llegan al modelo sin preguntarte, porque son solo palabras. Un repositorio en el que no confías puede usarlas para intentar engañar al agente. Con un repositorio así, quédate en modo manual y pon esto en tu propio archivo de ajustes, para que ni siquiera se lean sus agentes, comandos, skills y plugins:

```jsonc
{ "extensions": { "project": false } }
```

## Cuando no hay nadie

`hae run` nunca aprueba código de un proyecto, con o sin `--auto`. Dice qué dejó fuera, y lo que aprobaste antes con "remember" sigue valiendo:

```text
[trust] pending hook fmt (approve it in the TUI: /trust, or allow it in a non-project config)
```

`hae trust list` imprime lo que has aprobado en el proyecto en el que estás.
