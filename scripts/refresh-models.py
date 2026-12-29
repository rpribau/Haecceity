#!/usr/bin/env python3
"""Refresh data/models-dev.json, the trimmed models.dev snapshot built into hae (PV2).

Downloads https://models.dev/api.json (or reads a local copy given as the first argument),
keeps only the providers hae ships (nvidia, openrouter, openai, anthropic), only text chat
models, and only the fields hae reads: the context window, the output limit, tool calling,
reasoning, whether temperature is accepted, and whether pictures are. The MIT notice of models.dev goes into the file.

Haecceity never fetches models.dev at runtime; measured built-in profiles win over this data
(crates/hae-provider/src/profile.rs).

With --keep-missing, an entry the file already has and models.dev no longer lists stays as it is
(a provider, a proxy or a local endpoint may still serve it): use it for a release. Without it the
file is exactly what models.dev lists.

Usage: python3 -I scripts/refresh-models.py [--keep-missing] [api.json]
"""

import datetime
import json
import pathlib
import sys
import urllib.request

URL = "https://models.dev/api.json"
PROVIDERS = ["nvidia", "openrouter", "openai", "anthropic"]
OUT = pathlib.Path(__file__).resolve().parent.parent / "data" / "models-dev.json"
NOTICE = """MIT License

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
SOFTWARE."""


def load(argv):
    if len(argv) > 1:
        return json.loads(pathlib.Path(argv[1]).read_text())
    request = urllib.request.Request(URL, headers={"User-Agent": "hae-refresh-models"})
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.load(response)


def is_chat(model):
    modalities = model.get("modalities") or {}
    return "text" in (modalities.get("output") or ["text"]) and model.get("type", "chat") in (
        "chat",
        "text",
    )


def trim(model):
    limit = model.get("limit") or {}
    row = {}
    if limit.get("context"):
        row["context"] = int(limit["context"])
    if limit.get("output"):
        row["output"] = int(limit["output"])
    for key in ("tool_call", "reasoning", "temperature"):
        if isinstance(model.get(key), bool):
            row[key] = model[key]
    inputs = (model.get("modalities") or {}).get("input")
    if isinstance(inputs, list):
        row["images"] = "image" in inputs
    return row


def main(argv):
    keep = "--keep-missing" in argv
    data = load([a for a in argv if a != "--keep-missing"])
    old = json.loads(OUT.read_text())["providers"] if keep else {}
    providers = {}
    for provider in PROVIDERS:
        models = (data.get(provider) or {}).get("models") or {}
        providers[provider] = {
            model_id: trim(model)
            for model_id, model in sorted(models.items())
            if is_chat(model) and trim(model).get("context")
        }
        missing = {i: row for i, row in old.get(provider, {}).items() if i not in providers[provider]}
        providers[provider] = dict(sorted({**providers[provider], **missing}.items()))
        if missing:
            print(f"kept, not on models.dev: {provider} {', '.join(sorted(missing))}")
    snapshot = {
        "source": URL,
        "fetched": datetime.date.today().isoformat(),
        "fields": "context and output in tokens; tool_call, reasoning, temperature as models.dev states them; images: a picture is among its input kinds",
        "license": NOTICE,
        "providers": providers,
    }
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_text(json.dumps(snapshot, indent=1, sort_keys=False) + "\n")
    counts = ", ".join(f"{p} {len(m)}" for p, m in providers.items())
    print(f"wrote {OUT} ({counts})")


if __name__ == "__main__":
    main(sys.argv)
