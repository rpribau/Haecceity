# Choose a model

Type `/model` in a chat. Move with the arrow keys, change the thinking level with ← and →, and press Enter. In the page, click the name of the model under the message box.

That changes the model of the chat you are in. To change it for every new chat, use **Settings › Models › Model for new chats** in the page, or put it in your [settings file](settings.md):

```jsonc
{
  "model": "openai/gpt-5.6"
}
```

To use a model for one run only, name it on the command line:

```sh
hae --model openrouter/qwen/qwen3-coder
```

## How a model is named

A model is written `provider/model`. The part before the first slash is the provider; the rest is the name that provider uses.

| You write | Provider | Model |
|---|---|---|
| `openai/gpt-5.6` | OpenAI | `gpt-5.6` |
| `anthropic/claude-sonnet-5-6` | Anthropic | `claude-sonnet-5-6` |
| `openrouter/qwen/qwen3-coder` | OpenRouter | `qwen/qwen3-coder` |
| `ollama/qwen3:8b` | Ollama on your computer | `qwen3:8b` |
| `nvidia/nemotron-3-ultra-550b-a55b` | NVIDIA | `nvidia/nemotron-3-ultra-550b-a55b` |

NVIDIA is the default provider. A name that does not start with a provider goes to NVIDIA, and `nvidia/<name>` with nothing more after it is NVIDIA's own model of that name. With nothing set, new chats use `nvidia/nemotron-3-ultra-550b-a55b`.

`hae models` lists what your provider offers. Add `--provider` for another one:

```sh
hae models --provider openrouter
```

Haecceity does not refuse a name it does not know. A wrong name fails when you send the first message.

## The providers

| Name | Service | Key variable |
|---|---|---|
| `nvidia` | NVIDIA's hosted models | `NVIDIA_API_KEY` |
| `openai` | OpenAI | `OPENAI_API_KEY` |
| `anthropic` | Anthropic | `ANTHROPIC_API_KEY` |
| `openrouter` | OpenRouter, which passes your request to many providers | `OPENROUTER_API_KEY` |
| `ollama`, `lmstudio`, `vllm`, `llamacpp` | A server on your own computer | none |
| `custom`, or a name you choose | Any server that speaks OpenAI's chat format | yours |
| `claude-subscription` | Claude through the Claude Code program on your computer | none |

[Where your key goes](keys.md) covers the first four. [Local models](local-models.md) covers the next two rows.

What was tried with a real service: requests to NVIDIA's models. OpenAI, Anthropic, OpenRouter and the local servers were tested against stand-ins that imitate them. If one of them refuses something, [the message](troubleshooting.md) says what.

## Thinking

Some models can think before they answer. The levels on offer depend on the model: some have only `off` and `high`, others also `low` and `medium`. Change it in the model list, or type:

```text
/effort low
```

`/effort` alone shows the level in use. A model with no such control answers `<model> has no thinking levels`. More thinking usually means a slower answer and more tokens.

`/thinking` shows or hides the thinking text in the terminal. It does not change what the model does.

## Pictures

A model that reads pictures gets the ones you [attach](attach.md). Any other model gets only their names, and Haecceity tells you. If Haecceity is wrong about a model, set it yourself:

```jsonc
{
  "models": {
    "ollama/qwen3-vl:8b": { "images": true }
  }
}
```

## When a model is not available

Name other models to try, in order:

```jsonc
{
  "fallback_models": ["openai/gpt-5.6", "nvidia/nemotron-3-ultra-550b-a55b"]
}
```

They are used when the provider says the model does not exist or is retired. A wrong key does not move on to the next model.

## Claude through Claude Code (experimental)

The `claude-subscription` provider sends each request through the official Claude Code program, signed in with your own Claude account. Haecceity never reads that sign-in.

1. Install Claude Code and run `claude auth login`.
2. Choose a model: `hae --model claude-subscription/sonnet`. `opus`, `haiku` and `fable` work too.

Every request counts against your plan's limits. `/usage` shows what Claude Code reports about them. `/btw` is not offered with this provider.
