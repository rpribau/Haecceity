"""Exporters turn records into text. Each takes (records, columns) and returns a str."""

import csv
import io
import json

from . import config


def _cell(value):
    """Text for one value in a delimited export: None is empty, bools are lowercase, floats drop a trailing .0."""
    if value is None:
        return ""
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, float) and value.is_integer():
        return str(int(value))
    return str(value)


def export_json(records, columns):
    rows = [{c: r.get(c) for c in columns} for r in records]
    return json.dumps(rows, indent=2, ensure_ascii=False) + "\n"


def export_tsv(records, columns):
    def clean(value):
        return _cell(value).replace("\t", " ").replace("\n", " ")

    lines = ["\t".join(columns)]
    lines += ["\t".join(clean(r.get(c)) for c in columns) for r in records]
    return "\n".join(lines) + "\n"


def export_csv(records, columns):
    buf = io.StringIO()
    writer = csv.writer(buf, lineterminator="\n")
    writer.writerow(columns)
    writer.writerows([_cell(r.get(c)) for c in columns] for r in records)
    return buf.getvalue()


EXPORTERS = {
    "json": export_json,
    "tsv": export_tsv,
    "csv": export_csv,
}


def get_exporter(name):
    if name not in config.allowed_formats() or name not in EXPORTERS:
        raise KeyError(f"unknown export format {name!r}")
    return EXPORTERS[name]
