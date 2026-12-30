# Scripts, CI y editores

## Ejecuta un turno

```sh
hae run "what does this project do"
```

La respuesta sale por la salida estándar. Las notas sobre las herramientas salen por la salida de error:

```text
[tool] read
[tool] edit
[tool] bash
The total was rounded to whole units. It now keeps two decimals, and the tests pass.
[verdict] checked: python3 exited 0
```

`hae run` empieza en modo **auto**: edita y ejecuta comandos sin preguntar. Si no quieres eso, elige otro modo:

```sh
hae run --permission-mode plan "how would you add a date filter to the export"
```

## Cuando algo preguntaría

No hay nadie que responda, así que Haecceity lo rechaza, se lo dice al modelo y continúa:

```text
[permission] rejected external_directory /private/etc/* (use --auto to allow)
```

`--auto` dice que sí a casi todo eso. Aun así rechaza los archivos `.env`, los ajustes de Haecceity y el [código del proyecto](project-code.md) que no has aprobado. Nunca pasa por encima de una regla `deny`.

`--auto` con un repositorio o un prompt en el que no confías significa que el texto de un desconocido puede ejecutar comandos con tu cuenta. Para eso usa un contenedor o un usuario aparte.

## Falla cuando el trabajo no está hecho

```sh
hae run --check "npm test" "fix the failing test in src/parse.ts"
```

Haecceity ejecuta la verificación después del turno. El código de salida le dice a tu script qué pasó:

| Código | Significado |
|---|---|
| 0 | El turno terminó. Con `--check`, la verificación pasó. |
| 1 | El turno falló o no pudo empezar |
| 2 | La línea de comandos está mal escrita |
| 3 | Haecceity detuvo un turno que se repetía sin avanzar |
| 4 | La verificación falló |

Sin `--check`, el código 0 solo significa que el turno terminó. No dice nada del resultado.

Si una señal termina `hae`, el código es 128 más el número de la señal.

## En CI

Pasa la clave como variable y los ajustes como texto:

```sh
export OPENAI_API_KEY="$CI_OPENAI_KEY"
export HAE_CONFIG_CONTENT='{"model":"openai/gpt-5.6"}'
hae run --check "npm test" "$PROMPT"
```

Aquí la verificación propia del proyecto no cuenta hasta que la apruebas. Por eso, declárala con `--check`.

## Lee los eventos

`--format json` imprime un objeto JSON por línea:

```text
{"type":"session_started","protocol_version":5,"session_id":"ses_00006b34203bc3da0182","agent":"build","model":"gpt-5.6",…}
{"type":"turn_started"}
{"type":"text_delta","text":"This project exports invoices to CSV."}
{"type":"turn_finished","reason":{"type":"completed"}}
```

En versiones posteriores pueden aparecer tipos de evento nuevos. Ignora los que no conozcas.

## Comandos con diagonal desde un script

Casi todos funcionan también aquí, y no necesitan un modelo:

```sh
hae run "/permissions"
hae run "/kanban --all"
```

`hae commands` los muestra. Funcionan los que tienen `run` en la tercera columna.

## En un editor

`hae acp` habla el [Agent Client Protocol](https://agentclientprotocol.com/), así que un editor compatible puede servir de interfaz. Para Zed, agrega esto a su `settings.json`:

```json
{
  "agent_servers": {
    "Haecceity": { "type": "custom", "command": "hae", "args": ["acp"], "env": {} }
  }
}
```

Las preguntas las respondes en el editor. El código que trae un proyecto se aprueba en `hae` o en la página. Esto no se ha probado en Zed.
