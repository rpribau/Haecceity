# El mapa de conocimiento

Haecceity mantiene un mapa de tu proyecto: sus archivos, funciones, documentos, commits y los chats que has tenido sobre ellos. El agente le pregunta dónde está definido algo o qué lo usa, y recibe un archivo y una línea.

No tienes que hacer nada. El primer chat de un proyecto arma el mapa en segundo plano, y el siguiente ya lo usa. Para eso no hace falta ni modelo ni clave.

## Míralo

En la página, haz clic en **Knowledge** en un chat del proyecto. En la terminal, escribe `/knowledge`:

```text
    billing                                                                                project
    53 things from 5 files, 1 commit and 9 sessions; read just now

    holds 5
▌     Code                  1 package, 13 things                                                 ›
      Documents             1 document area, 3 things                                            ›
      Conversations         9 sessions                                                           ›
      History               1 commit                                                             ›
      Examples              0 fixtures
```

Muévete con las flechas. Enter o → abre un elemento, ← regresa, y si escribes, lo busca por nombre.

<!-- figure: el mapa en la página, con un paquete abierto y el inspector a un lado -->

## Pregúntale

```text
/knowledge open src/export.py
```

```text
file export.py (file:src/export.py)  src/export.py
  in module src (mod:src)  src
  -defines-> (2)
  · symbol export_csv (sym:src/export.py::export_csv)  src/export.py:9-13
  · symbol total (sym:src/export.py::total)  src/export.py:4-6
  <-imports- (1)
  · file test_export.py (file:tests/test_export.py)  tests/test_export.py
```

Una flecha a la derecha dice qué le hace este elemento a otro. Una flecha a la izquierda dice qué le hacen los demás: aquí, `test_export.py` importa `export.py`.

| Quieres | Comando |
|---|---|
| Encontrar algo por sus palabras | `/knowledge find invoice total` |
| Cómo se conectan dos cosas | `/knowledge path export_csv -> README.md` |
| Qué chats cambiaron un archivo o hicieron un commit | `/knowledge made src/export.py` |
| Qué hicieron con eso los chats anteriores | `/knowledge recent src/export.py` |
| Las líneas de una función | `/knowledge show export_csv` |
| Todos tus proyectos en esta computadora | `/knowledge me` |
| Cantidades, tamaño y última actualización | `/knowledge status` |

Desde un shell funcionan las mismas palabras después de `hae knowledge`: `hae knowledge open src/export.py`. Las excepciones son `path`, `recent`, `reject` y `rebuild`, que solo existen en un chat.

`find` busca palabras y partes de nombres. No conoce sinónimos ni corrige errores de dedo. Para buscar texto dentro de los archivos, usa una búsqueda normal.

## Guarda una idea

```text
/note the export keeps two decimals because of the tax form
```

Una nota es tuya. Queda en el mapa junto al turno de donde salió, y nunca se le envía a un modelo como instrucción. `/note` muestra las notas del chat.

## Qué lee

Haecceity lee funciones, tipos y llamadas en Rust, TypeScript, JavaScript, Python, Go, Bash, Swift, C, C++, C#, Java, Kotlin, Ruby y PHP, y los encabezados y enlaces de Markdown. De los demás archivos solo guarda el nombre. Respeta `.gitignore` y lee los últimos 500 commits.

Las llamadas entre funciones se relacionan por nombre, sin compilador. Algunas faltan y otras están mal.

Un cambio hecho fuera de Haecceity aparece cuando empieza el siguiente chat.

## Los nombres que agrega un modelo

Después de un turno en el que se trabajó, Haecceity le hace una solicitud más a tu modelo. Le pide las decisiones, los problemas y los temas de ese turno, para ponerlos en el mapa. La solicitud gasta unos 2,500 tokens y lleva tu mensaje y la respuesta, sin la salida de las herramientas. `hae run` nunca la hace.

Para apagarla, usa **Settings › Knowledge and chats › Describe each turn on the map**. El resto del mapa se conserva.

Para quitar un nombre equivocado, selecciónalo en la página y haz clic en **Reject**.

## Olvida un chat

```text
/knowledge forget ses_00006b342021e12dbf17
```

En la página, usa **Forget this chat…** en el menú **…** del chat.

Haecceity dice qué se va a borrar, pregunta una vez y borra el chat de esta computadora: el chat mismo, sus imágenes, su trace, sus notas si lo pides, y su lugar en el mapa. No puede borrar lo que publicaste a un equipo, lo que recibió tu proveedor ni tus respaldos. Así te lo dice.

[Un chat sin carpeta](no-folder.md) no tiene mapa, así que ahí no se puede olvidar. Muévelo antes a un proyecto.

## Dónde está

Una carpeta por proyecto en `~/.local/share/hae/knowledge/`. Por sí solo no se envía a ningún lado. Si la borras, el siguiente chat lo vuelve a armar con tus archivos, git y tus chats. Solo se pierden los nombres que agregó un modelo. El mapa pertenece a la ruta de la carpeta: si la mueves, Haecceity [hace uno nuevo](projects.md#cuando-una-carpeta-ya-no-está).

Para excluir carpetas, usa **Folders left out** en **Settings › Knowledge and chats**. Para apagar el mapa, usa **The map of this project** en el mismo lugar.
