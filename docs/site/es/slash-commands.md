# Comandos con diagonal

Escribe `/` en un chat para ver los comandos. `/help` los muestra todos, y `/help knowledge` muestra uno.

`<x>` es algo que tú reemplazas. `[x]` es opcional. `a|b` significa uno de los dos. La última columna dice dónde funciona un comando: **T** en la terminal, **P** en la página, **S** en un script con `hae run "/…"`.

## Chat

| Comando | Qué hace | |
|---|---|---|
| `/new`, `/clear`, `/reset` | Empieza un chat nuevo | T P |
| `/resume [n\|id\|title]`, `/continue` | Abre un chat anterior de este proyecto | T P |
| `/rename <title>` | Le pone nombre al chat | T P |
| `/branch [--at <n>] [title]`, `/fork` | Continúa en una copia del chat, hasta el turno `n` | T P |
| `/search [--all] <text>` | Busca en los chats anteriores de este proyecto, o de todos | T P S |
| `/export [file] [md\|json]` | Escribe el chat en un archivo de la carpeta actual | T P S |
| `/copy [<n> \| code]` | Copia la última respuesta, una anterior, o el último bloque de código | T P |
| `/undo` | [Deshace](go-back.md) el último turno y sus ediciones | T P |
| `/redo` | Recupera lo que deshiciste | T P |
| `/retry [--yes]` | Reemplaza la última respuesta. `--yes` omite la pregunta cuando hay que restaurar archivos. | T P |
| `/rewind [<n>] [--chat \| --files]` | Vuelve a antes del mensaje `n`: todo, solo el chat, o solo los archivos | T P |
| `/btw <question>` | Pregunta algo que el agente no ve | T P |
| `/attach <path or address>` | [Adjunta](attach.md) algo al siguiente mensaje. `drop <n>` y `clear` lo quitan. | T P |
| `/status` | Muestra el chat, el modelo, el modo y los servidores | T P S |
| `/help [name\|group]` | Muestra los comandos | T P S |
| `/exit`, `/quit` | Sale. En la página, cierra la pestaña. | T P |

`/rewind` también acepta `--is <id>`, `--force <hash>` y `--json`. El programa los usa para asegurarse de que el mensaje y los archivos son los que viste.

## El turno en curso

| Comando | Qué hace | |
|---|---|---|
| `/steer <text>` | [Detiene el paso actual](steer-and-queue.md) y sigue esto ahora | T P |
| `/queue` | Muestra los mensajes que esperan | T P |
| `/stop` | Detiene el turno, igual que Esc | T P |
| `/task [@agent] <what to find>` | Le da una tarea a un [subagente](subagents.md) | T P S |
| `/tasks` | Muestra los subagentes y los comandos en segundo plano | T P S |
| `/tasks stop <n>` | Detiene un comando | T P |
| `/terminal` | Abre una [terminal](terminals.md) debajo del chat | P |

## Modelo y modo

| Comando | Qué hace | |
|---|---|---|
| `/model [id]`, `/models` | [Elige el modelo](models.md) | T P |
| `/effort [off\|low\|medium\|high\|xhigh\|max]` | Cuánto razona el modelo | T P |
| `/thinking` | Muestra u oculta el razonamiento del modelo | T P |
| `/agent [name]` | Cambia a otro [agente tuyo](subagents.md#tu-propio-agente) | T P |
| `/mode [manual\|accept-edits\|plan\|auto]` | Muestra o cambia el [modo](permission-modes.md) | T P |
| `/plan [task]` | Cambia al modo plan y planea la tarea | T P |
| `/permissions [revoke <n>\|all]` | Muestra las reglas, y retira un "always" | T P S |

## Contexto y tokens

| Comando | Qué hace | |
|---|---|---|
| `/context` | Muestra qué tan lleno está el contexto, y con qué | T P S |
| `/compact [focus]` | Reemplaza la parte más vieja del chat con un resumen que conserva `focus` | T P |
| `/usage`, `/cost` | Muestra los tokens usados | T P S |

## El trabajo

| Comando | Qué hace | |
|---|---|---|
| `/diff [staged\|all\|session] [--stat]` | Muestra cambios: sin `git add`, con `git add`, los dos, o los del agente | T P S |
| `/review [base\|A..B\|A...B]` | [Revisa](check-the-work.md#pide-una-revisión) tus cambios | T P S |
| `/security-review [base\|A..B\|A...B]` | Busca vulnerabilidades en ellos | T P S |
| `/trace` | Muestra la evidencia del último turno | T P S |

## Memoria

| Comando | Qué hace | |
|---|---|---|
| `/init [focus]` | Escribe o actualiza [AGENTS.md](memory.md) | T P S |
| `/learn`, `/refine` | Propone lecciones de este chat | T P S |
| `/memory [pending]` | Muestra los archivos de instrucciones, o lo que espera tu aprobación | T P S |
| `/memory approve <n>`, `/memory reject <n>` | Guarda uno, o lo descarta | T P S |

## El mapa de conocimiento

`/knowledge` solo abre [el mapa](knowledge-map.md). Todos estos funcionan en T, P y S, excepto `/knowledge forget`, que necesita a una persona.

| Comando | Qué hace |
|---|---|
| `/knowledge open <name>` | Un elemento y con qué se conecta |
| `/knowledge more <name> <relation>` | El resto de un grupo largo |
| `/knowledge show <name>` | Las líneas que lo forman |
| `/knowledge find [--all] <text>` | Encuentra elementos en este proyecto, o en todos |
| `/knowledge path <a> -> <b>` | Cómo se conectan dos cosas |
| `/knowledge recent <name>` | Qué hicieron con eso los chats anteriores |
| `/knowledge made <name>` | Qué chats lo hicieron |
| `/knowledge chats [--json]` | Los chats, con lo que produjo cada uno |
| `/knowledge me` | Tus proyectos en esta computadora |
| `/knowledge status` | Cantidades, tamaño y última actualización |
| `/knowledge reject <id>` | Quita un nombre que agregó un modelo |
| `/knowledge rebuild [--all]` | Vuelve a armar el mapa. `--all` también quita los nombres del modelo. |
| `/knowledge purge` | Borra ahora lo que ya no es cierto. Si no, se borra a los 90 días. |
| `/knowledge forget <chat> [--notes] [--yes]` | Borra un chat de toda esta computadora. `--notes` borra también sus notas. |

### Notas

`/note` funciona en T y P.

| Comando | Qué hace |
|---|---|
| `/note` | Muestra tus notas y lo que sugiere el modelo |
| `/note <text>` | Guarda una nota sobre el último turno |
| `/note turn <n> <text>` | La guarda en otro turno |
| `/note show <id>` | Muestra una |
| `/note keep <key>` | Muestra una sugerencia y el comando que la guarda |
| `/note drop <id>` | Borra una |

## Equipo

Necesitan [un equipo](team-start.md) y funcionan en T, P y S. En S se rechazan `/team start`, `/team join`, `/team people`, `/team share` y `/card new`, porque solo los puede usar una persona.

| Comando | Qué hace |
|---|---|
| `/team [status]` | Tu papel, lo que espera, las directivas |
| `/team start <address> --plan`, `/team join <address> --plan` | Muestra los pasos para iniciar uno o unirte. La respuesta trae el comando con `--confirm <hash>` que lo hace. |
| `/team people --forge` | Quién puede hacer push a este repositorio |
| `/team sync` | Recibe y envía lo nuevo |
| `/team publish [<chat id>] [--view]` | Publica un registro de trabajo, o solo lo muestra |
| `/team outbox [drop <id>\|all]` | Lo que no se ha enviado, o lo descarta |
| `/team withdraw <packet>` | Retira un registro o un fragmento |
| `/team share note <id>` | Comparte una nota |
| `/team share turn <n> [--from <a> --to <b>]` | Comparte un pasaje de un turno |
| `/team show <id>` | Muestra una directiva |
| `/team mute <id>`, `/team unmute <id>` | Te oculta una directiva, o la vuelve a mostrar |
| `/team allow <id>` | Acepta una directiva que se había retenido |
| `/team distrust <account>`, `/team trust <account>` | Ignora lo que firmó una cuenta, o deja de ignorarlo |
| `/team triage [--evaluate]` | Los chats que quizá tienen tarjeta. `--evaluate` dice qué tan seguido acertaron las suposiciones. |
| `/team triage confirm <repo> <branch\|-> <card>` | Los vincula con una tarjeta |
| `/team triage none <repo> <branch\|->` | Dice que no tienen ninguna |

### Tarjetas y tablero

| Comando | Qué hace |
|---|---|
| `/kanban [repo \| --all] [--json]` | El tablero de este repositorio, de otro, o de todos |
| `/card` | La tarjeta de este chat |
| `/card <n>` | Vincula este chat con la tarjeta `n` |
| `/card unlink [<n>]` | Quita el vínculo |
| `/card pin <n> <lane>` | La fija en `backlog`, `next`, `doing`, `review` o `done` |
| `/card unpin <n>` | La deja moverse otra vez |
| `/card comment <n> <text>` | Escribe un comentario en el issue |
| `/card close <n> [text]` | Cierra el issue |
| `/card new [--from <note>] <title>` | Crea una tarjeta que solo ve el equipo |
| `/card new --forge <title>` | Abre un issue en el repositorio de este proyecto |

### Directivas y palabras

| Comando | Qué hace |
|---|---|
| `/directive new [--team] [--important] <title> \| <body>` | Escribe una directiva para este repositorio, o para todo el equipo |
| `/ontology [--json]` | Muestra las palabras del equipo |
| `/ontology propose <label> [-- <definition>]` | Propone una |
| `/ontology new <label> [-- <definition>]` | Agrega una |
| `/ontology approve <topic\|proposal id>` | Convierte un tema o una propuesta en palabra del equipo |
| `/ontology accept <id>`, `/ontology reject <id>` | Responde a una propuesta |
| `/ontology rename <slug> <label>` | Le cambia el nombre a una |
| `/ontology merge <a> into <b>` | Fusiona dos |
| `/ontology unalias <slug> <other name>` | Le quita otro de sus nombres |
| `/ontology retire <slug>`, `/ontology restore <slug>` | Deja de usar una, o la usa de nuevo |
| `/ontology lock <slug>`, `/ontology unlock <slug>` | La marca como definitiva, o le quita la marca |

Solo un líder puede hacer algo más que proponer.

## Lo que agregaste

| Comando | Qué hace | |
|---|---|---|
| `/mcp` | Muestra los [servidores MCP](mcp.md) | T P S |
| `/mcp reconnect <server>` | Reinicia uno | T P S |
| `/mcp enable <server>`, `/mcp disable <server>` | Enciende o apaga uno en este proyecto | T P S |
| `/mcp login <server>` | Inicia sesión en uno | T P S |
| `/mcp resources <server> [filter]` | Muestra lo que se puede adjuntar de él | T P S |
| `/skills [list]` | Muestra las [skills](skills.md) | T P S |
| `/skills info <name>` | Muestra una | T P S |
| `/skills reload` | Encuentra las que agregaste desde que empezó el chat | T P S |
| `/skill <name> [text]` | Usa una | T P S |
| `/snippet` | Muestra tus [snippets](commands-and-snippets.md) | T P S |
| `/snippet show <name>` | Muestra uno | T P S |
| `/snippet save <name> [--replace] [--description <line>] <text>` | Guarda uno | T P |
| `/snippet delete <name>` | Borra uno | T P |
| `/agents` | Muestra los agentes | T P S |
| `/hooks` | Muestra los [hooks](hooks-and-plugins.md) | T P S |
| `/plugins` | Muestra los plugins | T P S |
| `/tools` | Muestra las herramientas que puede usar el modelo | T P S |
| `/trust` | Abre lo que [espera tu aprobación](project-code.md) | T P |

`/snippet`, `/kanban`, `/team` y `/ontology` imprimen JSON con `--json`.

## La web

| Comando | Qué hace | |
|---|---|---|
| `/web` | Muestra cómo está configurada [la web](web.md) | T P S |
| `/web search <query>`, `/search-web <query>` | Busca | T P S |
| `/web fetch <url> [query]` | Lee una página, o lo que dice sobre `query` | T P S |
| `/web on`, `/web off` | Enciende o apaga la web en este chat | T P S |
| `/web sources` | Los sitios donde puede buscar, y su estado | T P S |
| `/web log [n]` | Las últimas solicitudes | T P S |
| `/web index [clear]` | Las páginas guardadas, o las borra | T P S |
| `/web crawl <minutes>` | Lee páginas enlazadas en segundo plano | T P S |

## El programa

| Comando | Qué hace | |
|---|---|---|
| `/config` | Muestra los ajustes vigentes y los archivos de donde salieron | T P S |
| `/config set <key> <json>` | Cambia [un ajuste](settings.md#desde-la-terminal) | T P |
| `/doctor`, `/debug` | Revisa la configuración de este chat | T P S |
| `/pwd` | Muestra el proyecto y la carpeta actual | T P S |
| `/version` | Muestra la versión | T P S |
