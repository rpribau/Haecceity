# Adjuntar archivos, carpetas e imágenes

Escribe `@` y una ruta en tu mensaje:

```text
why does @src/export.py round the total?
```

El archivo va con el mensaje. Una línea debajo dice qué se envió:

```text
  what does this do
    file     src/export.py                                                                   321 B
    folder   docs                                                                      a list only
```

No es obligatorio adjuntar los archivos del proyecto. El agente puede encontrarlos y leerlos. Si los adjuntas, le ahorras la búsqueda.

## Otras formas

| Dónde | Cómo |
|---|---|
| La página | **+** junto al cuadro de mensaje, o suelta un archivo sobre el chat, o pega una imagen |
| La terminal | `/attach src/export.py`. `/attach clear` quita todo; `/attach drop 1` quita el primero. |

Lo que adjuntas así espera arriba del mensaje hasta que lo envías.

## Qué puedes adjuntar

| Qué | Qué recibe el modelo |
|---|---|
| Un archivo de texto | Sus primeras 2,000 líneas o 50 KB. Si es más largo se corta, y el mensaje lo dice. |
| Una carpeta | Un resumen: qué contiene, sus paquetes, sus archivos más conectados, sus últimos cambios. De una carpeta fuera del proyecto solo va una lista de nombres, y Haecceity pregunta antes. |
| Una imagen | PNG, JPEG, GIF o WebP, de hasta 3.75 MB. En la página, una más grande de tu computadora se reduce. |
| Una dirección web | El texto de la página, leído al enviar |
| `@servidor:` | Lo que ofrece un [servidor MCP](mcp.md) conectado |

Un mensaje lleva hasta diez cosas. No se pueden adjuntar PDF, archivos de Office, audio ni video.

Si algo no puede ir, el mensaje se envía sin eso y dice por qué.

## Imágenes

El modelo debe ser uno que lea imágenes. Si no lo es, la página te avisa antes de enviar y te ofrece **Change model**; el modelo solo recibe el nombre del archivo. En [Elegir un modelo](models.md#imágenes) está cómo corregir a Haecceity sobre un modelo que no conoce.

Una foto conserva sus propios datos, como el lugar y la hora en que se tomó. Si no quieres enviarlos, quítalos antes.

El envío de imágenes no se probó con un servicio real. Si un proveedor rechaza el mensaje por una imagen, pon `images` en `false` para ese modelo, o cambia de modelo, y sigue.

## Secretos

Haecceity rechaza un archivo de tu computadora cuyo nombre parece de un secreto, y oculta el texto que parece una clave. Se guía por la forma, y alguno se le puede pasar. Revisa lo que adjuntas.
