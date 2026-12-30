# Privacidad y seguridad

No hay un servidor de Haecceity. El programa no tiene cuentas, telemetría ni reportes de fallas. Se conecta con los servicios de abajo y, por su cuenta, con ningún otro.

| A quién | Qué | Cuándo |
|---|---|---|
| El proveedor de tu modelo | Tus mensajes, los archivos y salidas que leyó el agente, tu `AGENTS.md`, tu memoria, un resumen corto del mapa, tu clave | En cada paso de un turno |
| El mismo proveedor | Tu último mensaje y la respuesta, para los [nombres del mapa](knowledge-map.md#los-nombres-que-agrega-un-modelo) | Después de un turno, salvo que lo apagues |
| Sitios web | La [consulta o la página](web.md#qué-sale-de-tu-computadora), y tu dirección IP | Cuando el agente busca |
| Servidores MCP en una dirección | Lo que el agente les manda a sus herramientas | Cuando las usa |
| El registro público de MCP | Las palabras que buscas | Cuando buscas ahí desde **Add a server** |
| GitHub o tu Gitea | Lee issues; escribe [registros de trabajo](team-work.md#publica-en-qué-trabajaste) y lo que comentas | Solo con un equipo |
| GitHub | [Cuál es la versión más reciente](#la-pregunta-sobre-versiones-nuevas) | Como máximo una vez al día, salvo que lo apagues, y cuando ejecutas `hae update` |
| GitHub | La descarga | Cuando instalas o actualizas Haecceity, o instalas una skill |

Un comando que ejecuta el agente se puede conectar a cualquier lado. El aislamiento no limita la red.

Con un [modelo en tu propia computadora](local-models.md) y la web apagada, un chat no manda nada afuera, a menos que lo haga un comando o un servidor.

Lo que guarda un proveedor, y por cuánto tiempo, está en sus propios términos. Haecceity no puede borrarlo.

## La pregunta sobre versiones nuevas

Una vez al día, cuando lo inicias, Haecceity le pregunta a github.com cuál es la versión más reciente.

- **Qué lleva la solicitud:** el nombre `Haecceity`. GitHub también ve tu dirección de red, como cualquier sitio.
- **Qué no lleva:** tu versión, una cuenta, una clave, tu sesión de GitHub, ni nada sobre ti, tus proyectos o tus chats.
- **Cuándo no se hace:** la primera vez que inicias Haecceity, que solo te avisa; en `hae run` y `hae acp`; y en un `hae` que compilaste desde el código.

No se instala nada si no lo pides. Para apagarla, apaga **Tell me when a new version is out** en **Settings › About**, o define `HAE_NO_UPDATE_CHECK=1`. Las dos formas están en [Actualizar](updating.md#apaga-la-revisión).

Cuando actualizas, GitHub también ve qué versión descargas.

## Lo que se queda

| Carpeta | Qué contiene |
|---|---|
| `~/.config/hae/` | Tus ajustes, comandos, skills y snippets |
| `~/.local/share/hae/` | Chats, mapas, copias de archivos para volver atrás, memoria, claves guardadas, sesiones iniciadas |
| `~/.local/state/hae/` | Logs, aprobaciones, la lista de tus proyectos, la lista de solicitudes web, la última respuesta sobre versiones nuevas |

Nada en estas carpetas está cifrado. Solo tu cuenta puede leer las claves y los chats. Un respaldo de tu carpeta personal los copia todos.

Los chats se quedan hasta que los borras. `/knowledge forget <chat>` borra uno con todo lo que se sabe de él. Un chat sin carpeta tiene que [pasar antes a un proyecto](no-folder.md#muévelo-a-un-proyecto). Para borrarlo todo, mira [Desinstalar](install.md#desinstalar).

## Qué te protege

- En modo manual, ningún archivo cambia y ningún comando se ejecuta [sin tu permiso](permission-modes.md).
- El [aislamiento](isolation.md) aparta a los comandos del agente de tus claves, tus chats, tus archivos `.env` y los ajustes de Haecceity.
- Lo que un repositorio trae para ejecutar [espera tu aprobación](project-code.md).
- La página solo responde en tu propia computadora, y solo a un navegador que emparejaste.
- Un [chat sin carpeta](no-folder.md) pregunta antes de mirar en cualquier carpeta. Por tu carpeta personal y tus carpetas de claves pregunta cada vez.

## Qué no te protege

- **Se puede engañar a un modelo.** Una página web, un archivo o la respuesta de un servidor pueden traer órdenes para él. Haecceity marca ese texto como datos. Eso ayuda, y no siempre funciona. Lo que cuenta es lo que permites.
- **Un comando permitido tiene tus permisos.** Puede leer `~/.ssh`, borrar tus archivos y enviar cosas afuera, también en un chat sin carpeta.
- **Un navegador emparejado ve más de un proyecto.** Puede leer los chats de todos tus proyectos, ver los nombres de tus carpetas y abrir una como proyecto. Apaga **Folders in the page** en **Settings › Isolation** para limitarlo a las carpetas que tienen chats.
- **Los secretos se detectan por su forma.** Haecceity oculta en varios lugares lo que parece una clave. Alguna se le puede pasar.
- **La página no tiene cifrado.** No sale de tu computadora. Un programa que corra con tu cuenta podría leer su enlace antes de que lo uses. La terminal imprime `paired a browser` cada vez.
- **El programa es una versión alfa**, y ninguna empresa externa ha revisado su seguridad.

Para trabajo que no debe tocar el resto de tu computadora, ejecuta Haecceity en una máquina virtual o con un usuario aparte.
