# Haecceity en tu terminal

```sh
cd billing
hae
```

Escribe un mensaje y presiona Enter. Con el mensaje vacío, `?` muestra todas las teclas.

```text
  billing
  main · last session today

  hae knows 20 things here: 5 files and 0 sessions. /knowledge opens them.

▌ Ask · / commands · @ files or subagents · ? keys
  manual · demo · high                                                                         hae
```

La última línea muestra el [modo](permission-modes.md), el modelo, el nivel de razonamiento y, más adelante, el resultado del último turno. El programa muchas veces dice "session" donde esta documentación dice "chat". Es lo mismo.

## Teclas

| Tecla | Qué hace |
|---|---|
| Enter | Envía. Mientras el agente trabaja, pone el mensaje en la cola. |
| Shift+Enter, Alt+Enter, Ctrl+J | Línea nueva |
| Ctrl+S | [Steer](steer-and-queue.md): el agente sigue el mensaje ahora |
| Esc | Detiene el turno, o sale de una pantalla |
| Esc dos veces | [Vuelve atrás](go-back.md), a un mensaje anterior |
| Shift+Tab | Siguiente modo |
| Tab | Siguiente [agente tuyo](subagents.md#tu-propio-agente). Cuando algo te espera, pasa las teclas a la pregunta. |
| Ctrl+T | Enciende o apaga el razonamiento |
| Ctrl+O | Abre o cierra los detalles de un turno |
| Ctrl+G | La evidencia detrás del [resultado](check-the-work.md) del último turno |
| Page Up, Page Down | Desplazarse |
| `[` y `]` | Turno anterior y siguiente, con el mensaje vacío |
| Ctrl+C | Borra el mensaje. Si está vacío, sale. |
| Ctrl+D | Sale |

Algunas terminales no distinguen Shift+Enter. Ctrl+J funciona en todas.

Puedes cambiar casi todas las teclas en la página, en **Settings › Terminal**, o en tu [archivo de ajustes](config.md#tui). Esto le quita a Tab el cambio de agente y pasa steer a F5:

```jsonc
{
  "tui": {
    "keybinds": { "agent_cycle": "none", "input_steer": "f5" }
  }
}
```

Esc, Ctrl+C y Ctrl+D funcionan siempre.

## Otras formas de abrirlo

| Comando | Qué hace |
|---|---|
| `hae --continue` | Abre el chat más reciente de este proyecto |
| `hae --session <id>` | Abre un chat por su id |
| `hae --model <provider/model>` | Usa otro modelo esta vez |
| `hae --permission-mode plan` | Empieza en otro modo |

## Colores, movimiento y mouse

Están en **Settings › Terminal** en la página, o en el archivo de ajustes, dentro de `tui`:

- `"theme"`: `"auto"`, `"dark"` o `"light"`
- `"motion": "reduced"`: menos movimiento en la pantalla
- `"ascii": true`: caracteres básicos, para terminales que dibujan mal los recuadros
- `"mouse": false`: tu terminal vuelve a seleccionar texto con el mouse. A cambio, la rueda deja de desplazar el chat.

## Con un lector de pantalla

```sh
HAE_SCREEN_READER=1 hae
```

O déjalo fijo con `"tui": { "screen_reader": true }`. Cada línea empieza entonces con una palabra que dice qué es, y en la pantalla nada cambia si no pasó algo:

```text
You: fix the rounding of the total
read src/export.py: ok
edit src/export.py: ok, 1 lines added, 1 removed
ran python3 -m unittest -q: ok
Answer: The total was rounded to whole units. It now keeps two decimals, and the tests pass.
Checked: python3 exited 0
Status: manual, demo, high
> Ready. Type a message and press Enter.
```

Una pregunta es una sola línea que termina con sus opciones. Presiona Tab y luego el número:

```text
Question: edit "src/export.py"? Choices: 1 once, 2 always, 3 no.
```

Nadie ha usado todavía este modo con VoiceOver ni con NVDA. Las listas de `/model`, `/trust` y `/knowledge` siguen usando columnas.
