# Subagentes y tus propios agentes

## Encárgale una búsqueda a un subagente

```text
/task where is the total computed
```

Un subagente llamado `explore` busca en el proyecto y entrega un informe. A tu chat llega el informe, no los veinte archivos que tuvo que abrir:

```text
    explore  where is the total computed                                 41s · 16.5k tokens · by you
             12 calls · read 6 files · changed nothing                               ctrl+o report

  The total is computed in src/export.py:4 (total).
```

`explore` solo puede leer, buscar y usar el mapa de conocimiento. Ve el texto de tu encargo y nada más del chat, así que dile qué buscar y dónde.

El modelo también puede iniciar un subagente por su cuenta. A los modelos Nemotron de NVIDIA no se les ofrece `explore`, pero `/task` sí funciona. No se ha medido qué tan seguido lo hacen otros modelos ni si ayuda.

`/tasks` muestra los subagentes de este chat, con su tiempo y sus tokens. Esc los detiene a todos.

## Tu propio agente

En la página: **Settings › Agents and commands › Add an agent**. Es tuyo, en todos los proyectos. Los chats nuevos lo usan; la lista para elegir agente lo muestra después de reiniciar.

Un agente también puede ser un archivo Markdown. Este va en `~/.config/hae/agents/reviewer.md`, o en `.hae/agents/reviewer.md` dentro de un proyecto:

```markdown
---
description: Reviews one file for mistakes. Read-only.
mode: subagent
steps: 20
permission:
  edit: deny
  bash: deny
---
You review the code you are pointed at. Answer in at most 15 lines,
each finding with a path:line reference. Do not change anything.
```

Reinicia Haecceity y llámalo por su nombre:

```text
@reviewer check the error paths of src/export.py
```

`mode` dice dónde se puede usar el agente:

| `mode` | Puedes |
|---|---|
| `subagent` | Llamarlo con `@nombre` o `/task @nombre`. El modelo también puede llamarlo. |
| `primary` | Elegirlo para todo un chat: Tab en la terminal, `/agent <nombre>`, o `hae --agent <nombre>` |
| `all` | Las dos cosas. Es el valor cuando no escribes `mode`. |

El texto que va después del segundo `---` reemplaza las instrucciones propias de Haecceity para ese agente.

| Campo | Significado |
|---|---|
| `description` | Lo que lee el modelo para elegir un agente |
| `model` | Un modelo para este agente. Sin él, usa el del chat. |
| `permission` | Reglas con la misma forma que [las tuyas](permission-rules.md) |
| `steps` | El máximo de pasos en un turno. Sin este campo, un subagente se detiene en 50. |
| `temperature`, `top_p` | Se pasan al modelo |
| `instructions` | Con `false`, no recibe `AGENTS.md` ni archivos parecidos |
| `hidden`, `disable` | Lo saca de las listas, o lo desactiva |

`/agents` muestra los agentes que encontró Haecceity.

## Qué puede hacer un subagente

Un subagente sigue el modo del chat, sus propias reglas y cada `ask` y `deny` del agente que lo llamó. Cuando necesita tu permiso, la pregunta dice su nombre. No puede iniciar otro subagente ni hacerte una pregunta abierta.

De su trabajo solo se guarda un resumen. No puedes retomarlo.

## Límites

Un turno puede iniciar 8 subagentes. Entre todos pueden usar 200,000 tokens, y cada uno puede correr 10 minutos. Al llegar al límite, escribe lo que encontró y termina.

Los subagentes que solo leen corren de tres en tres. Con NVIDIA y con servidores locales corren de uno en uno. Un subagente que puede escribir o ejecutar comandos siempre corre solo.

Estos límites se cambian en tu archivo de ajustes, en [`subagents`](config.md#subagentes).

Estos límites se cambian en **Settings › Agents and commands**. Subir uno te pregunta antes.
