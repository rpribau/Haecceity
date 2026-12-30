# Chats anteriores

Cada chat se guarda mientras trabajas. En la página están en la barra lateral. En la terminal:

```text
/resume
```

Escribe cualquier palabra de un chat para filtrar la lista y presiona Enter para abrirlo. Desde la línea de comandos, `hae --continue` abre el más reciente.

Solo ves los chats del proyecto en el que estás.

## Encuentra algo de lo que hablaste

```text
/search rounding
```

Busca en las palabras de todos los chats de este proyecto, tuyas y del agente, e imprime un id por cada resultado. `/resume <id>` abre ese chat. `/search --all rounding` busca en todos tus proyectos.

El agente también puede buscar en tus chats anteriores de este proyecto. Antes de buscar en otros proyectos, te pregunta.

## Ponle nombre a un chat

```text
/rename CSV export
```

En la página, usa **Rename** en el menú **…** de un chat. Un chat sin nombre muestra tu primer mensaje.

## Branch

Un branch es una copia del chat que continúas por separado. El original se queda como está.

```text
/branch --at 1 try semicolons
```

Esto copia el chat hasta el turno 1 y le pone nombre a la copia. Sin `--at` copia todo. En la página, usa **Branch from here** debajo de una respuesta.

Un branch copia el chat, no los archivos. Los dos chats trabajan en la misma carpeta.

## Guarda un chat en un archivo

```text
/export
/export rounding.md
/export rounding.json
```

Sin nombre, el archivo se llama `hae-<id>.md` y queda en la carpeta actual. Contiene tus mensajes, las respuestas y las llamadas con sus resultados. Léelo antes de compartirlo: puede traer partes de tus archivos.

## Dónde están los chats

En `~/.local/share/hae/sessions/`, un archivo por chat, sin cifrar. Los comandos del agente no pueden leer esa carpeta mientras el [aislamiento](isolation.md) está encendido.

Para borrar lo que el mapa sabe de un chat, usa [`/knowledge forget`](knowledge-map.md#olvida-un-chat).
