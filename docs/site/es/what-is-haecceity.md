# Qué es Haecceity

Haecceity es un programa que pone a un modelo de IA a trabajar en un proyecto de tu computadora. Tú escribes lo que quieres. El modelo lee tus archivos, los edita y ejecuta comandos, y Haecceity decide qué se puede ejecutar sin preguntarte. También arma un mapa del proyecto, para que el modelo consulte en vez de adivinar. Para el trabajo que no es de ningún proyecto, hay [un chat sin carpeta](no-folder.md).

El comando es `hae`. El nombre se pronuncia jek-SI-i-ti. El programa está en inglés: sus menús, sus mensajes y sus comandos aparecen aquí tal como los vas a ver. Al agente le puedes escribir en español.

## Tres formas de usarlo

| Dónde | Cómo se abre | Sirve para |
|---|---|---|
| Tu terminal | `hae` en la carpeta de un proyecto | Trabajar junto a tu shell y tu editor |
| Tu navegador | `hae serve --open` | El mapa de conocimiento, el tablero del equipo, los ajustes |
| Una ventana en macOS (en Linux, preliminar) | Su ícono, o `hae app` | La misma página que en el navegador, en su propia ventana |

Las tres usan el mismo motor, los mismos chats, los mismos ajustes y las mismas reglas. Para scripts está [`hae run`](scripts.md), que recibe un mensaje e imprime una respuesta.

## Lo que no es

- **No es un modelo.** El modelo lo pones tú: una clave de NVIDIA, OpenAI, Anthropic u OpenRouter, o un servidor en tu propia computadora, como Ollama. Mira [Elegir un modelo](models.md).
- **No es un servicio.** No hay cuenta de Haecceity ni servidor de Haecceity. Tus mensajes van de tu computadora al proveedor que elegiste.
- **No es un sandbox.** Un comando que permites corre con tu cuenta. [El aislamiento](isolation.md) le cierra algunos lugares, como tus claves guardadas y tus archivos `.env`, y deja abierto el resto de tus archivos.
- **No está terminado.** Es una versión alfa. Los comandos, los ajustes y los formatos de archivo pueden cambiar antes de la versión 1.0.

## Dónde funciona

| Sistema | Terminal y página | App de escritorio |
|---|---|---|
| macOS, Apple silicon o Intel | Sí | Sí |
| Linux, x86_64 o aarch64, glibc 2.35 o más reciente | Sí | [Preliminar](desktop-app.md#en-linux-versión-preliminar): en CI solo X11, sin probar por una persona |
| Windows | No | No |

La página se prueba en Chrome con macOS. Nadie ha revisado Firefox, Safari ni otros sistemas.

Las instrucciones que Haecceity le da al modelo se ajustaron y midieron solo con los modelos Nemotron de NVIDIA. Los demás funcionan con la misma interfaz, pero no se ha medido qué tan bien hacen el trabajo.

## Por dónde seguir

- [Instálalo](install.md) y ten [tu primer chat](first-chat.md).
- Lee [Modos de permiso](permission-modes.md) antes de dejarlo trabajar solo.
- Busca una palabra en el [glosario](glossary.md).
