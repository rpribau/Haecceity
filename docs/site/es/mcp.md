# Servidores MCP

Un servidor MCP le da más herramientas al agente: tu gestor de issues, una base de datos, un navegador.

## Agrega uno en la página

Abre **Settings › Connections › Add a server** y elige:

- **From the registry**: busca en la lista pública de servidores y elige uno. Ahí solo se ofrecen servidores que están en una dirección.
- **At an address**: escribe el nombre y la dirección que te dieron.
- **A program on this computer**: escribe el nombre, el programa y sus argumentos.

Haecceity muestra lo que va a escribir y pregunta. Si el servidor necesita una clave, ábrelo en la lista y, en **What it needs to sign in**, haz clic en **Add its value**. Si tiene una página para iniciar sesión, haz clic en **Sign in**.

El servidor arranca en tu siguiente chat.

## Agrega uno desde un shell

```sh
hae mcp add tickets https://mcp.example.com/mcp --header 'Authorization=Bearer {env:TICKETS_TOKEN}'
hae mcp add browser -- npx -y @playwright/mcp@latest
```

El primero es un servidor en una dirección. El segundo es un programa, con su comando después de `--`. `{env:TICKETS_TOKEN}` lee la clave de una variable cuando arranca Haecceity. Una clave escrita directamente se rechaza:

```text
hae: header Authorization: looks like a secret. Write it as a reference, e.g. --header 'Authorization=Bearer {env:TICKETS_TOKEN}' …
```

Para un servidor con página de inicio de sesión, ejecuta `hae mcp login tickets`. Se abre tu navegador. En una computadora sin navegador, agrega `--no-browser` y sigue lo que imprime.

Después pruébalo:

```sh
hae mcp test tickets
```

Un servidor agregado así arranca cuando lo apruebas. Haecceity te pregunta la próxima vez que lo inicies, o con `/trust`.

## Tráelos de otra herramienta

```sh
hae mcp import --dry-run
```

Muestra los servidores de Claude Code, Claude Desktop, Cursor, VS Code, OpenCode y Codex que hay en esta computadora, y no escribe nada. Sin `--dry-run`, pregunta y los copia. Las claves escritas en esos archivos no se copian; te dice qué servidores necesitan una.

## Úsalos

No tienes que llamar a un servidor. El agente ve sus herramientas y las usa cuando vienen al caso. En modo manual pregunta cada vez.

| Quieres | Comando |
|---|---|
| Ver los servidores y su estado | `/mcp` |
| Apagar uno en este proyecto | `/mcp disable tickets` |
| Reiniciar uno | `/mcp reconnect tickets` |
| Adjuntar algo de él | `@tickets:` en tu mensaje |
| Usar un prompt que ofrece | `/tickets:triage` |
| Quitar uno | `hae mcp remove tickets` |

Un prompt que viene de un servidor se te muestra completo antes de llegar al modelo, en todos los modos.

## Cuando no arranca

`hae mcp get tickets --probe` lo inicia, muestra sus herramientas o imprime el error, y lo detiene.

- **Tarda demasiado.** Un servidor tiene 15 segundos. La primera vez, un servidor de `npx` se descarga. Dale más tiempo en **Settings › Connections**, o con `startup_timeout_ms`.
- **No puede leer un archivo o un `.env`.** Un servidor en esta computadora corre dentro del [aislamiento](isolation.md).
- **Pide iniciar sesión.** `/mcp` dice `needs sign-in`. Usa **Sign in** o `/mcp login tickets`.

## Antes de agregar uno

Un servidor en una dirección recibe lo que le manda el agente. Un servidor en tu computadora corre con tu cuenta. Lo que responde un servidor le llega al modelo, y una respuesta maliciosa puede intentar darle órdenes. Agrega solo aquellos en los que confías.

Un proyecto puede traer sus propios servidores. [Esperan tu aprobación](project-code.md).

Tus servidores están en `~/.config/hae/mcp.json`. Las claves no están ahí.
