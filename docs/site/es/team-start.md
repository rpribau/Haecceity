# Iniciar un equipo o unirte a uno

Un equipo comparte en qué trabajaron los chats de sus integrantes: qué archivos, branches, commits y tarjetas. No comparte ninguna conversación, salvo que alguien elija un fragmento de la suya. Todo viaja por un repositorio de git del propio equipo, en GitHub o en [tu Gitea](team-gitea.md). No hay un servidor de Haecceity.

Esta parte es experimental.

## Inicia uno

1. En GitHub, crea un repositorio vacío para el equipo, por ejemplo `acme/team-knowledge`. Lo normal es que sea privado.
2. Abre la página en uno de los proyectos del equipo: `hae serve --open`.
3. Haz clic en **Team** y luego en **Sign in**. GitHub te pide un código que la página te muestra.
4. Escribe la dirección del repositorio vacío y haz clic en **Look at this repository**. Haecceity muestra cada paso que daría y todavía no escribe nada.
5. Léelo hasta el final y haz clic en **Start the team**.

<!-- figure: el lugar Team con el plan para iniciar un equipo, leído hasta el final -->

El resultado muestra tu **lead key**, una línea que empieza con `SHA256:`. Con eso quedas como líder del equipo.

6. Agrega a tu cuenta de GitHub la clave pública que imprime, con el tipo **Signing Key**. Así los programas de los demás confían en lo que firmas.
7. En GitHub, protege el branch `main` del repositorio del equipo: exige un historial lineal y no permitas force push.

## Invita a alguien

Haecceity no envía invitaciones. Dale a la persona acceso de escritura al repositorio del equipo en GitHub, y mándale la dirección y tu lead key.

## Únete a uno

1. Abre la página en uno de tus proyectos y haz clic en **Team**.
2. Inicia sesión, haz clic en **Invited to a team? Join it** y escribe la dirección y la lead key.
3. Lee el plan y haz clic en **Join the team**.
4. Agrega a tu cuenta de GitHub la clave que imprime, como **Signing Key**.

Abre un chat nuevo: ya está en el equipo.

## Desde un shell

Lo mismo con comandos. Para iniciar uno:

```sh
hae forge login github.com
hae team init https://github.com/acme/team-knowledge --as github.com/ana
```

```text
team repository ready: https://github.com/acme/team-knowledge (branch main)
your lead key: SHA256:jCQ1KFxIedREiyimmz/f1/yCvuLhx0y8dYFC17ZHKQQ
```

Para unirte:

```sh
hae forge login github.com
hae team join https://github.com/acme/team-knowledge --as github.com/luis --lead-key SHA256:jCQ1…
```

Si el comando no dice que agregó el equipo a tus ajustes, agrégalo tú y reinicia `hae`:

```jsonc
{ "team": { "repository": "https://github.com/acme/team-knowledge" } }
```

## Qué proyectos abarca

Un equipo iniciado desde la página abarca el repositorio en el que estabas. Uno iniciado con `hae team init` abarca todo lo que tiene el dueño del repositorio del equipo, aquí `acme`. Solo se pueden publicar los chats de esos repositorios, y el tablero solo muestra sus issues.

Un líder agrega más:

```sh
hae team roster scope add github.com/acme
hae team roster scope add repo:github.com/acme-labs/tools
```

## Qué puede hacer la sesión

A GitHub se le piden `repo` y `read:org`. Para repositorios privados no hay nada más limitado, así que la sesión puede leer y escribir todos los repositorios a los que tú tienes acceso. El token está en `~/.local/share/hae/forge-auth/`, y los comandos del agente no lo pueden leer.

Para usar un token tuyo, ponlo en una variable y nómbrala: `"forge": { "github.com": { "token_env": "GITHUB_TOKEN" } }`.

`hae forge status` muestra dónde tienes sesión. `hae forge logout github.com` la cierra.

## Límites

- Un equipo por persona.
- GitHub, y Gitea 1.23 o más reciente. GitLab no. Un GitHub Enterprise en una red privada tampoco.
- Un equipo no se puede deshacer desde Haecceity. Borra el repositorio en GitHub.
- Cuando alguien se va, quítale el acceso en GitHub y ejecuta `hae team remove <login>`. Conserva la copia que ya tiene.
