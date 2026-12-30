# Tu primer chat

Necesitas tener [instalado](install.md) `hae`, la carpeta de un proyecto y la clave de un proveedor de modelos. Si el modelo corre en tu computadora, no hace falta clave.

## 1. Abre Haecceity en un proyecto

```sh
cd billing
hae
```

Si prefieres el navegador, usa `hae serve --open`. [La app de escritorio](desktop-app.md) se abre en un chat sin carpeta: haz clic en **Open a folder…** en su barra lateral y elige el proyecto. Los pasos son los mismos.

Para algo que no es de ningún proyecto, empieza [un chat sin carpeta](no-folder.md).

Haecceity trabaja en la carpeta donde lo abres. Si esa carpeta está dentro de un repositorio de git, trabaja en todo el repositorio.

## 2. Elige quién responde

La primera vez se abre la configuración inicial:

```text
  Haecceity
  hek-SEE-i-tee: the quality of being this one, and no other

  hae learns this project: what is in it, what happened in it, and who did what. It
  already knows billing. To talk, it needs a model.

▌ 1  NVIDIA                        needs a key
  2  OpenAI                        needs a key
  3  Anthropic                     needs a key
  4  OpenRouter                    needs a key
  5  A local server                not looked for
  6  Claude plan · experimental    claude not found
```

<!-- figure: la configuración inicial en la página, en el paso "Choose how to talk to a model" -->

1. Elige un proveedor con su número y presiona Enter.
2. Pega la clave. No se muestra; solo ves cuántos caracteres tiene.
3. Elige **check it**. Haecceity le pide al proveedor su lista de modelos. No envía ningún prompt.
4. Elige un modelo de la lista.

La clave se guarda en un archivo que solo tu cuenta puede leer. Los detalles están en [Dónde va tu clave](keys.md). Con `hae setup` puedes repetir estos pasos cuando quieras.

## 3. Pregunta algo

Escribe una pregunta sobre el proyecto y presiona Enter:

```text
what does this project do
```

El agente puede leer el proyecto sin pedirte permiso. Empieza con algo que pueda responder a partir de los archivos y deja los cambios para después.

## 4. Pide un cambio

```text
the csv export rounds the total to whole units, fix it
```

En un chat nuevo, Haecceity te pregunta antes de cada edición y de cada comando. Una edición se ve así:

```text
    read     src/export.py

  ? edit     waits for you · +1 −1
    file     ┃ /home/ana/billing/src/export.py
    diff     ┃ @@ -3,7 +3,7 @@
             ┃
             ┃  def total(lines):
             ┃      amount = sum(line["price"] * line["qty"] for line in lines)
             ┃ -    return round(amount)
             ┃ +    return round(amount, 2)
    always   would allow edits to any file for this chat
  o apply once   a always edits   r don't apply   f don't, say why
```

Presiona Tab para que las teclas pasen a la pregunta y luego `o` para aplicar esta edición una vez. En la página, haz clic en **Apply once**.

Si rechazas con `f`, puedes escribir el motivo. El agente lo lee y prueba otra cosa.

## 5. Lee la última línea

Al terminar el turno, Haecceity dice lo que vio:

```text
  The total was rounded to whole units. It now keeps two decimals, and the tests pass.

  ✓ checked  python3 exited 0
```

El párrafo es la versión del modelo. La última línea no: la escribe Haecceity con lo que vio cambiar y ejecutarse. Aquí corrió un programa después del cambio y terminó sin error. [Revisar qué hizo un turno](check-the-work.md) explica cada una de esas líneas.

Si no te gusta el resultado, escribe `/undo`. El turno sale del chat y el archivo vuelve a como estaba.

## 6. Sal y regresa

Presiona Ctrl+D para salir. El chat ya está guardado. Para seguir con el más reciente:

```sh
hae --continue
```

Ahora lee sobre los [modos de permiso](permission-modes.md), para decidir cuánto puede hacer sin preguntarte.
