# Releasing

Haecceity is published from an export of this repository. The public repository, `github.com/rpribau/Haecceity`,
holds only what [`scripts/public-tree.sh`](../scripts/public-tree.sh) exports: the committed tree of one commit, with
the internal paths removed and scanned for leaks. Each public commit is one such export, made by
[`scripts/public-commit.sh`](../scripts/public-commit.sh) as the owner's GitHub noreply address; no commit, branch or
object of this repository's history is ever pushed there.

A release is a tag `vX.Y.Z` on the public `main`. Pushing the tag runs
[`.github/workflows/release.yml`](../.github/workflows/release.yml), which builds four binaries on GitHub's runners
and leaves them on a **draft** release; the owner tries one and only then publishes it. Pushes to the public `main`
and to a `dev/` branch run [`ci.yml`](../.github/workflows/ci.yml) (format, clippy, tests, and the tests of `install.sh` and of the export, on
Linux and macOS).

**Manual tests do not block a tag.** For 0.3.0 the owner decided that the manual test sessions are not a condition
of the tag; they are run after it, and what they find goes into the next release.

## The public tree

`scripts/public-tree.sh <out-dir>` writes the tree of `HEAD` into `<out-dir>` (`git archive`, so nothing untracked,
ignored or uncommitted can enter), removes the paths of the list at the top of the script, drops every part of a
Markdown file marked private (between an HTML comment holding `private` and one holding `/private`), and then fails with `file:line` on any of:

- an absolute macOS home path (`/Users/<name>`, except made-up names such as `me` or `jane` in fixtures);
- an NVIDIA key shape (`nvapi-` and 64 random characters), a `Bearer` token shape, a private key (a header with a
  key body; the two test keys of `crates/hae-tools/tests/fixtures/` are allowed by name);
- an e-mail address other than a noreply one, a URL's credentials, an SSH remote or a fixture domain (`example.com`,
  `.test`, `.invalid`, …); the third-party notices are exempt from this rule only. The addresses of this
  repository's git identity are refused everywhere, notices included;
- a Markdown link to a path or heading that is not in the export, and a line of code that reads a removed path
  (`include_str!`, a `../` path, a file read): mark one that the code skips when the path is absent with
  `public-tree: optional` on its line;
- a 10-digit number in a team test or fixture that is not an obviously fake time near `1700000000`;
- any word of the file `HAE_PUBLIC_DENYLIST` names, if set (a private list kept outside the repository: use it for
  names that must never appear and that cannot be written here).

`<out-dir>` must not exist or be empty, and must be outside this repository. The script never runs git in it and
never pushes. `sh scripts/test-public-tree.sh` tests both scripts on a throwaway repository.

## Before a publication

On the commit to be exported, with `export PATH="$HOME/.cargo/bin:$PATH"`:

```sh
# 1. The gate, the install script against a fake release, the export's own tests.
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace --no-fail-fast
sh scripts/test-install.sh
sh scripts/test-public-tree.sh

# 2. The version is stated once, in the workspace Cargo.toml; the binary agrees.
grep -m1 '^version = ' Cargo.toml                    # version = "0.3.1"
cargo build --release --locked -p hae && target/release/hae --version

# 3. The changelog: rename "## [Unreleased]" to "## [<version>] - <today, UTC>". The text above the
#    release-notes-end marker becomes the release notes, so it must read well for a user.
grep -n '^## \[0.3.1\]' CHANGELOG.md

# 4. The desktop app against its budgets (macOS), on a quiet machine with the screen unlocked: it refuses to judge on a busy
#    one. The first line is the build it needs: the option gives the app, and nothing else, its test hooks.
cargo build --release -p hae -p hae-app --config 'profile.release.package.hae-app.debug-assertions=true'
python3 -I scripts/measure-app/measure.py
```

The tag must equal the workspace version or `release.yml` stops at its first step: the version bump and the
changelog cut are their own commit, made after the test rounds and before the export.

The version is three numbers, `X.Y.Z`, or those with a hyphen part (`0.3.3-prerelease-1`), which makes a pre-release. A stable release never has
anything after its numbers, no leading zero and no fourth number: every installed `hae` reads the tag strictly and would take any other form for "GitHub answered
something unexpected". The new one must be higher than every published one, because `hae update` refuses a downgrade. A tag is `v` and the version.

The bot page must answer 200 at the address in `hae-net`'s `BOT_URL`, with the text of [`BOT.md`](BOT.md):

```sh
curl -sS -o /dev/null -w '%{http_code}\n' "$(grep -o 'https://[^"]*' crates/hae-net/src/identity.rs | head -1)"   # 200
```

### The web bundle

`crates/hae-serve/web/` is the built web app, committed and embedded into the binary at compile time, so the release
builds need no Node and are reproducible from the tag. When `ui/` changed since the last release, prove the committed
bundle is those sources rebuilt:

```sh
HAE_UI_HOST_NODE=1 ui/tools/install.sh && HAE_UI_HOST_NODE=1 ui/tools/build.sh   # host Node 22.22+, no global install
git diff --exit-code crates/hae-serve/web                                        # the rebuild changed nothing
cargo test -p hae-serve --test web_assets                                         # BUILD.json names those sources
rm -rf ui/node_modules ui/test-results
```

A host build and a container build have not been compared byte for byte: if `git diff` fails only after a host
build, rebuild in the pinned container (`ui/tools/image.lock`) before concluding the sources differ.

### Licences

The project is MIT (`LICENSE`); every crate inherits `license = "MIT"` from the workspace.

```sh
python3 -I scripts/third-party-licenses.py --check || python3 -I scripts/third-party-licenses.py   # then commit
python3 -I scripts/third-party-licenses.py --npm crates/hae-serve/web/THIRD-PARTY.json               # exit 0
```

Each release archive carries `LICENSE`, `NOTICE.md`, `THIRD-PARTY-LICENSES.md` and the web UI's notices
(`WEB-UI-THIRD-PARTY-NOTICES.txt`) next to the binary. The list covers both programs, `hae` and `hae-app`.

### The desktop app

`install.sh` makes `~/Applications/Haecceity.app` on the person's Mac, from three files of the archive: `hae-app`,
`Info.plist` and `Haecceity.icns` (the last two are in [`packaging/macos/`](../packaging/macos)). It signs the app ad
hoc there, because the project has no Apple account, and starts it once, because macOS checks a new program for seconds
at its first start. **There is no `.app` to download:** a browser marks what it downloads, and macOS then refuses an app
that Apple has not checked. Everybody uses the install line.

- The bundle identifier, `app.haecceity.desktop`, is in `Info.plist` and in `install.sh` (`APP_ID`), which knows its own
  app by it. Change both together, and only before the first release that has the app: afterwards the script would take
  the installed app for the person's own and leave it there.
- The icons are drawn from the mark: `swift -O packaging/icon.swift docs/assets/logo.png packaging`. Do not pack the `.icns` with
  `iconutil`: it makes the file more than twice as heavy, and its 16 and 32 at 1x get a grey tray on macOS 26.
- Linux archives have no desktop app until its window passes its smoke test there. To add it, give the two Linux lines of
  the matrix in `release.yml` the `app` value that the comment above them names. `install.sh` then writes the menu entry.

## The export, checked on its own

Pick a folder outside this repository and outside any of its worktrees, then:

```sh
OUT=$HOME/src/haecceity-0.3.0                         # must not exist yet
sh scripts/public-tree.sh "$OUT"                     # "public-tree: clean"
cd "$OUT"
export CARGO_TARGET_DIR=$(mktemp -d)                  # keep build output out of the tree to be committed
cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings \
  && cargo test --workspace --locked --no-fail-fast
cargo test --locked -p hae-serve --test web_assets
sh scripts/test-install.sh && sh scripts/test-public-tree.sh
rm -rf "$CARGO_TARGET_DIR"; unset CARGO_TARGET_DIR
test ! -e .env && test ! -e .git && test ! -e target && echo ok
```

## First publication (0.3.0)

1. **The repository.** On GitHub, create `rpribau/Haecceity` **empty** (no README, licence or `.gitignore` from the
   form) and **private**. In the account's e-mail settings, keep the address private and turn on "Block command
   line pushes that expose my email": a commit with another address is then refused by the server.
2. **One commit**, as the noreply address (`<id>+rpribau@users.noreply.github.com`, shown in the account's e-mail
   settings; it is passed on the command line and written nowhere in this repository):

   ```sh
   sh scripts/public-commit.sh "$OUT" "<id>+rpribau@users.noreply.github.com" "Haecceity 0.3.0"
   git -C "$OUT" rev-list --all --count                      # 1
   git -C "$OUT" log --all --format='%ae %ce' | sort -u      # the noreply address, twice, only
   git -C "$OUT" for-each-ref                                # refs/heads/main only
   test ! -e "$OUT/.git/objects/info/alternates" && echo ok  # no borrowed object store
   ```

3. **Push `main` only.** The remote is added in `$OUT` and nowhere else: never to this repository or any of its
   worktrees, where one `git push --all` or `--mirror` would publish the whole private history.

   ```sh
   git -C "$OUT" remote add origin https://github.com/rpribau/Haecceity.git
   git -C "$OUT" push origin main                            # never --all, --mirror or --tags
   ```

   Look at the tree on GitHub, and wait for `ci` to finish on both runners (Actions tab). If it is red, fix the cause
   here, export again into a new folder and start again from step 2 with a new repository, or force-push the one
   commit of the new export (`git -C "$OUT2" push --force origin main`) while the repository is still private and
   untagged.
4. **Make it public** (Settings → General → Danger Zone → Change visibility). Then, under Settings → Code security,
   enable **Private vulnerability reporting** (it is what `SECURITY.md` and the issue template's security link point
   at), and **Secret scanning** with **Push protection**. Issues stay on. Outside pull requests are not accepted in
   0.3.x: `CONTRIBUTING.md` says so and they are closed unreviewed.
5. **Tag** the one commit and push the tag:

   ```sh
   git -C "$OUT" tag -a v0.3.0 -m "Haecceity 0.3.0"
   git -C "$OUT" push origin v0.3.0
   ```

6. **The draft release.** `release.yml` (below) leaves a draft named `Haecceity 0.3.0` with four archives and
   `SHA256SUMS`. Try one binary and publish it (next section).
7. Keep `$OUT` as the public clone: later releases are committed there (or in a fresh clone of it).

## The draft release

The workflow, on a pushed tag `v*`:

1. checks that the tag equals the workspace version (`v` + `version` in `Cargo.toml`), or stops;
2. creates a draft release titled `Haecceity <version>` whose notes are the changelog section's text above the
   release-notes-end marker plus the install line; a version with a pre-release part (a hyphen, as
   `0.3.1-prerelease-1`) is created as a **pre-release**, which GitHub never makes "latest", and its install line
   names the version (`HAE_VERSION=<version> sh`), since `install.sh` alone installs the latest release;
3. builds `cargo build --release --locked -p hae` with [the release mark](#the-mark-and-the-update), on macOS with `-p hae-app` (both without their symbols), on `macos-15` (aarch64-apple-darwin), `macos-15-intel`
   (x86_64-apple-darwin), `ubuntu-22.04` (x86_64-unknown-linux-gnu) and `ubuntu-22.04-arm`
   (aarch64-unknown-linux-gnu), runs `hae-app --version`, `hae --version` and `hae doctor` (in an empty home: no key, exit 1 is
   expected), reports the macOS signature (the release is unsigned: the arm64 linker signs ad hoc by itself, the x86_64
   binary carries none, and no step requires one), and uploads
   `hae-<version>-<target>.tar.gz`, which holds the folder `hae-<version>-<target>/` with `hae`, the licence files and, on macOS, the desktop app's three files:
   the names `install.sh` downloads;
4. downloads the four archives back from the draft, names any target whose archive is missing (it also runs after a
   failed build, for that), and uploads one `SHA256SUMS` over them (`sha256sum` format, the
   lines `install.sh` reads).

### The mark and the update

An installed `hae` asks once a day which release is the latest, and `hae update` installs it. What a release must give for that:

- **The mark.** `HAE_RELEASE: "1"` in the `env` of the step `Build` of `release.yml`, and only there: not for the whole workflow, not in `ci.yml`, not on a developer's
  machine. Without it the program believes that it was built from source: it tells nobody of a newer version and never updates itself, for as long as people keep it.
  The step "The built binary runs" guards it: `hae doctor` must have the row `update` and must not say `built from source` (on the runner it says `off (CI)`).
- **`install.sh` in the tag.** `hae update` runs the installer of the new tag, from
  `https://raw.githubusercontent.com/rpribau/Haecceity/refs/tags/v<version>/install.sh`, at most 256 KiB. A fault in it reaches everyone who updates to that version.
- **The repository's owner and name do not change.** They are inside every installed `hae`, which does not follow GitHub's redirect of a renamed repository: all of
  them would go silent for good, though the install line would still work.
- **`Policy` and the launcher's arguments only grow** ([`ARCHITECTURE.md`](ARCHITECTURE.md) §5, "New versions and updates").
- **When Linux gets its desktop app**, the release notes say to run the install line once: `hae update` adds no app where there is none.

**The first real update must be tried by hand.** No test has asked GitHub, and no program with the mark ran before the first release that has it. An update needs an
installed release with the mark and a stable one above it: a pre-release of a version does (`HAE_VERSION=<pre-release>` before `sh`), once that version is published.
First, two questions to GitHub:

```sh
# 1. The Location of releases/latest is exactly https://github.com/rpribau/Haecceity/releases/tag/v<version>.
curl -sSI https://github.com/rpribau/Haecceity/releases/latest | grep -i '^location:'
# 2. The installer of a tag is served: 200.
curl -sS -o /dev/null -w '%{http_code}\n' https://raw.githubusercontent.com/rpribau/Haecceity/refs/tags/v<version>/install.sh
```

Then, with that pre-release or an older release installed: `hae update --check`, `hae update`, `hae --version` in a terminal, and **Update** in the desktop app. If line 1 or 2 differs, `hae update` says that it could not check or could not fetch
the installer, and the install line is the way until a release mends it.

If a job fails, fix the cause here, delete the draft and the tag (`git -C "$OUT" push --delete origin v0.3.0`,
`git -C "$OUT" tag -d v0.3.0`), publish a fixed commit (later releases, below) and tag again.

Then, by hand:

1. On the release page, open the draft and download the archive for your machine and `SHA256SUMS`.
2. Check it and run it:

   ```sh
   shasum -a 256 -c SHA256SUMS --ignore-missing          # Linux: sha256sum -c SHA256SUMS --ignore-missing
   tar -xzf hae-0.3.0-aarch64-apple-darwin.tar.gz
   xattr -d com.apple.quarantine hae-0.3.0-aarch64-apple-darwin/hae 2>/dev/null   # macOS, browser downloads only
   ./hae-0.3.0-aarch64-apple-darwin/hae --version
   ./hae-0.3.0-aarch64-apple-darwin/hae doctor
   ```

   Then a short session in a real project with your usual provider. The desktop app of a draft can be tried from the
   archive's folder with `./hae-app <project folder>` (remove its mark first, as above); the icon, only after the
   release is published, because `install.sh` cannot read a draft.
3. Publish the draft (the **Publish release** button). Only a published release is "latest", so `install.sh`
   installs it from then on. Check with the one-liner from the README in a clean account or container; on a Mac, open
   Haecceity from `~/Applications` too.

## Later releases

Development stays in this repository. For each release:

1. Here: the work, the checks of "Before a publication", the version bump and the changelog cut, committed on `main`.
2. Export into a new folder and check it ("The export, checked on its own").
3. Replace the public clone's files with the export, and commit:

   ```sh
   PUB=$HOME/src/haecceity                               # the public clone (step 7 above, or a fresh clone)
   git -C "$PUB" pull --ff-only
   rsync -a --delete --exclude=/.git "$OUT/" "$PUB/"
   git -C "$PUB" status --short                          # read it: only the changes of this release
   sh scripts/public-commit.sh "$PUB" "<id>+rpribau@users.noreply.github.com" "Haecceity X.Y.Z"
   git -C "$PUB" push origin main
   ```

4. Wait for `ci`, then tag `vX.Y.Z` in `$PUB`, push the tag, and follow "The draft release".

Never fetch, cherry-pick or merge between this repository and the public one: a patch carried by git brings its
author line, and a fetch brings objects. Copy files only, through the export.

## After

- Start a new `## [Unreleased]` section at the top of `CHANGELOG.md` with the first change.
- If a step of this page was wrong, fix this page in the same commit as the next release.

## What has not run yet

Both workflows have run for every published release. Not tried by anyone: the update of an installed `hae` from GitHub ([above](#the-mark-and-the-update)). Not tried by a person: the desktop app's window on Linux, which no
release has until its test on the public CI passes, and the install line on a clean Mac account with the app.
