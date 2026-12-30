# El comando hae

`hae` solo abre la terminal. Con una palabra después, hace una cosa y termina. `hae <command> --help` imprime lo mismo que esta página, con más palabras.

## Opciones de todos los comandos

| Opción | Qué hace |
|---|---|
| `--model <MODEL>` | Usa este modelo, escrito como `proveedor/modelo` |
| `--agent <AGENT>` | Empieza con este [agente](subagents.md#tu-propio-agente) |
| `-c`, `--continue` | Abre el chat más reciente del proyecto |
| `--session <SESSION>` | Abre el chat con este id |
| `--permission-mode <MODE>` | Empieza en `manual`, `accept-edits`, `plan` o `auto` |
| `-h`, `--help` | Imprime la ayuda |

Estas dos solo funcionan sin un comando:

| Opción | Qué hace |
|---|---|
| `--yolo` | Empieza en [yolo](permission-modes.md). Solo en un repositorio de git, y no como root. |
| `-V`, `--version` | Imprime la versión |

Muchos comandos aceptan `--json`, y entonces imprimen JSON para que lo lea un programa. Las tablas dicen cuáles.

## Chats

| Comando | Qué hace |
|---|---|
| `hae run <PROMPT>...` | [Ejecuta un turno](scripts.md) e imprime la respuesta |
| `hae serve` | Abre [la página](page.md) |
| `hae app` | Abre esta carpeta en [la app de escritorio](desktop-app.md) |
| `hae acp` | Se comunica con [un editor](scripts.md#en-un-editor) |

| Opción | De | Qué hace |
|---|---|---|
| `--format <FORMAT>` | `run` | `text`, o `json` para un evento por línea |
| `--auto` | `run` | Dice que sí cuando algo pregunta, con [excepciones](scripts.md#cuando-algo-preguntaría) |
| `--check <CMD>` | `run` | Un comando que debe pasar cuando termina el turno |
| `--port <PORT>` | `serve` | El puerto. `0` toma cualquiera que esté libre. |
| `--open` | `serve` | Abre el enlace en tu navegador |
| `--max-sessions <MAX_SESSIONS>` | `serve` | Cuántos chats pueden estar activos. 4 si no lo dices. |
| `--yolo` | `serve` | Ofrece yolo en la página |
| `--stdio` | `serve` | Sin página: un programa se comunica con él por su entrada y su salida |

`hae run` termina con estos códigos: 0 terminó, 1 falló, 2 línea de comandos mal escrita, 3 se detuvo porque se repetía, 4 falló la verificación.

## Configurar y revisar

| Comando | Qué hace |
|---|---|
| `hae setup` | Elige un proveedor y un modelo, paso a paso |
| `hae doctor` | [Revisa la configuración](troubleshooting.md). Termina con 1 si algo falló. |
| `hae update` | [Actualiza Haecceity](updating.md) a la versión estable más reciente |
| `hae models` | Muestra los modelos de un proveedor |
| `hae commands` | Muestra los comandos con diagonal |
| `hae extensions` | Muestra agentes, comandos, skills, hooks, plugins y servidores de lenguaje, y los avisos |
| `hae learn` | Cuenta lo que salió mal, por modelo |
| `hae trust list` | Muestra lo que aprobaste en este proyecto |
| `hae trace show <SESSION>` | Muestra la evidencia de un chat |
| `hae trace replay <FILES>...` | Vuelve a calcular los resultados a partir de archivos |

| Opción | De | Qué hace |
|---|---|---|
| `--provider <PROVIDER>` | `models` | Un proveedor distinto del de tu modelo |
| `--days <DAYS>` | `learn` | Cuántos de los últimos días contar. 30 si no lo dices. |
| `--mode <MODE>` | `learn` | `tui`, `run` o `all` |
| `--check` | `update` | Pregunta si hay una versión más nueva y no cambia nada |
| `--root <ROOT>` | `trace replay` | La carpeta del proyecto, para un archivo de eventos |
| `--protected <PROTECTED>` | `trace replay` | Un patrón de archivos que no deberían cambiar. Se puede repetir. |
| `--json` | `commands`, `learn`, `trust list`, `trace replay` | Imprime JSON |

## Claves

| Comando | Qué hace |
|---|---|
| `hae key set <PROVIDER>` | [Guarda una clave](keys.md). Te la pide, o lee una línea de su entrada. |
| `hae key list` | Dice de dónde sale cada clave |
| `hae key remove <PROVIDER>` | Quita una clave guardada |

| Opción | De | Qué hace |
|---|---|---|
| `--json` | `key list` | Imprime JSON |

## El mapa de conocimiento

| Comando | Qué hace |
|---|---|
| `hae knowledge build` | Arma o actualiza [el mapa](knowledge-map.md) |
| `hae knowledge status` | Cantidades, tamaño y última actualización |
| `hae knowledge open <NAME>...` | Un elemento y con qué se conecta. Termina con 1 si no hay ninguno. |
| `hae knowledge more <NAME> <RELATION>` | El resto de un grupo largo |
| `hae knowledge show <NAME>...` | Las líneas que lo forman |
| `hae knowledge find <TEXT>...` | Encuentra elementos |
| `hae knowledge made <NAME>...` | Qué chats lo hicieron |
| `hae knowledge chats` | Los chats del proyecto |
| `hae knowledge me` | Tus proyectos en esta computadora |
| `hae knowledge map` | El mapa completo como JSON |
| `hae knowledge purge` | Borra ahora lo que ya no es cierto |
| `hae knowledge forget <KEY>` | Borra el mapa de un proyecto cuya carpeta ya no existe. `/knowledge status` muestra la clave del mapa. |

| Opción | De | Qué hace |
|---|---|---|
| `--all` | `knowledge find` | Busca en todos tus proyectos |
| `--in` | `knowledge more` | Lo que apunta a él, y no a lo que él apunta |
| `--kind <KIND>` | `knowledge more` | `dependency`: de qué depende un paquete |
| `--offset <OFFSET>` | `knowledge more` | Se salta los primeros |
| `--limit <LIMIT>` | `knowledge more`, `knowledge made` | Cuántos mostrar |
| `--yes` | `knowledge purge`, `knowledge forget` | No pregunta |
| `--json` | `knowledge build`, `knowledge status`, `knowledge open`, `knowledge more`, `knowledge made`, `knowledge chats`, `knowledge find`, `knowledge me` | Imprime JSON |

## Servidores MCP

| Comando | Qué hace |
|---|---|
| `hae mcp add <NAME> <URL>` | [Agrega un servidor](mcp.md) que está en una dirección |
| `hae mcp add <NAME> -- <COMMAND>...` | Agrega un programa de esta computadora |
| `hae mcp list` | Muestra los servidores |
| `hae mcp get <NAME>` | Muestra uno, sin sus secretos |
| `hae mcp test <NAME>` | Inicia uno y dice si funciona |
| `hae mcp enable <NAME>` | Enciende uno en este proyecto |
| `hae mcp disable <NAME>` | Apaga uno en este proyecto |
| `hae mcp login <NAME>` | Inicia sesión en uno |
| `hae mcp logout <NAME>` | Borra esa sesión |
| `hae mcp import` | Copia los servidores de otras herramientas |
| `hae mcp remove <NAME>` | Quita uno |

| Opción | De | Qué hace |
|---|---|---|
| `--header <NAME=VALUE>` | `mcp add` | Un encabezado, con la clave como `{env:NAME}`. Se puede repetir. |
| `--env <NAME=VALUE>` | `mcp add` | Una variable del programa. Se puede repetir. |
| `--scope <SCOPE>` | `mcp add` | `user`, o `project` para escribirlo en el `hae.json` del proyecto |
| `--literal` | `mcp add`, `mcp import` | Deja una clave como texto normal |
| `--probe` | `mcp get` | Lo inicia y muestra sus herramientas |
| `--no-browser` | `mcp login` | Imprime la dirección y no la abre |
| `--callback-port <CALLBACK_PORT>` | `mcp login` | El puerto al que regresa el navegador |
| `--from <TOOL\|PATH>` | `mcp import` | Una herramienta, o un archivo |
| `--dry-run` | `mcp import` | Solo muestra lo que agregaría |
| `-y`, `--yes` | `mcp import` | No pregunta |
| `--json` | `mcp list`, `mcp get` | Imprime JSON |

## Skills

| Comando | Qué hace |
|---|---|
| `hae skills search <QUERY>...` | Busca en las [skills](skills.md) oficiales |
| `hae skills install <IDENTIFIER>` | Instala una |
| `hae skills list` | Muestra las instaladas |
| `hae skills inspect <TARGET>` | Muestra una, instalada o no |
| `hae skills check [NAME]` | Busca versiones más nuevas |
| `hae skills update [NAME]` | Las descarga |
| `hae skills uninstall <NAME>` | Quita una |

| Opción | De | Qué hace |
|---|---|---|
| `--allow-dangerous` | `skills install`, `skills update` | La instala aunque la revisión haya encontrado algo peligroso |
| `--json` | `skills list` | Imprime JSON |

## La web

| Comando | Qué hace |
|---|---|
| `hae web search <QUERY>...` | [Busca](web.md) |
| `hae web fetch <URL>` | Lee una página |
| `hae web sources` | Muestra los sitios donde puede buscar |
| `hae web log` | Muestra las solicitudes que hizo |
| `hae web index stats` | Cuenta las páginas guardadas |
| `hae web index clear` | Las borra |
| `hae web index export <FILE>` | Las escribe en un archivo |
| `hae web crawl` | Lee páginas enlazadas durante un tiempo |

| Opción | De | Qué hace |
|---|---|---|
| `--category <CATEGORY>` | `web search` | `reference`, `docs`, `code`, `packages`, `qa`, `papers`, `security`, `standards` o `news` |
| `--sources <SOURCES>` | `web search` | Solo estos sitios, separados por comas |
| `--site <SITE>` | `web search` | Solo dentro de este host |
| `--recency <RECENCY>` | `web search` | `day`, `week`, `month` o `year` |
| `--no-read` | `web search` | No abre las páginas que encontró |
| `--query <QUERY>` | `web fetch` | Solo los pasajes sobre esto |
| `--format <FORMAT>` | `web fetch` | `markdown`, `text` o `html` |
| `--check` | `web sources` | Envía una solicitud a cada sitio |
| `--last <LAST>` | `web log` | Cuántas. 50 si no lo dices. |
| `--clear` | `web log` | Borra la lista |
| `--for <DURATION>` | `web crawl` | Cuánto tiempo, como `90s`, `2m` o `1h`. Máximo `2h`. |
| `--json` | `web search` | Imprime JSON |

## GitHub y Gitea

| Comando | Qué hace |
|---|---|
| `hae forge login <HOST>` | [Inicia sesión](team-start.md) |
| `hae forge status` | Dice dónde tienes sesión |
| `hae forge check <HOST>` | [Revisa un host](team-gitea.md#compruébalo), una línea por cada cosa |
| `hae forge logout <HOST>` | Borra la sesión |

| Opción | De | Qué hace |
|---|---|---|
| `--pat-env <VAR>` | `forge login` | Usa el token que está en esta variable |
| `--no-browser` | `forge login` | Imprime la dirección y no la abre. Solo con Gitea. |
| `--repo <OWNER/NAME>` | `forge check` | Revisa también este repositorio |
| `--json` | `forge login`, `forge status`, `forge check` | Imprime JSON |

## Equipo

| Comando | Qué hace |
|---|---|
| `hae team init <REMOTE>` | [Inicia un equipo](team-start.md) en un repositorio vacío |
| `hae team join <REMOTE>` | Te une a uno |
| `hae team status` | Tu papel, la última sincronización, lo que espera |
| `hae team sync` | Recibe y envía lo nuevo |
| `hae team publish` | Muestra el [registro de trabajo](team-work.md) de un chat, pregunta y lo publica |
| `hae team withdraw <PACKET>` | Retira uno |
| `hae team export [REPOSITORY]` | Escribe el tablero como archivo HTML |
| `hae team rebuild` | Lee otra vez los archivos del equipo desde el principio |
| `hae team rotate-key` | Crea una clave nueva para firmar |

Para líderes:

| Comando | Qué hace |
|---|---|
| `hae team roster add <LOGIN>` | Acepta la clave de un integrante |
| `hae team roster add-lead <ACCOUNT>` | Agrega un líder |
| `hae team roster retire-key <FINGERPRINT>` | Deja de aceptar una clave perdida |
| `hae team roster scope <ACTION> <ENTRY>` | `add` o `remove` para un dueño o un repositorio |
| `hae team remove <LOGIN>` | Marca que un integrante ya no está |
| `hae team directive new` | Escribe una directiva |
| `hae team ontology new <LABEL> [DEFINITION]` | Agrega una palabra |
| `hae team ontology propose <LABEL> [DEFINITION]` | Propone una. También pueden los integrantes. |
| `hae team ontology approve <TOPIC\|PROPOSAL>` | Acepta un tema o una propuesta |
| `hae team ontology reject <PROPOSAL>` | Rechaza una propuesta |
| `hae team ontology rename <SLUG> <LABEL>` | Le cambia el nombre a una palabra |
| `hae team ontology merge <FROM> <INTO>` | Fusiona dos |
| `hae team ontology unalias <SLUG> <ALIAS>` | Le quita otro de sus nombres |
| `hae team ontology retire <SLUG>` | Deja de usar una |
| `hae team ontology restore <SLUG>` | La usa de nuevo |
| `hae team ontology lock <SLUG>` | La marca como definitiva |
| `hae team ontology unlock <SLUG>` | Le quita la marca |

| Opción | De | Qué hace |
|---|---|---|
| `--as <ACCOUNT>` | `team init`, `team join` | Tu cuenta, como `github.com/ana` |
| `--name <NAME>` | `team join` | El nombre que ven los demás |
| `--lead-key <FINGERPRINT>` | `team join` | La lead key que te leyó el líder |
| `--session <SESSION>` | `team publish` | El chat. Es obligatorio. |
| `--view` | `team publish` | Solo muestra el registro |
| `--yes` | `team publish` | Publica sin preguntar |
| `--out <FILE>` | `team export` | El archivo que escribe |
| `--force` | `team export` | Lo reemplaza si ya existe |
| `--key <KEY>` | `team roster add` | La clave del integrante, como `SHA256:…` |
| `--public <PUBLIC>` | `team roster add-lead` | La clave pública, como `ssh-ed25519 …` |
| `--title <TITLE>`, `--body <BODY>` | `team directive new` | El texto |
| `--applies-to <APPLIES_TO>` | `team directive new` | `team`, `repo:<host>/<owner>/<name>` o `concept:<slug>`. Se puede repetir. |
| `--important` | `team directive new` | La pone al principio |
| `--valid-from <VALID_FROM>`, `--valid-to <VALID_TO>` | `team directive new` | Las fechas en que cuenta |
| `--supersedes <ID>` | `team directive new` | La directiva que reemplaza |
| `--json` | `team …`, salvo `team export` | Imprime JSON |
