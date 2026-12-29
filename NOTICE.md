# Notice: third-party text in Haecceity

Haecceity is MIT licensed (see `LICENSE`). Parts of its prompts and tool descriptions are copied or adapted
from **OpenCode** (https://github.com/sst/opencode, now https://github.com/anomalyco/opencode), which is MIT licensed.
The MIT licence asks that its copyright notice and permission notice accompany copies of substantial portions; they
are reproduced below. Crate dependencies are listed separately in `THIRD-PARTY-LICENSES.md`.

## What is derived from OpenCode

Each constant below carries the comment `Text derived from OpenCode (MIT licence): see NOTICE.md.` "Share" is the
part of the constant's 6-word runs found in the OpenCode source named (measured 2026-11-20; the rest is Haecceity's
own wording). Versions: V1 = tag `v1.19.5` (commit `810c0eba1a7348036f8bdf61e6632d0c36c6876c`), DEV = commit
`f5ca39a97d5118c2d8af676fdfed93951ba3375c`, v0.15 = tag `v0.15.0` (commit `0d21164255d67edc2f7bc233f8c7e1fe1ce870b8`).

| File | Constant | OpenCode source | Share |
|---|---|---|---|
| `crates/hae-core/src/prompt.rs` | `MAX_STEPS_PROMPT` | DEV `packages/core/src/session/runner/max-steps.ts` (also used by V1) | 100 % |
| `crates/hae-core/src/prompt.rs` | `BASE_PROMPT` | DEV `packages/core/src/session/runner/prompt/system.txt` | 64 % |
| `crates/hae-core/src/compaction.rs` | `COMPACTION_PROMPT` | V1 `packages/opencode/src/agent/prompt/compaction.txt` | 92 % |
| `crates/hae-core/src/compaction.rs` | `CONTINUE_PROMPT` | V1 `packages/opencode/src/session/compaction.ts` | 100 % |
| `crates/hae-core/src/compaction.rs` | `SUMMARY_PROMPT` | DEV `packages/core/src/session/compaction.ts` (`SUMMARY_TEMPLATE` and rules) | 95 % |
| `crates/hae-tools/src/builtin/read.rs` | `DESCRIPTION` | V1 `packages/opencode/src/tool/read.txt` | 100 % |
| `crates/hae-tools/src/builtin/write.rs` | `DESCRIPTION` | V1 `packages/opencode/src/tool/write.txt` | 100 % |
| `crates/hae-tools/src/builtin/grep.rs` | `DESCRIPTION` | V1 `packages/opencode/src/tool/grep.txt` | 90 % |
| `crates/hae-tools/src/builtin/webfetch.rs` | `DESCRIPTION` | V1 `packages/opencode/src/tool/webfetch.txt` | 86 % |
| `crates/hae-tools/src/builtin/glob.rs` | `DESCRIPTION` | V1 `packages/opencode/src/tool/glob.txt` | 77 % |
| `crates/hae-tools/src/builtin/bash.rs` | `DESCRIPTION` | V1 `packages/opencode/src/tool/shell/shell.txt` and `shell/prompt.ts` | 76 % |
| `crates/hae-tools/src/builtin/list.rs` | `DESCRIPTION` | v0.15 `packages/opencode/src/tool/ls.txt` | 60 % |
| `crates/hae-tools/src/builtin/edit.rs` | `DESCRIPTION` | V1 `packages/opencode/src/tool/edit.txt` | 50 % |
| `crates/hae-tools/src/builtin/todo.rs` | `DESCRIPTION` | v0.15 `packages/opencode/src/tool/todowrite.txt` (opening paragraph; the rest is reworded) | 16 % |

Also following OpenCode V1: the tool names and the parameter names and descriptions (doc comments of the `*Args`
structs in `crates/hae-tools/src/builtin/`, for example `The absolute path to the file to modify`), and the list of
ignored directories in `crates/hae-tools/src/builtin/list.rs` (`IGNORE_PATTERNS`).

## OpenCode licence

Fetched on 2026-11-20 from https://raw.githubusercontent.com/sst/opencode/v1.19.5/LICENSE (tag `v1.19.5`, commit
`810c0eba1a7348036f8bdf61e6632d0c36c6876c`), 1065 bytes, sha256
`625f0f619133f89bbbb2abe37369613dfa1885eba1e50d02170deb62bb42cb6b`; the file at tag `v0.15.0` is identical.
Reproduced unmodified:

```text
MIT License

Copyright (c) 2025 opencode

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## models.dev data

`data/models-dev.json` is a trimmed copy of the models.dev model catalogue (https://models.dev/api.json, written by
`scripts/refresh-models.py`; fields `context`, `output`, `tool_call`, `reasoning`, `temperature`, `images` of the
`nvidia`, `openrouter`, `openai` and `anthropic` providers). models.dev (https://github.com/sst/models.dev) is MIT licensed; the
licence travels inside the file as its `license` key and is reproduced here unmodified:

```text
MIT License

Copyright (c) 2025 models.dev

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
