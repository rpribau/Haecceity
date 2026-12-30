# La app de escritorio

La app es [la página](page.md) en su propia ventana. No tiene enlace ni puerto. Solo existe para macOS.

La [línea de instalación](install.md) la pone en `~/Applications`. Ábrela desde ahí, o desde la carpeta de un proyecto:

```sh
hae app
```

Si ese proyecto ya tiene una ventana, la ventana pasa al frente.

<!-- figure: la ventana de la app en un proyecto, con la barra lateral y un chat -->

## Abre un proyecto

La primera vez que abres la app desde su ícono, te pide una carpeta. Después abre el último proyecto. El menú **File** tiene **New Window**, **Open Folder…** y **Open Recent**. Cada ventana es un proyecto.

## Cerrar y recargar

Si hay un turno en curso o una terminal abierta, la ventana pregunta antes de cerrarse. Los chats siempre se guardan.

**View › Reload** reinicia el motor. También detiene lo que estaba corriendo, así que pregunta antes. Cuando la página diga **The engine stopped. Your chats are saved up to the last step.**, haz clic en **Start again**.

## Actualizar

Cuando hay una versión nueva, una línea al pie de la barra lateral te lo dice. **Update** la instala y abre la app otra vez con las mismas carpetas. En [Actualizar](updating.md#en-la-app-de-escritorio) está qué se detiene y qué hacer si falla.

## Claves y programas de tu shell

Cuando la abres desde su ícono, la app no viene de una terminal. Por eso le pide una vez sus variables a tu shell de inicio de sesión. Así encuentra las claves que exportaste y programas como `npx`. Si eso falla, un chat nuevo lo dice. Cierra la app y ejecuta `hae app` en una terminal.

## Lo que no hace

- No guarda archivos desde la página. Exporta el tablero de un equipo con `hae team export` en una terminal.
- No ofrece el modo yolo.
- No está firmada por Apple. Después de una actualización, macOS puede volver a pedirte acceso a Documentos, Escritorio o Descargas.
- Si la sacas de `~/Applications`, ni **Update** ni la línea de instalación la renuevan, y al desinstalar no se quita.

En Linux, `hae app` te dice que uses `hae serve --open`.
