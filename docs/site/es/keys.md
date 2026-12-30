# Dónde va tu clave

Guarda la clave una vez:

```sh
hae key set openai
```

Te la pide y no muestra lo que escribes. En la página, usa **Settings › Providers and keys › Set up a model**.

La clave queda en `~/.local/share/hae/model-keys/keys.json`. Solo tu cuenta puede leer ese archivo. No está cifrado.

## Dónde conseguir una

| Proveedor | Dónde se crean las claves |
|---|---|
| NVIDIA | build.nvidia.com, en API keys |
| OpenAI | platform.openai.com, en API keys |
| Anthropic | console.anthropic.com, en API keys |
| OpenRouter | openrouter.ai, en Keys |

## Usa una variable

Si tu shell ya exporta la clave, no tienes que hacer nada:

```sh
export OPENAI_API_KEY=<your key>
hae --model openai/gpt-5.6
```

Una variable gana sobre la clave guardada. En macOS, un comando que ejecuta el agente puede leer el entorno de `hae` y, con él, una clave que exportaste. Una clave guardada está cerrada para esos comandos mientras el [aislamiento](isolation.md) está encendido.

## Verla, cambiarla, quitarla

```text
$ hae key list
anthropic            none
nvidia               none
openai               key file, saved 2026-12-29
openrouter           none
key file: ~/.local/share/hae/model-keys/keys.json
```

`hae key list` dice de dónde sale cada clave y nunca imprime ninguna. Con `hae key set openai` otra vez, la reemplazas. Con `hae key remove openai`, la quitas. Después de reemplazar una clave, revoca la anterior en el sitio del proveedor.

## En un script

Manda la clave por la entrada estándar:

```sh
printf %s "$KEY" | hae key set openai
```

Una clave escrita como argumento se rechaza, porque quedaría en el historial de tu shell:

```text
$ hae key set openai sk-…
hae: a key is never given as an argument; what you typed is now in your shell's history: revoke that key
```

## Qué hace Haecceity con ella

- Solo la manda a la dirección para la que se guardó. Si cambia la dirección del proveedor en tus ajustes, la clave guardada no se usa hasta que la guardes de nuevo.
- Una clave que viene de una variable nunca se manda a una dirección puesta desde la página de ajustes, ni en este arranque ni en los siguientes. Guarda una clave para esa dirección. Para volver a confiar en esas direcciones, borra la carpeta `page-addresses` que está junto a tu archivo de ajustes.
- No manda una clave por `http` sin cifrar a otra computadora.
- Quita las variables con claves del entorno de cada comando, hook y servidor que inicia.
- Un proyecto no puede definir un proveedor ni leer una variable con clave desde sus propios ajustes. Un repositorio que clonas no puede elegir a dónde va tu clave.

No escribas una clave dentro de `hae.jsonc`. Funciona, pero entonces el agente ya no puede leer ni editar ese archivo por ti, y un respaldo o una carpeta de dotfiles compartida se llevaría la clave. Si tienes que ponerla ahí, pon el nombre de la variable: `"api_key": "{env:MY_KEY}"`.

El archivo de claves queda sin cifrar en cualquier respaldo de tu carpeta personal. Deja `~/.local/share/hae/model-keys/` fuera de los programas que sincronizan archivos.
