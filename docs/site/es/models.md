# Elegir un modelo

Escribe `/model` en un chat. Muévete con las flechas, cambia el nivel de razonamiento con ← y →, y presiona Enter. En la página, haz clic en el nombre del modelo, debajo del cuadro de mensaje.

Eso cambia el modelo del chat en el que estás. Para cambiarlo en todos los chats nuevos, usa **Settings › Models › Model for new chats** en la página, o escríbelo en tu [archivo de ajustes](settings.md):

```jsonc
{
  "model": "openai/gpt-5.6"
}
```

Para usar un modelo solo esta vez, dilo al abrir:

```sh
hae --model openrouter/qwen/qwen3-coder
```

## Cómo se nombra un modelo

Un modelo se escribe `proveedor/modelo`. Lo que va antes de la primera diagonal es el proveedor; el resto es el nombre que usa ese proveedor.

| Escribes | Proveedor | Modelo |
|---|---|---|
| `openai/gpt-5.6` | OpenAI | `gpt-5.6` |
| `anthropic/claude-sonnet-5-6` | Anthropic | `claude-sonnet-5-6` |
| `openrouter/qwen/qwen3-coder` | OpenRouter | `qwen/qwen3-coder` |
| `ollama/qwen3:8b` | Ollama en tu computadora | `qwen3:8b` |
| `nvidia/nemotron-3-ultra-550b-a55b` | NVIDIA | `nvidia/nemotron-3-ultra-550b-a55b` |

NVIDIA es el proveedor de fábrica. Un nombre que no empieza con un proveedor se le envía a NVIDIA, y `nvidia/<nombre>`, sin nada después, es el modelo propio de NVIDIA con ese nombre. Si no eliges nada, los chats nuevos usan `nvidia/nemotron-3-ultra-550b-a55b`.

`hae models` muestra lo que ofrece tu proveedor. Agrega `--provider` para ver otro:

```sh
hae models --provider openrouter
```

Haecceity no rechaza un nombre que no conoce. Si el nombre está mal, falla cuando envías el primer mensaje.

## Los proveedores

| Nombre | Servicio | Variable de la clave |
|---|---|---|
| `nvidia` | Los modelos que aloja NVIDIA | `NVIDIA_API_KEY` |
| `openai` | OpenAI | `OPENAI_API_KEY` |
| `anthropic` | Anthropic | `ANTHROPIC_API_KEY` |
| `openrouter` | OpenRouter, que reparte tu solicitud entre muchos proveedores | `OPENROUTER_API_KEY` |
| `ollama`, `lmstudio`, `vllm`, `llamacpp` | Un servidor en tu computadora | ninguna |
| `custom`, o el nombre que elijas | Cualquier servidor que hable el formato de chat de OpenAI | la tuya |
| `claude-subscription` | Claude, a través del programa Claude Code de tu computadora | ninguna |

[Dónde va tu clave](keys.md) trata de los primeros cuatro. [Modelos locales](local-models.md) trata de las dos filas siguientes.

Con un servicio real solo se han probado los modelos de NVIDIA. OpenAI, Anthropic, OpenRouter y los servidores locales se probaron con programas que los imitan. Si alguno rechaza algo, [el mensaje](troubleshooting.md) dice qué.

## Razonamiento

Algunos modelos pueden razonar antes de responder. Los niveles dependen del modelo: unos solo tienen `off` y `high`, otros también `low` y `medium`. Cámbialo en la lista de modelos, o escribe:

```text
/effort low
```

`/effort` solo muestra el nivel actual. Un modelo sin ese control responde `<model> has no thinking levels`. Más razonamiento suele significar una respuesta más lenta y más tokens.

`/thinking` muestra u oculta el texto del razonamiento en la terminal. No cambia lo que hace el modelo.

## Imágenes

Un modelo que lee imágenes recibe las que [adjuntas](attach.md). Los demás solo reciben los nombres, y Haecceity te avisa. Si Haecceity se equivoca con un modelo, corrígelo tú:

```jsonc
{
  "models": {
    "ollama/qwen3-vl:8b": { "images": true }
  }
}
```

## Cuando un modelo no está disponible

Pon otros modelos para probar, en orden:

```jsonc
{
  "fallback_models": ["openai/gpt-5.6", "nvidia/nemotron-3-ultra-550b-a55b"]
}
```

Se usan cuando el proveedor dice que el modelo no existe o que lo retiró. Con una clave equivocada no se pasa al siguiente.

## Claude a través de Claude Code (experimental)

El proveedor `claude-subscription` manda cada solicitud a través del programa oficial Claude Code, con la sesión de tu propia cuenta de Claude. Haecceity nunca lee esa sesión.

1. Instala Claude Code y ejecuta `claude auth login`.
2. Elige un modelo: `hae --model claude-subscription/sonnet`. También sirven `opus`, `haiku` y `fable`.

Cada solicitud cuenta para los límites de tu plan. `/usage` muestra lo que Claude Code informa sobre ellos. `/btw` no está disponible con este proveedor.
