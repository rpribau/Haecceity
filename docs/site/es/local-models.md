# Modelos locales y tu propio endpoint

## Un servidor en tu computadora

Inicia tu servidor y di qué modelo quieres:

```sh
hae --model ollama/qwen3:8b
```

Haecceity conoce cuatro servidores locales. No les manda ninguna clave.

| Nombre | Programa | Dirección que espera |
|---|---|---|
| `ollama` | Ollama | `http://localhost:11434/v1` |
| `lmstudio` | LM Studio | `http://localhost:1234/v1` |
| `vllm` | vLLM | `http://localhost:8000/v1` |
| `llamacpp` | llama.cpp | `http://localhost:8080/v1` |

Para ver cuáles responden, ejecuta `hae setup`, elige **A local server** y luego **look**. Solo pregunta en esos cuatro puertos de esta computadora.

Si tu servidor escucha en otro lugar, pon su dirección en la página, en **Settings › Providers and keys** (elige el proveedor y luego **Change**), o en tu [archivo de ajustes](settings.md). Conserva el `/v1` del final. Se aplica la próxima vez que inicie Haecceity.

```jsonc
{
  "providers": {
    "ollama": { "base_url": "http://127.0.0.1:12000/v1" }
  }
}
```

El modelo debe poder llamar herramientas. Si no puede, conversa, pero no lee ni edita tus archivos.

## Cualquier otro servidor compatible con OpenAI

Dale un nombre y una dirección. Las solicitudes van a `<base_url>/chat/completions`.

En la página, usa **Settings › Providers and keys › Add a provider**: el nombre, la dirección, cómo habla (OpenAI o Anthropic) y si necesita clave. La página te muestra la dirección y pregunta antes de guardar. Después agrega la clave en la pantalla del proveedor. Los chats pueden usarlo cuando Haecceity arranca otra vez. Lo quitas en la misma pantalla, cuando ninguna clave guardada ni ningún modelo lo usa.

Lo mismo en tu archivo de ajustes:

```jsonc
{
  "providers": {
    "acme": {
      "base_url": "https://llm.acme.example/v1",
      "api_key_env": ["ACME_API_KEY"]
    }
  },
  "model": "acme/qwen3-coder"
}
```

`api_key_env` dice en qué variable está la clave. También puedes ejecutar `hae key set acme`. Si el servidor no necesita clave, escribe `"api_key_env": []`. Si no escribes `api_key_env`, Haecceity manda la clave guardada para ese proveedor cuando la hay, y ninguna cuando no la hay.

Compruébalo antes de empezar un chat:

```text
$ hae doctor
ok    config      valid: /home/ana/.config/hae/hae.jsonc
ok    api key     acme: not needed
ok    models      acme: reachable, 2 models
```

`providers` solo funciona en tu propio archivo de ajustes. El archivo de un proyecto no puede agregar un proveedor.

## Dile a Haecceity cómo es el modelo

Con un modelo que no conoce, Haecceity supone una ventana de 128,000 tokens. Si el servidor dice que el texto es demasiado largo, aprende el tamaño real del error, acorta el chat y lo intenta otra vez. Para ponerlo tú, usa **Settings › Models › More › One model's settings** en la página, o tu archivo de ajustes:

```jsonc
{
  "models": {
    "ollama/qwen3:8b": {
      "context_window": 32768,
      "max_output_tokens": 4096,
      "think_tags": true
    }
  }
}
```

`think_tags` es para los modelos que escriben su razonamiento entre `<think>…</think>` en la respuesta. Todos los valores están en la [referencia de ajustes](config.md#modelos).

## Servidores lentos

Haecceity espera hasta 5 minutos a que empiece una respuesta y hasta 2 minutos entre un trozo y otro. Un modelo grande que se carga del disco puede necesitar más. Ponlo en la página, en la pantalla del proveedor, bajo **More**, o en tu archivo de ajustes:

```jsonc
{
  "providers": {
    "ollama": { "first_byte_timeout_ms": 900000 }
  }
}
```

Con los servidores locales y con NVIDIA, los [subagentes](subagents.md) corren de uno en uno.
