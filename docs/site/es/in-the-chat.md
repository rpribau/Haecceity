# Copiar, contexto y preguntas aparte

## Copia una respuesta

```text
/copy
```

Pone la última respuesta en tu portapapeles, en Markdown. `/copy 2` copia la anterior, y `/copy code` el último bloque de código.

En la terminal, el texto pasa por tu programa de terminal, y eso funciona también por ssh. Haecceity no puede saber si la terminal lo aceptó. Si al pegar no sale nada, usa `/export`. Con más de unos 55,000 bytes se niega y te dice lo mismo.

## Pregunta algo aparte

```text
/btw which test covers this
```

El modelo responde a partir del chat mientras el agente sigue trabajando:

```text
    aside    which test covers this
             tests/test_export.py, in test_export_keeps_cents.
             8,260 tokens · the agent does not see this
```

La respuesta no se guarda y el agente nunca la ve. No tiene herramientas, así que solo puede usar lo que ya está en el chat. Gasta tokens que `/usage` no cuenta. No está disponible con `claude-subscription`.

## Mira qué llena el contexto

Un modelo puede leer una cantidad limitada de texto a la vez: su ventana de contexto. Todo lo que hay en el chat ocupa una parte.

```text
  /context

    note     context: 8260 / 128000 tokens (6%)
             by part (estimated: characters / 4, so the parts do not add up to the line above):
               system prompt               1,246
                 of it: knowledge map         99
               tools (16)                  5,774
               your messages                   7
               answers and thinking           50
               tool results                  153
```

Cuando está casi llena, Haecceity reemplaza la parte más vieja del chat con un resumen y continúa. También puedes hacerlo tú y decir qué debe conservar:

```text
/compact keep the decision about the date format
```

Para un tema nuevo conviene un chat nuevo: `/new`.

## Mira qué está corriendo

`/tasks` muestra los subagentes del chat y los comandos que quedaron corriendo. `/tasks stop 1` detiene el primer comando.

## Mira los tokens

```text
  /usage

    note     session: 32800 in, 240 out (0 reasoning), 33040 total
             last step: 8200 in, 60 out (0 reasoning), 8260 total
             context: 8260 / 128000 tokens (6%)
             cost not available (no price table for the provider yet)
```

Haecceity no conoce los precios. Consulta el costo en el sitio de tu proveedor.

Todos los comandos están en la [lista de comandos con diagonal](slash-commands.md).
