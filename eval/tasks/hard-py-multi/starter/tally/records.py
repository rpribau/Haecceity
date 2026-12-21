import json


def load_records(path):
    """Reads a JSON array of flat objects. Returns (records, columns) with columns in first-seen order."""
    with open(path, encoding="utf-8") as f:
        records = json.load(f)
    if not isinstance(records, list) or not all(isinstance(r, dict) for r in records):
        raise ValueError(f"{path}: expected a JSON array of objects")
    columns = []
    for r in records:
        for key in r:
            if key not in columns:
                columns.append(key)
    return records, columns


def counts(records, column):
    """Value -> number of records, most common first, ties by first appearance."""
    out = {}
    for r in records:
        v = r.get(column)
        out[v] = out.get(v, 0) + 1
    return sorted(out.items(), key=lambda kv: -kv[1])
