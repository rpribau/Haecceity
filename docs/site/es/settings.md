# Cambiar un ajuste

Abre **Settings** en la página. Cada fila dice qué hace y tiene su propio control. **Find a setting** busca por nombre o por significado.

<!-- figure: el lugar Settings con la lista de secciones y una sección abierta -->

La mayoría de los cambios se guarda al momento y se aplica al siguiente chat. La fila te dice si el chat abierto conserva el valor anterior, o si hay que reiniciar Haecceity. **Reset** regresa al valor de fábrica.

Un cambio que vuelve menos cuidadoso a Haecceity, o que envía más datos a algún lado, pregunta antes.

**Isolation** tiene dos interruptores para lo que puede hacer la página misma: **Terminals in the page** y **Folders in the page**, que deja a un navegador [mostrar los nombres de tus carpetas](projects.md#elige-una-carpeta-en-un-navegador) y abrir una como proyecto. Con cualquiera de los dos apagado, un navegador solo puede abrir carpetas que ya tienen chats.

**About**, la última sección, tiene la versión que usas, las [actualizaciones](updating.md) y el interruptor **Tell me when a new version is out**.

**Recent changes**, en la primera sección, muestra qué se cambió, cuándo y desde dónde, con **Undo**.

## El archivo

La página escribe en `~/.config/hae/hae.jsonc`. Tú también puedes editarlo. Es JSON con comentarios:

```jsonc
{
  "model": "openai/gpt-5.6",
  "permission": { "bash": { "git push *": "ask" } },
  "verify": { "command": "npm test" }   // debe pasar cuando termina un turno
}
```

La página respeta tus comentarios y solo cambia el valor que cambiaste. Después de editar el archivo, empieza un chat nuevo. Para los ajustes que lo indican en la [lista de ajustes](config.md), reinicia Haecceity.

Tus servidores MCP están en su propio archivo, `~/.config/hae/mcp.json`.

Si el archivo tiene un error, Haecceity no arranca con él:

```text
hae: /home/ana/.config/hae/hae.jsonc: unexpected end of input on line 1 column 1
```

Un nombre que no conoce se ignora, y `hae doctor` te lo dice:

```text
warn  config      unknown config key `nosuch` in /home/ana/.config/hae/hae.jsonc is ignored
                  fix: /config shows where each value comes from
```

## Ajustes de un proyecto

El título de la página dice de quién son los ajustes que ves: **Settings · billing** en un chat de ese proyecto, **Settings · your own** en un chat sin carpeta. Lo que cambias siempre es tu propio archivo.

Un proyecto puede tener su propio `hae.jsonc` en la raíz. Se lee después del tuyo, así que gana, pero solo en algunas cosas. Puede elegir un modelo del proveedor que ya usas, decir cuál es su comando de pruebas, agregar servidores y hooks que [esperan tu aprobación](project-code.md), y hacer las reglas más estrictas. No puede aflojar tus reglas, elegir un proveedor, ni cambiar la web, el equipo o el aislamiento.

Lo que no puede cambiar se ignora con un aviso, que `hae extensions` muestra.

El orden, del primero al último. Gana el último:

1. Los valores de fábrica
2. Tu `~/.config/hae/hae.jsonc`
3. El archivo que nombra la variable `HAE_CONFIG`
4. El `hae.jsonc` del proyecto, desde la raíz del repositorio hasta la carpeta en la que estás
5. El texto de la variable `HAE_CONFIG_CONTENT`
6. Las opciones del comando, como `--model`

`/config` muestra el resultado y de qué archivos salió.

## Desde la terminal

`/config set` cambia algunos ajustes sin tocar el archivo:

```text
/config set tui.permission_mode "plan"
/config set model "openai/gpt-5.6"
```

Sirve para el modelo, los modelos que se prueban después, el primer agente, el modo inicial, el mapa, los resúmenes automáticos, las ayudas de código y el recordatorio de verificar.

## Solo en el archivo

La página muestra esto, pero no lo cambia: la dirección de un proveedor mientras hay una clave para él, las cabeceras de un proveedor, las variables y opciones de arranque de un servidor de lenguaje, la carpeta de donde se lee tu sesión de Claude, la forma de mensajes de Claude Code, apagar el aislamiento y cómo se llega a una forja que tiene una variable con su token.

## Variables

| Variable | Qué hace |
|---|---|
| `HAE_CONFIG` | Un archivo de ajustes más para leer |
| `HAE_CONFIG_CONTENT` | Los ajustes como texto, para scripts |
| `HAE_ISOLATION=off` | Corre sin el aislamiento esta vez |
| `HAE_SCREEN_READER=1` | Salida de la terminal para un lector de pantalla |
| `HAE_REDUCED_MOTION=1` | Menos movimiento en la terminal |
| `HAE_NO_UPDATE_CHECK=1` | No pregunta si hay [una versión nueva](updating.md#apaga-la-revisión) |
| `HAE_LOG=debug` | Escribe más en el log, en `~/.local/state/hae/log/` |

`XDG_CONFIG_HOME`, `XDG_DATA_HOME` y `XDG_STATE_HOME` cambian de lugar las tres carpetas.
