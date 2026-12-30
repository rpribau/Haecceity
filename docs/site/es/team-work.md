# Trabajar con un equipo

Abre **Team** en la página. Tiene cinco pestañas: **Map**, **Board**, **Triage**, **Directives** y **Ontology**. En un chat, `/team` muestra tu papel, lo que te espera y la última sincronización.

## Publica en qué trabajaste

Cuando termina un chat, Haecceity prepara su registro de trabajo y te pregunta. Míralo exactamente como saldría:

```text
/team publish --view
```

Luego envíalo con `/team publish`, o con **Publish it** en la página.

Un registro contiene:

- tu cuenta y el día
- el repositorio, el branch y su base, y los commits que hizo el chat
- los archivos que leyó, editó o creó, y las funciones que editó
- la tarjeta de la que trataba, y su título
- el último resultado, como `checked`
- los temas y decisiones que nombró un modelo, como etiquetas cortas

Nunca contiene tus mensajes, las respuestas, la salida de las herramientas, el contenido de los archivos, cuánto tiempo trabajaste ni qué modelo usaste. Si algo parece una clave, no se publica, y Haecceity te muestra la línea.

`hae run` no prepara registros.

Un chat en espera se queda en `/team` hasta que lo publicas. No lo puedes descartar.

### Retira uno

`/team withdraw <record>` hace que el Haecceity de todos lo olvide. El archivo se queda en el historial del repositorio de git.

### Publica sin que te pregunte

**Settings › Team and forges › At the end of a session** tiene tres opciones: preguntar, publicar sin preguntar y nunca. Con la segunda no ves el registro antes de que salga, y git lo conserva. Solo tú puedes cambiar este ajuste. Un líder no puede.

En **More**, en la misma sección, están cada cuánto Haecceity busca novedades, cuándo termina una sesión o se estanca una tarjeta, cuánto se guardan los detalles, y los límites de las directivas y del repositorio del equipo.

## El tablero

**Board** muestra los issues y pull requests de los repositorios del equipo en cinco columnas. `/kanban` muestra los del proyecto en el que estás, y `/kanban --all` todos.

Las tarjetas se mueven solas:

| Columna | Cuándo |
|---|---|
| Done | El issue está cerrado o el pull request tiene merge. |
| Review | Tiene un pull request abierto. |
| Doing | Su branch tuvo un commit o un chat en los últimos siete días. |
| Next | Alguien la puso ahí. |
| Backlog | Todo lo demás |

Arrastra una tarjeta para fijarla en una columna, o escribe `/card pin 42 next`. **Unpin** la deja moverse otra vez. Fijarla no cierra el issue.

Haecceity vincula un chat con una tarjeta cuando el nombre del branch trae su número, como `fix-42`. Si no, puede preguntarte **On card #42 …?** después del primer turno. `/card 42` vincula el chat a mano, y `/card unlink 42` lo desvincula.

`/card comment 42 <text>` y `/card close 42` escriben en GitHub o Gitea con tu nombre.

Para darle el tablero a alguien sin Haecceity, ejecuta `hae team export`. Escribe un archivo HTML que se abre en cualquier navegador.

## Mira qué hicieron los demás

Pregunta igual que por tu propio trabajo:

```text
/knowledge made src/export.py
/knowledge open billing#42
```

La respuesta incluye también los registros de tu equipo: quién, cuándo, en qué branch y con qué commits. El agente los encuentra de la misma forma, así que puedes escribir "continúa lo que empezó Luis en el #42". Un registro no dice qué se dio por hecho ni qué falta. Eso escríbelo en un comentario del issue.

## Directivas

Una directiva es una decisión corta de un líder que le llega al agente de cada integrante:

```text
/directive new Keep money in cents | Store every amount as whole cents, never as a decimal.
```

Después de la siguiente sincronización, cada agente ve su título al inicio de cada turno y puede abrir el resto. Es una guía y no da permisos. `/team mute <id>` te oculta una a ti. `hae run` ignora las directivas, excepto en `/review`.

## Las palabras del equipo

**Ontology** contiene los términos que acordó el equipo, como "Invoice" o "Tax form". El mapa conecta cada tarjeta, archivo y chat que los usa. Cualquiera puede proponer uno con `/ontology propose <word>`. Un líder los aprueba, les cambia el nombre y los fusiona.

## Comparte un fragmento de un chat

Esto está apagado. Enciéndelo en **Settings › Team and forges › Sharing from a chat**, solo para notas o también para fragmentos. Luego:

```text
/team share note <id>
/team share turn 3
```

Haecceity muestra el texto exacto y quién puede leerlo. La última línea es el comando que lo envía. Lee el texto antes: Haecceity no sabe qué palabras son nombres de personas o de clientes.

Un fragmento se puede retirar, pero se queda en el historial de git.

## Qué pueden ver todos

Cualquiera que pueda leer el repositorio del equipo puede leer todos los registros. Un líder ve lo mismo que los demás. Haecceity no guarda horas, ni consumo, ni una clasificación de personas.
