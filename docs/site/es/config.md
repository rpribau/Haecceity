# Referencia del archivo de ajustes

Van en `~/.config/hae/hae.jsonc`. Un nombre con puntos es un objeto dentro de otro: `web.log` es

```jsonc
{ "web": { "log": false } }
```

Una **†** quiere decir que el cambio se aplica la próxima vez que arranque Haecceity. Los demás se aplican al siguiente chat.

**Proyecto** dice si [un proyecto](settings.md#ajustes-de-un-proyecto) puede ponerlo en su propio archivo:

- **sí**
- **más estricto**: solo para hacerlo más estricto
- **aprobación**: solo después de que [lo apruebes](project-code.md)
- **no**

Un tiempo que termina en `_ms` está en milisegundos. Una raya quiere decir que no hay valor hasta que pongas uno. Esta lista se verifica contra el programa.

## Modelos

`<model>` se escribe como lo eliges, por ejemplo `openai/gpt-5.6`. Sin un valor, Haecceity usa lo que sabe del modelo.

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `version` | `1` | El formato del archivo. No lo pongas. | sí |
| `model` | `"nvidia/nemotron-3-ultra-550b-a55b"` | El modelo de los chats nuevos | sí |
| `fallback_models` | `[]` | Hasta 8 modelos para probar cuando ese no está disponible | sí |
| `ui.favorite_models` | `[]` | Los modelos que marcaste con una estrella | no |
| `default_agent` | `"build"` | El agente con el que empiezan los chats nuevos | no |
| `models.<model>.context_window` | — | Cuántos tokens puede leer a la vez | sí |
| `models.<model>.max_output_tokens` | — | El máximo de tokens de una respuesta, con el razonamiento | sí |
| `models.<model>.temperature` | — | De 0 a 2. Más alto, más variado. | sí |
| `models.<model>.top_p` | — | De 0 a 1. Otra forma de limitar la variedad. | sí |
| `models.<model>.top_k` | — | Elige entre las `k` palabras más probables | sí |
| `models.<model>.enable_thinking` | — | Si razona antes de responder | sí |
| `models.<model>.reasoning_budget` | — | El máximo de tokens para razonar, en los modelos que lo aceptan | sí |
| `models.<model>.reasoning` | — | Cómo se le pide razonar: `none`, `nemotron`, `toggle`, `effort`, `openrouter` o `anthropic` | sí |
| `models.<model>.think_tags` | — | Escribe su razonamiento entre marcas `<think>` en la respuesta | sí |
| `models.<model>.preserve_reasoning_in_history` | — | Le vuelve a mandar su razonamiento anterior | sí |
| `models.<model>.parallel_tool_calls` | — | Le permite llamar varias herramientas a la vez | sí |
| `models.<model>.images` | — | Si lee imágenes | sí |
| `models.<model>.prompt_addendum` | — | Texto que se agrega a las instrucciones solo para este modelo | sí |
| `models.<model>.options` | — | Campos que se agregan tal cual a cada solicitud | no |

## Proveedores

`provider` es NVIDIA. Sus tiempos de espera e intentos también valen para los demás, salvo que tengan los suyos. Hay ejemplos en [Elige un modelo](models.md).

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `provider.base_url` † | `"https://integrate.api.nvidia.com/v1"` | La dirección | no |
| `provider.dialect` † | `"openai_chat"` | Cómo se comunica: `openai_chat` o `anthropic_messages` | no |
| `provider.api_key` | — | La clave, como `"{env:NOMBRE}"`. Es mejor [guardarla](keys.md). | no |
| `provider.api_key_env` | `["NVIDIA_API_KEY"]` | Las variables donde se busca la clave | no |
| `provider.env_file` | — | Un archivo `.env` donde también se buscan esas variables | no |
| `provider.headers` † | `{}` | Encabezados que se agregan a cada solicitud | no |
| `provider.connect_timeout_ms` † | `10000` | La espera para conectar | no |
| `provider.first_byte_timeout_ms` † | `300000` | La espera para que empiece la respuesta | no |
| `provider.stream_idle_timeout_ms` † | `120000` | La pausa más larga dentro de una respuesta | no |
| `provider.max_retries` | `5` | Cuántas veces se repite una solicitud que falló | no |
| `provider.requests_per_minute` † | `30` | El máximo de solicitudes por minuto. `0` es sin límite. | no |
| `provider.settings` † | `{}` | Ajustes que solo usan algunas formas de comunicarse | no |
| `providers.<provider>.base_url` † | — | La dirección de otro proveedor, o de uno que agregas | no |
| `providers.<provider>.dialect` † | — | Como en `provider` | no |
| `providers.<provider>.api_key` | — | Como en `provider` | no |
| `providers.<provider>.api_key_env` | — | Como en `provider`. `[]` quiere decir que no necesita clave. Si no está, un proveedor tuyo usa la clave guardada para él, cuando la hay. | no |
| `providers.<provider>.headers` † | — | Como en `provider` | no |
| `providers.<provider>.connect_timeout_ms` † | — | Como en `provider` | no |
| `providers.<provider>.first_byte_timeout_ms` † | — | Como en `provider` | no |
| `providers.<provider>.stream_idle_timeout_ms` † | — | Como en `provider` | no |
| `providers.<provider>.requests_per_minute` † | — | Como en `provider`. Sin límite si no lo pones. | no |
| `providers.<provider>.settings` † | — | Como en `provider` | no |

## Permisos y seguridad

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `tui.permission_mode` | `"manual"` | El [modo](permission-modes.md) de los chats nuevos: `manual`, `accept-edits`, `plan` o `auto` | no |
| `permission` | — | Tus [reglas](permission-rules.md) | más estricto |
| `isolation.children` † | `"on"` | `"off"` apaga el [aislamiento](isolation.md) | no |
| `isolation.outside` † | `[]` | Programas que corren fuera de él, como `"mcp:github"` | no |
| `terminal.enabled` | `true` | Las [terminales](terminals.md) de la página | no |
| `folders.browse` | `true` | El selector de carpetas de la página en un navegador: muestra los nombres de tus carpetas y abre una como proyecto | no |
| `update.check` | `true` | Le pregunta a GitHub una vez al día si hay [una versión nueva](updating.md) | no |
| `extensions.project` | `true` | `false` ignora todos los comandos, agentes, skills, hooks y plugins de los proyectos | no |

## Verificación

Se explican en [Revisa qué hizo un turno](check-the-work.md).

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `verify.command` | — | El comando que debe pasar cuando termina un turno | aprobación |
| `verify.timeout_ms` | `300000` | Cuánto puede tardar | sí |
| `verify.protected` | `[]` | Archivos que un turno no debería cambiar | más estricto |
| `verify.deliverables` | `[]` | Archivos que deben existir cuando termina un turno | más estricto |
| `verify.ignore` | `[]` | Carpetas cuyos cambios no cuentan | no |
| `verify.remind` | `false` | Le recuerda al modelo que verifique, una vez por turno | no |
| `verify.strict` | `false` | `hae run` también falla cuando nada se verificó | no |
| `verify.report` | `true` | Dice el resultado de cada turno | no |
| `verify.trace` | `true` | Guarda la evidencia de cada chat | no |

## Agentes y comandos

También puedes escribir [un agente](subagents.md#tu-propio-agente) o [un comando](commands-and-snippets.md) como archivo.

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `agent.<name>.description` | — | Para qué es | sí |
| `agent.<name>.mode` | `"all"` | `primary`, `subagent` o `all` | sí |
| `agent.<name>.model` | — | Su modelo. Si no, el del chat. | sí |
| `agent.<name>.prompt` | — | Sus instrucciones | sí |
| `agent.<name>.permission` | — | Sus reglas | más estricto |
| `agent.<name>.steps` | — | El máximo de pasos en un turno | sí |
| `agent.<name>.temperature` | — | Como en un modelo | sí |
| `agent.<name>.top_p` | — | Como en un modelo | sí |
| `agent.<name>.enable_thinking` | — | Como en un modelo | sí |
| `agent.<name>.parallel_tool_calls` | — | Como en un modelo | sí |
| `agent.<name>.instructions` | `true` | `false` deja fuera `AGENTS.md` y similares | sí |
| `agent.<name>.hidden` | `false` | Lo deja fuera de las listas | sí |
| `agent.<name>.disable` | `false` | Lo apaga | sí |
| `command.<name>.template` | — | El texto del comando | aprobación |
| `command.<name>.description` | — | Lo que dice la lista sobre él | aprobación |
| `command.<name>.agent` | — | El agente que lo ejecuta | aprobación |
| `command.<name>.model` | — | El modelo que lo ejecuta | aprobación |

## Subagentes

Un valor fuera de sus límites se cambia por el más cercano, con un aviso.

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `subagents.explore` | `"auto"` | Cuándo se le ofrece `explore` al modelo: `on`, `off` o `auto`, que no lo ofrece a los modelos Nemotron de NVIDIA | no |
| `subagents.parallel` | `3` | Cuántos que solo leen corren a la vez, hasta 8 | no |
| `subagents.parallel_by_provider` | — | Lo mismo para cada proveedor. Es 1 para `nvidia`, `ollama`, `lmstudio`, `llamacpp` y `vllm`. | no |
| `subagents.batch` | `false` | Permite que el modelo pida varios en una llamada | no |
| `subagents.per_turn` | `8` | El máximo en un turno, hasta 32 | no |
| `subagents.tokens_per_turn` | `200000` | El máximo de tokens de todos en un turno. `0` es sin límite. | no |
| `subagents.seconds` | `600` | El tiempo máximo de uno. `0` es sin límite. | no |
| `subagents.result_bytes` | `8192` | Qué tan largo puede ser un informe | no |

## Servidores MCP

[Conecta servidores MCP](mcp.md) enseña a agregar uno sin tocar el archivo.

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `mcp.<name>.type` | — | `local` para un programa, `remote` para una dirección | aprobación |
| `mcp.<name>.command` | — | El programa y sus argumentos, como lista | aprobación |
| `mcp.<name>.cwd` | — | La carpeta donde empieza | aprobación |
| `mcp.<name>.environment` | `{}` | Sus variables | aprobación |
| `mcp.<name>.url` | — | La dirección | aprobación |
| `mcp.<name>.headers` | `{}` | Encabezados de cada solicitud | aprobación |
| `mcp.<name>.enabled` | `true` | `false` lo apaga | aprobación |
| `mcp.<name>.startup_timeout_ms` | `15000` | La espera para que arranque | aprobación |
| `mcp.<name>.tool_timeout_ms` | `120000` | La espera de una llamada | aprobación |
| `mcp.<name>.timeout_ms` | — | Nombre anterior de las dos esperas | aprobación |
| `mcp.<name>.max_output_chars` | — | El resultado más largo | aprobación |
| `mcp.<name>.required` | `false` | El turno se detiene si no arranca | aprobación |
| `mcp.<name>.include` | `[]` | Solo estas herramientas, con `*` como comodín | aprobación |
| `mcp.<name>.exclude` | `[]` | Estas herramientas no | aprobación |
| `mcp.<name>.prompts` | `true` | Ofrece sus prompts como comandos | más estricto |
| `mcp.<name>.resources` | `true` | Ofrece lo que se puede adjuntar de él | más estricto |
| `mcp.<name>.oauth.client_id` | — | La app que registraste en el servidor | aprobación |
| `mcp.<name>.oauth.client_metadata_url` | — | La dirección de la descripción de tu app | aprobación |
| `mcp.<name>.oauth.callback_port` | — | El puerto al que regresa el navegador | aprobación |
| `mcp.<name>.oauth.scope` | — | Los permisos que se piden | aprobación |
| `mcp_catalog.enabled` | `true` | Permite que la página busque en la lista pública de servidores | no |
| `mcp_catalog.url` | — | Otra lista | no |

## Hooks, skills y plugins

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `hooks.<name>.event` | — | `session_start`, `pre_tool`, `post_tool` o `turn_end`. [Obligatorio](hooks-and-plugins.md). | aprobación |
| `hooks.<name>.command` | — | Lo que ejecuta. Obligatorio. | aprobación |
| `hooks.<name>.tools` | — | Solo para estas herramientas. Si no, para todas. | aprobación |
| `hooks.<name>.timeout_ms` | `60000` | Cuánto puede tardar | aprobación |
| `hooks.<name>.enabled` | `true` | `false` lo apaga | aprobación |
| `skills.paths` | `[]` | Más carpetas con [skills](skills.md) | sí |
| `plugins.paths` | `[]` | Más carpetas que son plugins | sí |
| `plugins.disabled` | `[]` | Plugins que no se cargan | sí |

## Ayudas de código

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `lsp.enabled` | `false` | [Revisa el código](hooks-and-plugins.md#errores-de-tu-compilador) después de cada edición | más estricto |
| `lsp.wait_ms` | `5000` | La espera más larga después de una edición | sí |
| `lsp.servers.<name>.enabled` | `true` | `false` apaga uno | aprobación |
| `lsp.servers.<name>.command` | — | El programa, para un servidor que agregas | aprobación |
| `lsp.servers.<name>.extensions` | — | Los tipos de archivo que lee, como `["zig"]` | aprobación |
| `lsp.servers.<name>.env` | `{}` | Sus variables | aprobación |
| `lsp.servers.<name>.initialization` | — | Lo que se le manda al arrancar | aprobación |

## Web

Se explica en [Busca en la web](web.md).

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `web.enabled` † | `true` | La web | más estricto |
| `web.allow_domains` † | `[]` | Solo estos sitios. Vacío es cualquiera. | no |
| `web.deny_domains` † | `[]` | Nunca estos sitios | más estricto |
| `web.sources.<site>.enabled` † | `true` | Si busca ahí. `/web sources` da los nombres. | más estricto |
| `web.sources.<site>.key_env` | — | La variable con una clave para ese sitio | no |
| `web.limits.searches_per_turn` † | `8` | Búsquedas en un turno | más estricto |
| `web.limits.searches_per_session` † | `200` | Búsquedas en un chat | más estricto |
| `web.limits.fetches_per_turn` † | `30` | Páginas leídas en un turno | más estricto |
| `web.fetch.timeout_s` † | `30` | La espera de una página, en segundos | más estricto |
| `web.cache.max_mb` † | `500` | El espacio para respuestas recientes | no |
| `web.index.record` † | `true` | Guarda las páginas que leyó | más estricto |
| `web.index.max_gb` † | `2` | El espacio para ellas | no |
| `web.crawl.background` † | `false` | Lee por su cuenta las páginas enlazadas | no |
| `web.crawl.pages_per_day` † | `2000` | El máximo de páginas al día | no |
| `web.crawl.pages_per_host_per_day` † | `200` | El máximo de un mismo sitio | no |
| `web.server.url` † | — | Un servidor de búsqueda propio. Recibe todas las preguntas. | no |
| `web.server.key_env` | — | La variable con su clave | no |
| `web.log` † | `true` | Guarda una lista de las solicitudes | no |
| `web.lang` † | — | El idioma de Wikipedia, como `es`. Si no, el de tu sistema. | no |

## Contexto y memoria

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `instructions` | `[]` | Más archivos que se mandan con cada mensaje | sí |
| `compaction.auto` | `true` | Resume la parte más vieja del chat cuando el contexto está casi lleno | sí |
| `compaction.prune` | `false` | Quita resultados viejos de herramientas | sí |
| `compaction.reserved_tokens` | — | El espacio que se deja libre | sí |
| `tool_output.max_lines` | `2000` | Las líneas de un resultado que recibe el modelo | sí |
| `tool_output.max_bytes` | `51200` | Los bytes | sí |
| `learn.ledger` | `true` | Cuenta lo que salió mal, en esta computadora | sí |

## Mapa de conocimiento

Se explica en [El mapa de conocimiento](knowledge-map.md). Un proyecto solo puede dejar más cosas fuera.

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `knowledge.enabled` | `true` | El mapa | no |
| `knowledge.map_tokens` | `600` | El resumen al empezar un chat. `0` también quita la herramienta. | no |
| `knowledge.retrieve_tokens` | `400` | Lo que se agrega a tu mensaje sobre las cosas que nombra. `0` lo apaga. | no |
| `knowledge.hint` | `true` | Le señala el mapa al modelo cuando busca un nombre | no |
| `knowledge.tool_max_chars` | `6000` | La respuesta más larga del mapa | no |
| `knowledge.languages` | — | Los lenguajes que lee. Todos si no lo pones. | más estricto |
| `knowledge.exclude` | `[]` | Carpetas que se dejan fuera, como `"fixtures/**"` | más estricto |
| `knowledge.git` | `true` | Lee los últimos 500 commits | más estricto |
| `knowledge.max_files` | `20000` | El máximo de archivos | no |
| `knowledge.max_file_bytes` | `1048576` | El archivo más grande que lee | no |
| `knowledge.max_nodes` | `200000` | El máximo de cosas en el mapa | no |
| `knowledge.model.mode` | `"turn_end"` | `off` detiene [los nombres que agrega un modelo](knowledge-map.md#los-nombres-que-agrega-un-modelo) | no |
| `knowledge.model.model` | — | El modelo que los agrega. Si no, el del chat. | no |
| `knowledge.model.max_tokens_per_turn` | `4000` | Lo que puede gastar en un turno | no |
| `knowledge.model.max_tokens_per_session` | `60000` | Lo que puede gastar en un chat | no |
| `knowledge.chats.enabled` | `true` | Los chats anteriores en el mapa | no |
| `knowledge.chats.turn_chars` | `1200` | Cuánto se guarda ahí de un turno | no |
| `knowledge.chats.long_chats` | `200` | Cuántos chats recientes guardan tanto | no |
| `knowledge.chats.retrieve` | `true` | Dice qué chat cambió un archivo por última vez | no |
| `knowledge.chats.retain_days` | `0` | Vacía ahí el texto de los chats más viejos. `0` nunca lo hace. | no |

## Equipo

Se explica en [Trabaja en equipo](team-work.md).

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `team.repository` | — | La dirección del repositorio del equipo | no |
| `team.publish` | `"ask"` | Al terminar un chat: `ask`, `auto` u `off` | no |
| `team.level` | `"work"` | `notes` también publica los textos de las notas del modelo | no |
| `team.chats.share` | `"off"` | Lo que puedes compartir de un chat: `off`, `notes` o `excerpts` | no |
| `team.redact` | — | Archivos que nunca se nombran. De fábrica, los `.env` y los que parecen secretos o claves. | no |
| `team.redact_labels` | `[]` | Palabras que se quitan de títulos y etiquetas | no |
| `team.sync_minutes` | `10` | Minutos entre dos sincronizaciones | no |
| `team.idle_minutes` | `30` | Minutos sin mensajes que dan por terminado un chat | no |
| `team.directives_tokens` | `400` | El espacio de las directivas en las instrucciones | no |
| `team.directives_unattended` | `false` | También las usa en `hae run` | no |
| `team.stalled_days` | `7` | Días sin novedades que marcan una tarjeta como detenida | no |
| `team.detail_days` | `90` | Días que los archivos y funciones de un registro se quedan en tu computadora | no |
| `team.max_clone_mib` | `512` | El repositorio de equipo más grande que descarga | no |
| `team.max_packets_per_day` | `100` | El máximo de registros que acepta de una persona en un día | no |
| `team.board_write` | `false` | No tiene efecto en esta versión | no |
| `forge.<host>.kind` | — | `gitea` para un Gitea, `github` para un GitHub Enterprise | no |
| `forge.<host>.client_id` | — | La [app](team-gitea.md) registrada ahí para Haecceity | no |
| `forge.<host>.token_env` | — | La variable con un token tuyo | no |
| `forge.<host>.allow_private` | `false` | Está en tu propia red | no |
| `forge.<host>.ca_file` | — | El certificado de tu propia autoridad | no |
| `forge.<host>.tenant` | — | No tiene efecto en esta versión | no |

## tui

El aspecto de [la terminal](terminal-ui.md).

| Ajuste | Valor de fábrica | Qué hace | Proyecto |
|---|---|---|---|
| `tui.theme` † | `"auto"` | `dark`, `light` o `auto` | sí |
| `tui.ascii` † | — | Caracteres simples. De fábrica, solo donde el sistema los necesita. | sí |
| `tui.motion` † | `"full"` | `reduced` para menos movimiento | sí |
| `tui.screen_reader` † | `false` | Salida para un [lector de pantalla](terminal-ui.md#con-un-lector-de-pantalla) | sí |
| `tui.show_thinking` † | `true` | Muestra el razonamiento del modelo | sí |
| `tui.keybinds` † | `{}` | Tus propias [teclas](terminal-ui.md#teclas) | no |
| `tui.mouse` † | `true` | La rueda del mouse desplaza el chat | sí |
