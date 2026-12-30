# A team on your own Gitea

You need Gitea 1.23 or newer, reached over HTTPS by a name, at the root of its address. Everything in [Start or join a team](team-start.md) applies. This page has what is different.

## Once, by the administrator

1. Set `ROOT_URL` to the address that people type, for example `https://git.example.lan/`.
2. In **Site Administration › Applications**, create an OAuth2 application. Name it `Haecceity`, set the redirect URI to `http://127.0.0.1/callback`, and turn **Confidential Client** off. Give the **client ID** to the team. It is not a secret.
3. Create an empty private repository for the team and give the members write access.
4. Protect its branch `main`: allow pushes for people with write access, no force push, no protected file patterns, no required signed commits.

## On each computer

If the Gitea uses a certificate from your own authority, copy the root certificate to the computer. It is a `.crt` or `.pem` file. Never copy its key.

In the page, open **Settings › Team and forges › Add your own Gitea**. Enter the address, choose **It is on my own network** if it is, and **It uses our own certificate** if you copied one. Then open the host's row, enter the client ID as its **sign-in app**, and click **Sign in**.

Or write it in your settings file and sign in from a terminal:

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

Leave out `allow_private` for a Gitea on the public internet, and `ca_file` when its certificate is a normal one. Write the port in the name if it has one: `"git.example.lan:3000"`.

## Check it

```sh
hae forge check git.example.lan --repo ana/team-knowledge
```

It prints one line for each thing: the settings, the address, the certificate, the version, your sign-in, your role in the repository, and whether git reaches it. A line that starts with `fail` says what to do.

## Keys

Do not add the team's keys to your Gitea account. There, a key also opens SSH access. Compare them instead:

- The lead reads out the lead key, and each member enters it when they join.
- `hae team join` prints a line for the lead to run, which looks like this: `hae team roster add luis --key SHA256:…`

## What the sign-in can do

Gitea has no narrower permission that can push. The sign-in can read and write every repository of your account. To limit it, make a Gitea account for Haecceity that can only write to the team repository and read the team's projects, and sign in with that one.

## Not supported

- A Gitea in a subfolder of an address, such as `https://example.lan/gitea/`
- A Gitea reached by an IPv6 number
- The self-signed certificate of the server itself. Use the root of an authority.
- Forgejo with the browser sign-in. With an access token it may work; nobody has tried it.
- Turning the certificate check off
