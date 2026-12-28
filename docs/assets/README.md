# Images of the README

Every image in this folder but the mark is made from the product, by a command below. Nothing is drawn by hand and
nothing is copied from a test baseline.

`logo.png` (720×589) is the project's mark and the one exception: two portraits drawn by a local image model, one
given a mosaic mask and one pixelated, printed as two inks (black and `#C8371F`) on paper `#f6f6f6`. It has no light
and dark pair: the paper is part of it.

All web images show the real web UI (`crates/hae-serve/web/`, the bundle the binary embeds) running on the mock wire of
the end-to-end suite (`ui/e2e/mock-wire.ts`) and its fixtures: the data is scripted, there is no model behind it. The
names in them are invented (`acme/billing`, `alice`, `bob`); the Knowledge page shows the suite's sample map, which is
shaped like this repository's, so its numbers (for example "18,800 in the store") are the sample's.

| File | Shows | Made by |
|---|---|---|
| `web-chat-{dark,light}.png` (1440×960) | A finished turn: the request, the work grouped under it, the diff, the harness's `Checked` line | `readme-shots.shots.ts`, shot `web-chat` |
| `web-turn.png` (1100×680, animated PNG) | The same turn arriving, one frame every 0.7 s, the last held 4 s | `readme-anim.shots.ts`, joined by `tools/frames_to_apng.py` |
| `web-knowledge-{dark,light}.png` (1600×1040) | The Knowledge page on a package: the drawn graph, the tree, the details and evidence | shot `web-knowledge` (one row of the suite's hostile-text fixture is removed from the tree before the shot) |
| `web-team-{dark,light}.png` (1440×900) | The Team place's board (experimental) | shot `web-team` |
| `web-ask-{dark,light}.png` (1440×560) | A permission ask in place | shot `web-ask` |
| `web-settings-{dark,light}.png` (1440×900) | Settings, Providers and keys (config paths shortened to `~`) | shot `web-settings` |
| `web-past-chat-{dark,light}.png` (1600×1040) | A past chat on the Knowledge page: its turns, and the file, commit and note it produced | shot `web-past-chat` (the fixtures' hostile chat is forgotten first with `/knowledge forget`, and the hostile package row is removed) |
| `web-team-start-{dark,light}.png` (1440×1100) | The Team place with no team: the start form and the people of the clone's history | shot `web-team-start` (`team-start-fixtures.ts`) |
| `web-setup-{dark,light}.png` (1200×800), `web-setup-key-{dark,light}.png` (1200×640) | The guided set-up: choosing a provider, then the key step with the field empty | shots `web-setup`, `web-setup-key` (`setup-fixtures.ts`) |
| `web-first-run.png` (1100×720, animated PNG) | The set-up from its first page to a first answer, one frame every 1.5 s, the last held 4 s | `readme-anim.shots.ts`, test "the first run", joined by `tools/frames_to_apng.py` |
| `web-connections-{dark,light}.png` (1440×900) | Settings, Connections: a server from the MCP Registry before it is added | shot `web-connections` (`catalog-fixtures.ts`) |
| `tui-first-run-{dark,light}.svg` | The terminal UI at first run (no key), 80×24 | `tools/snapshot_to_svg.py` on `hae_tui__first_run__tests__readme_first_run_{dark,light}.snap` |
| `tui-empty-{dark,light}.svg` | The terminal UI's empty screen in a project, 80×24 | `tools/snapshot_to_svg.py` on `hae_tui__tests__readme_empty_{dark,light}.snap` |
| `tui-ask-{dark,light}.svg` | A turn at work and the edit it waits on, in place of its row, 80×24 | `tools/snapshot_to_svg.py` on `hae_tui__tests__readme_ask_{dark,light}.snap` |

The terminal images are frames the real TUI draws in tests (`readme_first_run` in `first_run_tests.rs`, `readme_images` in
`tests.rs`), in true colour, once with the dark and once with the light theme of TUI-DESIGN §3.3. Each is kept as a
styled snapshot (`crates/hae-tui/src/snapshots/`, ratatui's `Buffer` as Debug prints it: the cells and every style
change), and the converter draws the cells in their colours and weights (bold, dim, italic, reverse) on the web
design's paper. Blank rows above the first text are cut. The project `tamarind`, its counts and the turn are test
data.

## Retake the web images

The suite runs on the host's Node (22.22 or newer) and the installed Google Chrome with `HAE_UI_HOST_NODE=1`: no
global install, no package scripts, no browser download. From the repository root:

```sh
export HAE_UI_HOST_NODE=1
ui/tools/install.sh                     # once: npm ci --ignore-scripts into ui/node_modules (gitignored)
ui/tools/node.sh npx playwright test --config e2e/playwright.shots.config.ts readme-shots     # the 20 PNGs

rm -rf /tmp/hae-frames                  # the animations: frames first, then one file each
HAE_FRAMES_DIR=/tmp/hae-frames ui/tools/node.sh npx playwright test --config e2e/playwright.shots.config.ts readme-anim
python3 -I docs/assets/tools/frames_to_apng.py 700 docs/assets/web-turn.png /tmp/hae-frames/*.png
python3 -I docs/assets/tools/frames_to_apng.py 1500 docs/assets/web-first-run.png /tmp/hae-frames/first-run/*.png

rm -rf ui/node_modules ui/test-results  # when done
```

`e2e/playwright.shots.config.ts` matches only `*.shots.ts`, so the suite (`ui/tools/e2e.sh mock`) never runs these
files and they never touch the baselines in `ui/e2e/visual.spec.ts-snapshots/`. If the UI changes, retake all of them:
the shots follow their pages, and the frames follow the chat and the set-up. Two runs can differ only in the sidebar's
"Yesterday" or "Earlier" headings (the time of day) and in pixel noise: keep the committed file then.

## Retake the terminal images

The images follow the snapshots, so retake them when the terminal UI's look changes the snapshot files
(`cargo test -p hae-tui`, then accept the new `.snap` files as the repository does):

```sh
S=crates/hae-tui/src/snapshots
python3 -I docs/assets/tools/snapshot_to_svg.py $S/hae_tui__first_run__tests__readme_first_run docs/assets/tui-first-run
python3 -I docs/assets/tools/snapshot_to_svg.py $S/hae_tui__tests__readme_empty docs/assets/tui-empty
python3 -I docs/assets/tools/snapshot_to_svg.py $S/hae_tui__tests__readme_ask docs/assets/tui-ask
```

The converter takes a snapshot name without its `_dark.snap`/`_light.snap` suffix (one plain `.snap` file still works
and is drawn in one colour). If the snapshot names change, change the three commands. The README's `hae doctor` and `hae knowledge` blocks are real output
of the binary with an empty home folder and no key; run them again after a change to either command.
