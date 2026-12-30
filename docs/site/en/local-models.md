# Local models and your own endpoint

## A server on your computer

Start your server, then name the model:

```sh
hae --model ollama/qwen3:8b
```

Haecceity knows four local servers. It sends them no key.

| Name | Program | Address it expects |
|---|---|---|
| `ollama` | Ollama | `http://localhost:11434/v1` |
| `lmstudio` | LM Studio | `http://localhost:1234/v1` |
| `vllm` | vLLM | `http://localhost:8000/v1` |
| `llamacpp` | llama.cpp | `http://localhost:8080/v1` |

To see which ones answer, run `hae setup`, choose **A local server** and then **look**. It asks those four ports on this computer and nothing else.

If your server listens somewhere else, set its address in the page, at **Settings › Providers and keys** (choose the provider, then **Change**), or in your [settings file](settings.md). Keep the `/v1` at the end. It applies the next time Haecceity starts.

```jsonc
{
  "providers": {
    "ollama": { "base_url": "http://127.0.0.1:12000/v1" }
  }
}
```

The model must support tool calls. Without them it can talk, but it cannot read or edit your files.

## Any other OpenAI-compatible server

Give it a name of your own and an address. Requests go to `<base_url>/chat/completions`.

In the page, use **Settings › Providers and keys › Add a provider**: the name, the address, what it talks like (OpenAI or Anthropic) and whether it needs a key. The page shows you the address and asks before it saves. Then add the key on the provider's screen. Chats can use the provider after Haecceity starts again. You can remove it on the same screen, once no saved key and no model uses it.

The same in your settings file:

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

`api_key_env` names the variable that holds the key. You can also run `hae key set acme`. For a server that needs no key, write `"api_key_env": []`. With no `api_key_env` at all, Haecceity sends the key saved for the provider when there is one, and no key when there is none.

Check it before you start a chat:

```text
$ hae doctor
ok    config      valid: /home/ana/.config/hae/hae.jsonc
ok    api key     acme: not needed
ok    models      acme: reachable, 2 models
```

`providers` works only in your own settings file. A project's file cannot add a provider.

## Tell Haecceity about the model

For a model it does not know, Haecceity assumes a window of 128,000 tokens. If the server says the text is too long, Haecceity learns the real size from the error, shortens the chat and tries again. To set it yourself, use **Settings › Models › More › One model's settings** in the page, or your settings file:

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

`think_tags` is for models that write their thinking inside `<think>…</think>` in the answer. Every key is in the [settings reference](config.md#models).

## Slow servers

Haecceity waits up to 5 minutes for an answer to start, and up to 2 minutes between two pieces of it. A large model that loads from disk may need more. Set it in the page, on the provider's screen under **More**, or in your settings file:

```jsonc
{
  "providers": {
    "ollama": { "first_byte_timeout_ms": 900000 }
  }
}
```

On local servers and on NVIDIA, [subagents](subagents.md) run one at a time.
