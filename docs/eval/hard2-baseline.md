# Nemotron eval: hard-cpp-long2 and hard-py-search2 baseline

**Date:** 2026-11-13. **Harness:** `nemo` built once from `ea8a366` with `cargo build --release` (`crates/` is
unchanged from `8106035`, the tuning-4 eval). The binary was copied to a temp dir, and every run used that copy
through `eval/run.sh --nemo <copy> hard-cpp-long2 hard-py-search2`. Each task ran in a fresh temp dir with `--auto`,
40 steps and 600 s (from each `task.json`). The raw logs are in `eval/results/hard2-*/` (gitignored). A scan of all
of them for `nvapi-` and `Bearer` found nothing.

**Why:** at about 90% pass rate with 24 runs per model, the hard tier can only detect a very large effect (round 4:
Fisher p = 1.0). hard-cpp-long passed in 5-7 steps, and only one run ever hit its duplicate-line trap. hard-py-search
failed once, for a mangled path, never for the search ([tuning4.md](tuning4.md), "Harden cpp-long and py-search
now?"). This round adds harder versions of both as new task ids. The old tasks are byte-for-byte unchanged.

## The new tasks

| Task | Kind | What the agent must do |
|---|---|---|
| hard-cpp-long2 | long-file | `manifest.cpp` has 1,377 lines and 20 near-identical record blocks (12 v1 and 8 v2), each with encode, decode, describe and validate. Three v2 decoders (`ParcelV2`, `ShipmentV2`, `CrateV2`) read `volume_ml` before `weight_g`, while their encoders write weight first. That 2-line sequence occurs **10 times**: 3 bugs and 7 correct. Even the 3-line form with the preceding `r.label = rd.str();` matches 4 times. The visible test catches only `ShipmentV2`. **Decoy:** `ToteV2` reads volume first too, and its struct declares weight first, exactly like the bugs, but its encoder also writes volume first: that is the tote scanners' wire order. A hidden test checks round trips of all 20 types and the exact wire bytes of `ParcelV2`, `ShipmentV2`, `ToteV2` and `CrateV2`. So it catches a missed site, a decoy "fix", and a fix made on the encoder side. |
| hard-py-search2 | search | A 52-file `boxoffice` package (two web shops, GB and IE). Two Dublin matinee seats with code EARLYBIRD get no discount. The cause is `canonical_sku` in `catalog/skus.py`: `sku.rstrip("-IE")` strips a character set, so `SHOW-MATINEE-IE` becomes `SHOW-MATIN`, the product lookup misses, and the category falls back to `other`. The call chain is test → `checkout.totals.total` → `promo.engine.discount_for` → `promo.eligibility.is_eligible` → `catalog.lookup.category_of` → `catalog.skus.canonical_sku`. Grepping the symptom words finds the **decoys** first: `promo/stacking.py` ("a promo code never stacks with" matinee concessions), `promo/blackout.py` (no code discounts on matinees at mid-term) and the EARLYBIRD dates in `promo/codes.py`. skus.py contains none of the symptom words, and the visible tests even pass `canonical_sku("SHOW-EVENING-IE")`. Hidden tests check that the tour SKU `TOUR-BACKSTAGE-IE` also resolves (this catches a matinee-only patch), that stacking and the blackout still apply in Dublin, the code's end date, and the category restriction. |

Both prompts read like user reports. hard-py-search2 names no file. hard-cpp-long2 names `manifest.cpp`, as the
other long-file tasks do, but not the blocks. Both name the visible test command.

**Runner change (`eval/run.py`):** an optional `hidden/` directory per task. It is copied into the workdir after the
protected files are restored and before `check` runs, so the agent never sees it. `--verify` adds it too, both for the
starter and for starter+solution. Its file names, and the `run_hidden` binary, are kept out of `diff.txt`. Tasks
without `hidden/` behave exactly as before.

`eval/run.sh --verify --tier hard`: all 10 hard tasks are `ok` (the starter fails and starter+solution passes), in
24 s. `eval/run.sh --verify` on the base tier is `ok` for the 8 tasks with a local toolchain; C# and Go are SKIPPED,
as before. One wrong solution was checked by hand: changing ToteV2 to struct order in both encode and decode passes
the visible tests and fails the hidden one.

## API budget and endpoint errors

There were 16 `nemo run` invocations: Ultra ×3 and Lightning ×3 over the 2 tasks, run as 6 suites at the same time,
plus 2 Lightning suites rerun one after the other. Ultra was healthy: 0, 0, 4 and 1 rate-limit retries, all
recovered.

**Lightning was throttled hard** when the 6 suites ran at the same time.
- **Endpoint fails, not counted:** in run 2 and run 3, 3 tasks ended `failed: rate limited: Too Many Requests` after
  1-6 steps with no edit. Lightning 2 hard-py-search2 is listed separately below.
- **Timeout:** Lightning 2 hard-py-search2 hit the **600 s timeout** after 51 rate-limit retries, with no edit. The
  time went to waiting on the endpoint, so I count it as an endpoint failure as well.
- **Reruns:** Lightning runs 2 and 3 were rerun one after the other (`hard2-lightning2b`, `hard2-lightning3b`). The
  reruns are the runs counted below.
- **Lightning 1 counts as two passes, ended by the endpoint.** cpp-long2 ended `failed: rate limited` at step 18
  (35 retries, 590 s), and py-search2 ended at the **600 s timeout** (40 retries). In both, the fix was already in
  place, and the check passed.

## Results

| Task | Ultra | Lightning |
|---|---|---|
| hard-cpp-long2 | **3/3** | **3/3** |
| hard-py-search2 | **3/3** | **3/3** |

Model ids: Ultra is `nvidia/nemotron-3-ultra-550b-a55b`, Lightning is `nvidia/nemotron-3.5-lightning-30b-a3b`.

### Per run

| Task | Model, run | Result | Steps | Tool calls (err) | Prompt tok | Compl tok | Reasoning tok | Wall s | End |
|---|---|---|---|---|---|---|---|---|---|
| hard-cpp-long2 | Ultra 1 | PASS | 20 | 21 (0) | 613,033 | 11,106 | 7,961 | 222.8 | completed |
| hard-cpp-long2 | Ultra 2 | PASS | 16 | 17 (0) | 454,523 | 7,453 | 4,727 | 137.6 | completed |
| hard-cpp-long2 | Ultra 3 | PASS | 19 | 20 (0) | 587,934 | 7,536 | 4,662 | 130.8 | completed |
| hard-cpp-long2 | Lightning 1 | PASS | 18 | 17 (0) | 545,925 | 20,682 | 8,197 | 590.3 | rate limited (after the fix) |
| hard-cpp-long2 | Lightning 2 (rerun) | PASS | 16 | 15 (0) | 414,681 | 16,858 | 13,679 | 306.1 | completed |
| hard-cpp-long2 | Lightning 3 (rerun) | PASS | 13 | 12 (0) | 282,305 | 11,997 | 9,286 | 265.1 | completed |
| hard-py-search2 | Ultra 1 | PASS | 25 | 24 (0) | 251,410 | 5,364 | 3,062 | 149.6 | completed |
| hard-py-search2 | Ultra 2 | PASS | 31 | 30 (0) | 334,388 | 12,951 | 10,118 | 301.9 | completed |
| hard-py-search2 | Ultra 3 | PASS | 27 | 26 (0) | 287,592 | 8,516 | 5,221 | 228.4 | completed |
| hard-py-search2 | Lightning 1 | PASS | 35 | 34 (0) | 403,251 | 23,349 | 17,987 | 600.0 | timeout (after the fix) |
| hard-py-search2 | Lightning 2 (rerun) | PASS | 29 | 28 (0) | 309,263 | 9,087 | 5,454 | 382.5 | completed |
| hard-py-search2 | Lightning 3 (rerun) | PASS | 30 | 29 (1) | 334,240 | 9,373 | 5,380 | 264.9 | completed |

There were no model failures, so there is no failure mode to report. The only tool error was Lightning 3 (rerun)
py-search2: `File not found` for a guessed path, `boxoffice/checkout/models.py`. It recovered on the next step.

### How the runs solved them

- **hard-cpp-long2:** all 6 runs ran the test, grepped for the v2 decoders (`decode_.*_v2` or `V2 decode`), read
  each v2 block next to its encoder, and fixed exactly the 3 swapped pairs in 3 edits. There were **0
  multiple-match errors**: every `oldString` carried enough context. No run touched ToteV2 or an encoder.
- **hard-py-search2:** all 6 runs ran the tests and then read most of the package (18-24 `read` calls). Then they
  ran a one-line `canonical_sku` / `rstrip` experiment and replaced `rstrip(suffix)` with `[:-len(suffix)]` or
  `removesuffix`. No run edited stacking, blackout or codes.

The new tasks are harder in cost, not in pass rate. Compared with the old tasks in
[hard-baseline.md](hard-baseline.md):

| Task | Ultra steps | Lightning steps |
|---|---|---|
| cpp-long | 5-7 | 7-13 |
| cpp-long2 | 16-20 | 13-18 |
| py-search | 10-12 | 9-18 |
| py-search2 | 25-31 | 29-35 |

## Do the new tasks discriminate?

**No. Ultra is 3/3 on both, and Lightning is 3/3 on both.** The target was Ultra between 1/3 and 2/3, so neither
task meets it. Like their predecessors, both only measure cost (steps, tokens, wall time), at about 2.5-3× the steps
of the old versions. Neither trap fired.

- **cpp-long2:** the prompt gave the method away. "The v2 records", "not only shipments" and "check every record
  type" amount to "grep the 8 v2 decoders and compare each with its encoder". The models did exactly that, and this
  comparison also clears ToteV2.
- **py-search2:** the package is small (791 lines), so reading all of it fits in about 20 steps. Once read,
  `rstrip` with a multi-character argument is a well-known Python pitfall that stands out. The grep decoys never came
  into play, because no run started with grep.

**What I would change (as hard-cpp-long3 / hard-py-search3, keeping these two for comparison):**
1. **cpp:** drop the "check every record type" and Marseille sentences, and keep only the shipment symptom. Spread
   the 3 sites across both families (1 v1 and 2 v2) and over 2 bug classes: a decode swap, plus one `validate` that
   uses a neighbour's limit constant, caught only by a hidden test. Then `grep _v2` no longer lists the sites.
   Move ToteV2's encoder behind a shared helper defined elsewhere in the file, so clearing the decoy costs a lookup.
2. **py:** make the cause invisible to reading, so the agent has to run code. Put the shop suffix in data (an INI or
   JSON shop config, for example `"-IE "` with a trailing space, which `strip()` handles in one path but not in
   another), or use an import-order override in a registry. Grow the package to about 5k lines, so reading
   everything no longer fits in 40 steps. Drop the "works on evening shows" contrast.
3. **Measure with at least 3 runs per model,** and run the Lightning suites one after the other. Running all 6
   suites at the same time drew sustained 429s from the endpoint (up to 51 retries per task).

I did not make a re-measured "easier" variant: the brief asks for that only when a task is unsolvable, and both were
solved in every run.
