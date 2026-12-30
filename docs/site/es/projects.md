# Los proyectos en la barra lateral

Un proyecto es una carpeta que abriste. [La app de escritorio](desktop-app.md) y [la página](page.md) comparten una lista de proyectos a la izquierda, cada uno con sus chats debajo. Los chats que no son de ningún proyecto van aparte, en [**No folder**](no-folder.md).

<!-- figure: la barra lateral con tres proyectos, uno plegado, y No folder al final -->

## Abre una carpeta

- **En la app**, haz clic en el ícono de carpeta arriba de la barra lateral, o usa **File › Open Folder…** (⌘O). Se abre la ventana del sistema para elegir una carpeta.
- **En un navegador**, haz clic en el mismo ícono. La página muestra [su propia lista de carpetas](#elige-una-carpeta-en-un-navegador).
- **Desde una terminal**, ejecuta `hae app` o `hae serve` en la carpeta.

La carpeta queda al principio de la lista y se abre un chat nuevo en ella. Si la carpeta está dentro de un repositorio de git, el proyecto es todo el repositorio.

Abrir una carpeta no aprueba lo que contiene. [El código que trae el proyecto](project-code.md) te espera como siempre.

Algunas carpetas no pueden ser un proyecto: tu carpeta personal y las que la contienen, las carpetas con tus claves como `~/.ssh` y las que tienen una adentro (también las que tu shell lee al empezar y las de mensajeros y carteras), las de tus navegadores y las de Haecceity.

## Elige una carpeta en un navegador

La lista empieza en la carpeta personal de la computadora donde corre `hae serve`, y su primera línea dice qué computadora es. Primero van las carpetas que ya tienen chats.

- Escribe unas letras para reducir la lista. ↑ y ↓ mueven, Enter entra, Backspace sube una carpeta.
- Haz clic en **Open this folder** cuando estés en la que quieres.

Muestra nombres de carpetas y nada más: ni archivos, ni carpetas ocultas, ni carpetas de claves. Ningún modelo ve la lista. La terminal de `hae serve` imprime cada carpeta que abre una página:

```text
opened ~/code/new-thing as a project, from the page
```

En macOS, el sistema puede preguntar una vez antes de que Haecceity mire en Escritorio, Documentos o Descargas.

Si solo ves carpetas que tienen chats, **Folders in the page** o **Terminals in the page** está apagado en **Settings › Isolation**. Para agregar una carpeta en ese caso, ejecuta `hae` en ella una vez y envía un mensaje.

## Usa la lista

| Quieres | Haz esto |
|---|---|
| Un chat nuevo en un proyecto | El signo más junto a su nombre |
| Ocultar los chats de un proyecto | Haz clic en su nombre. Un chat que te espera o que está corriendo se sigue viendo. |
| Ver chats más viejos | **195 more** debajo de los chats, o **Find a chat…** en el menú **…** del proyecto |
| Otro orden | **Move up** y **Move down** en el menú **…** |
| Quitar un proyecto | **Take off the list** en el menú **…**. Su carpeta y sus chats se quedan, y **Undo** lo regresa. |
| Ir a cualquier lado | ⌘K (Ctrl+K) encuentra chats y proyectos por su nombre |

Un punto junto a un chat dice que te espera, que está corriendo o que falló. En la app, una marca señala un chat abierto en tu otra ventana; si haces clic en él, esa ventana pasa al frente.

## Varios proyectos a la vez

Un chat sigue trabajando mientras miras otro proyecto. Pueden trabajar cuatro proyectos a la vez como máximo, además de los chats sin carpeta. Si pides un quinto, la página dice:

```text
Four projects are working, and that is the most at once. Wait for one, or stop one.
```

Un proyecto en el que no corre nada descansa después de un minuto. Despierta cuando abres uno de sus chats.

**Knowledge**, **Team** y **Settings** muestran el proyecto del chat abierto. El nombre está en su título, por ejemplo **Settings · billing**.

Si el agente de un proyecto se detiene por una falla, los demás siguen. **Start again** inicia ese.

## Cuando una carpeta ya no está

Si moviste o renombraste la carpeta de un proyecto, la barra lateral dice **folder not found**. Todavía puedes leer sus chats, pero no seguir con ellos.

Haz clic en **Find the folder…** y elige dónde está ahora. Sus chats se van con ella. Haecceity lee otra vez la carpeta para el mapa, y vuelve a preguntar por el código que habías aprobado ahí.

## Donde solo se ve un proyecto

Con `hae serve --port` y un número fuera del rango 29760 a 29775, la página casi siempre muestra solo el proyecto en el que la iniciaste. Los comandos del agente pueden llegar a ese puerto, y por eso ahí la página no da acceso a tus otros proyectos. En [La página](page.md#en-otra-computadora) hay más sobre los puertos.
