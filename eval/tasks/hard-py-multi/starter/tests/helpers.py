import io
import json
import os
import tempfile

RECORDS = [
    {"id": 1, "name": "Ada", "team": "core", "score": 9.0, "active": True},
    {"id": 2, "name": "Lin, Grace", "team": "web", "score": 7.5, "active": False},
    {"id": 3, "name": "Bo \"B\" Ek", "team": "core", "score": None},
]


def records_file(records=RECORDS):
    fd, path = tempfile.mkstemp(suffix=".json")
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(records, f)
    return path


def run_cli(argv):
    from tally.cli import main

    out = io.StringIO()
    main(argv, out)
    return out.getvalue()
