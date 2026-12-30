# Búsqueda web y páginas

Haz una pregunta que lo necesite, y el agente busca. En modo manual pregunta antes y dice qué sitios va a consultar.

Haecceity tiene su propia búsqueda. No usa ningún buscador comercial. Les pregunta directamente a sitios públicos, como documentación, listas de paquetes, Stack Exchange, GitHub, Wikipedia, artículos científicos, avisos de seguridad y canales de noticias, y lee las mejores páginas. Esta parte es una versión alfa.

## Busca tú

```text
/web search python csv quoting
/web fetch https://docs.python.org/3/library/csv.html
```

En un shell, `hae web search` y `hae web fetch` hacen lo mismo sin un modelo.

## Para qué sirve bien

Le va bien con documentación, paquetes, estándares, artículos científicos y errores conocidos. Le va mal con noticias generales, productos y sitios pequeños que no conoce, porque no tiene un índice de toda la web. Una búsqueda tarda varios segundos. Esto es lo que se espera. Nadie lo ha medido.

## Qué sale de tu computadora

- **Tu consulta** va a seis sitios como máximo, y el resultado dice cuáles. Contiene lo que escribió el modelo, no tu chat. Si parece llevar una clave, un token o una dirección de correo, se rechaza.
- **La dirección de una página** le llega a ese sitio.
- **Tu dirección IP** la ve cada sitio, igual que con un navegador.

Los sitios ven que es Haecceity. Nunca se hace pasar por un navegador.

`/web log` muestra cada solicitud de esta ejecución, y `hae web log` las anteriores.

## Limítala

En **Settings › Web**:

| Ajuste | Qué hace |
|---|---|
| **Search the web and read pages** | Apaga o enciende la web |
| **Only these sites** | No se lee nada más |
| **Never these sites** | Estos no se leen |
| **Remember the pages it read** | Guarda una copia de las páginas en esta computadora, para volver a encontrarlas |

En **More** están la espera máxima por una página, el espacio para las páginas guardadas, el lector en segundo plano, un servidor de búsqueda propio y la lista de peticiones web.

Un cambio se aplica cuando Haecceity arranca de nuevo. `/web off` apaga la web de inmediato, en este chat.

`/web index clear` borra las páginas guardadas.

## Cuando no puede leer una página

| Dice | Por qué |
|---|---|
| `blocked by robots.txt` | El sitio pide que los programas no lean esa página. Haecceity obedece. Ábrela en un navegador y pega lo que necesitas. |
| `blocked by the site's bot protection` | El sitio mostró una prueba para humanos. Haecceity no intenta pasarla. |
| `this page needs JavaScript` | Haecceity no ejecuta los scripts de las páginas. Un [servidor con navegador](mcp.md#agrega-uno-desde-un-shell) sí puede. |
| `is a private or local address` | No lee direcciones de tu propia red. |
| `today's API quota is used up` | Stack Exchange permite 300 consultas al día por conexión. La cuenta se reinicia a las 00:00 UTC. |
| `rate-limited by` | Demasiadas solicitudes a ese sitio. Espera el tiempo que indica. |

## Mejores resultados de GitHub

Sin una clave, GitHub permite pocas búsquedas. En tu archivo de ajustes, nombra una variable que contenga un token:

```jsonc
{
  "web": {
    "sources": {
      "github-repos": { "key_env": "GITHUB_TOKEN" },
      "github-issues": { "key_env": "GITHUB_TOKEN" }
    }
  }
}
```

`/web sources` muestra cada sitio y si necesita una clave.

## Las páginas pueden mentir

Una página web puede traer texto que intenta darle órdenes al modelo. Haecceity marca como datos todo lo que viene de la web, y pregunta antes de abrir una dirección que podría llevarse algo, en todos los modos menos en yolo. Aun así se puede engañar a un modelo. Fíjate en lo que quiere hacer después de leer una página que no conoces.

## El lector en segundo plano

Haecceity también puede leer las páginas enlazadas desde las que usaste, para encontrarlas más rápido después. Está apagado. `/web crawl 30` lo hace durante 30 minutos.
