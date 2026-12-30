# Terminales en la página

Haz clic en el ícono de terminal, en la esquina inferior derecha del chat, o presiona Ctrl+`. Debajo del chat se abre un shell en la carpeta del proyecto, o en tu carpeta personal si el chat no tiene carpeta. `/terminal` hace lo mismo.

Es tu propio shell, con tu propia cuenta. La primera vez, la página te lo dice y te pregunta.

<!-- figure: una terminal abierta debajo de un chat, con dos pestañas -->

## Qué puede ver el agente

Nada. El agente no puede escribir en la terminal ni leerla. Para mostrarle algo, selecciona el texto y haz clic en **Send to chat**. La página te enseña las líneas exactas antes de adjuntarlas a tu siguiente mensaje. Revisa que no haya contraseñas, porque se guardan con el chat.

En sentido contrario, **Put in terminal**, junto a un comando, lo escribe en tu línea de comandos. No se ejecuta hasta que presionas Enter. Léelo antes.

## Cómo se usa

- Puedes abrir hasta ocho, en pestañas. Arrastra el borde del panel para cambiar su altura.
- Ves las terminales del proyecto en el que estás. Las de otro proyecto siguen corriendo y ahí están cuando regresas.
- Si cierras el panel o recargas la página, todo sigue corriendo.
- Una terminal que ninguna página muestra termina a los 15 minutos. Todas terminan cuando se detiene `hae serve`.
- Mantén presionada ⌘ (Ctrl) para abrir un enlace.
- No se puede buscar en la salida ni dividir la vista.

## Antes de usar una

En esta terminal nada pregunta antes de ejecutar un comando, y el [aislamiento](isolation.md) no se aplica.

Cualquiera que pueda usar tu página emparejada puede abrir una terminal como si fueras tú. El servidor imprime una línea la primera vez que una página abre una.

El agente puede cambiar los archivos que tu shell lee al arrancar, si le permitiste editarlos. Una terminal nueva los ejecuta, como cualquier otra terminal.

Para desactivar las terminales, usa **Settings › Isolation › Terminals in the page**.

## Cuando no aparece el ícono

- `hae serve` corre en un puerto fuera del rango 29760 a 29775. Inícialo sin `--port`.
- Las terminales están desactivadas en los ajustes.
- El aislamiento no existe en este sistema.

`/terminal` te dice cuál es el caso.
