# Un equipo en tu propio Gitea

Necesitas Gitea 1.23 o más reciente, con HTTPS, un nombre de host y en la raíz de su dirección. Todo lo de [Iniciar un equipo o unirte a uno](team-start.md) se aplica. Esta página dice qué cambia.

## Una sola vez, quien administra Gitea

1. Pon en `ROOT_URL` la dirección que escribe la gente, por ejemplo `https://git.example.lan/`.
2. En **Site Administration › Applications**, crea una aplicación OAuth2. Llámala `Haecceity`, pon `http://127.0.0.1/callback` como redirect URI y desactiva **Confidential Client**. Dale el **client ID** al equipo. No es un secreto.
3. Crea un repositorio privado vacío para el equipo y dales acceso de escritura a los integrantes.
4. Protege su branch `main`: permite el push a quien tiene acceso de escritura, sin force push, sin patrones de archivos protegidos y sin exigir commits firmados.

## En cada computadora

Si el Gitea usa un certificado de su propia autoridad, copia el certificado raíz a la computadora. Es un archivo `.crt` o `.pem`. Nunca copies su clave.

En la página, abre **Settings › Team and forges › Add your own Gitea**. Escribe la dirección, elige **It is on my own network** si es el caso, y **It uses our own certificate** si copiaste uno. Luego abre la fila del host, escribe el client ID como su **sign-in app** y haz clic en **Sign in**.

O escríbelo en tu archivo de ajustes e inicia sesión desde una terminal:

```jsonc
{
  "forge": {
    "git.example.lan": {
      "kind": "gitea",
      "client_id": "<the client ID>",
      "allow_private": true,
      "ca_file": "~/example-root.crt"
    }
  }
}
```

```sh
hae forge login git.example.lan
```

Omite `allow_private` si el Gitea está en internet, y `ca_file` si su certificado es de una autoridad pública. Si usa un puerto, escríbelo en el nombre: `"git.example.lan:3000"`.

## Compruébalo

```sh
hae forge check git.example.lan --repo ana/team-knowledge
```

Imprime una línea por cada cosa: los ajustes, la dirección, el certificado, la versión, tu sesión, tu papel en el repositorio y si git llega hasta él. Una línea que empieza con `fail` dice qué hacer.

## Claves

No agregues las claves del equipo a tu cuenta de Gitea. Ahí, una clave también abre el acceso por SSH. En su lugar, compárenlas:

- Quien dirige el equipo lee en voz alta su lead key, y cada integrante la escribe al unirse.
- `hae team join` imprime una línea para que la ejecute el líder, parecida a esta: `hae team roster add luis --key SHA256:…`

## Qué puede hacer la sesión

Gitea no tiene un permiso más limitado que pueda hacer push. La sesión puede leer y escribir todos los repositorios de tu cuenta. Para limitarla, crea en Gitea una cuenta para Haecceity que solo pueda escribir en el repositorio del equipo y leer los proyectos del equipo, e inicia sesión con ella.

## Lo que no funciona

- Un Gitea en una subcarpeta de la dirección, como `https://example.lan/gitea/`
- Un Gitea al que se llega por un número IPv6
- El certificado autofirmado del propio servidor. Usa la raíz de una autoridad.
- Forgejo con el inicio de sesión del navegador. Con un token de acceso quizá funcione; nadie lo ha probado.
- Desactivar la verificación del certificado
