# La app de escritorio

La app es [la página](page.md) en su propia ventana. No tiene enlace ni puerto. Existe para macOS y, como [versión preliminar, para Linux](#en-linux-versión-preliminar).

La [línea de instalación](install.md) la pone en `~/Applications`. Ábrela desde ahí y escribe: empieza con un chat nuevo y no te pide ninguna carpeta. Para abrirla en un proyecto, ejecuta esto en su carpeta:

```sh
hae app
```

Si la app ya está abierta, su ventana pasa al frente con un chat nuevo en ese proyecto.

<!-- figure: la ventana de la app con dos proyectos en la barra lateral y un chat nuevo sin carpeta -->

## Abre un proyecto

Cuando la abres desde su ícono, la app muestra un [chat sin carpeta](no-folder.md) nuevo. Ese chat trabaja desde tu carpeta personal y pregunta antes de abrir una carpeta, cambiar un archivo o ejecutar un comando.

Para trabajar en un proyecto, usa **File › Open Folder…** (⌘O) o el ícono de carpeta arriba de la barra lateral, y elige su carpeta. El proyecto se queda en la barra lateral, con sus chats debajo. **Open Recent** tiene las últimas diez. En [Los proyectos en la barra lateral](projects.md) se explica la lista.

Una sola ventana contiene todos tus proyectos. **New Window** (⌘N) es otra vista de los mismos proyectos, con su propio chat nuevo.

## Cerrar y recargar

Si hay un turno en curso o una terminal abierta, la última ventana pregunta antes de cerrarse y nombra los proyectos. Cerrar otra ventana no detiene nada. Los chats siempre se guardan.

**View › Reload** carga la página otra vez. Lo que está corriendo sigue. Cuando la página diga **The engine stopped. Your chats are saved up to the last step.**, haz clic en **Start again**. Eso inicia el agente de ese proyecto; los demás no se detuvieron.

## Actualizar

Cuando hay una versión nueva, una línea al pie de la barra lateral te lo dice. **Update** la instala y abre la app otra vez en el proyecto donde estabas. En [Actualizar](updating.md#en-la-app-de-escritorio) está qué se detiene y qué hacer si falla.

## Claves y programas de tu shell

Cuando la abres desde su ícono, la app no viene de una terminal. Por eso le pide una vez sus variables a tu shell de inicio de sesión. Así encuentra las claves que exportaste y programas como `npx`. Si eso falla, un chat nuevo lo dice. Cierra la app y ejecuta `hae app` en una terminal.

## Lo que no hace

- No guarda archivos desde la página. Exporta el tablero de un equipo con `hae team export` en una terminal.
- No ofrece el modo yolo.
- No abre tu carpeta personal como proyecto. Un chat sin carpeta trabaja desde ella.
- No está firmada por Apple. Después de una actualización, macOS puede volver a pedirte acceso a Documentos, Escritorio o Descargas.
- Si la sacas de `~/Applications`, ni **Update** ni la línea de instalación la renuevan, y al desinstalar no se quita.

## En Linux: versión preliminar

La app se compila y pasa una prueba básica en CI solo bajo X11. Wayland no se ha probado, y ninguna persona la ha usado todavía. Puede que no funcione en tu computadora; `hae serve --open` hace el mismo trabajo en un navegador.

La línea de instalación la pone en tu menú de aplicaciones como `Haecceity`. Necesita WebKitGTK 4.1:

```sh
sudo apt install libwebkit2gtk-4.1-0   # Ubuntu y Debian
```

La barra de menús está arriba de cada ventana, y los atajos usan Ctrl en vez de ⌘.
