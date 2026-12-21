import argparse
import sys

from . import config
from .exporters import get_exporter
from .records import counts, load_records

FORMAT_HELP = {
    "json": "a JSON array, one object per record",
    "tsv": "tab-separated, one header line",
    "csv": "comma-separated, one header line",
}


def build_parser():
    formats = config.allowed_formats()
    missing = [f for f in formats if f not in FORMAT_HELP]
    if missing:
        raise RuntimeError(f"no help text for format(s): {', '.join(missing)}")
    epilog = "formats:\n" + "\n".join(f"  {f:6} {FORMAT_HELP[f]}" for f in formats)
    parser = argparse.ArgumentParser(prog="tally")
    sub = parser.add_subparsers(dest="command", required=True)
    exp = sub.add_parser("export", help="export records in another format", epilog=epilog,
                         formatter_class=argparse.RawDescriptionHelpFormatter)
    exp.add_argument("--format", choices=formats, default=config.default_format())
    exp.add_argument("path")
    top = sub.add_parser("top", help="most common values of a column")
    top.add_argument("column")
    top.add_argument("path")
    top.add_argument("-n", type=int, default=config.summary_top())
    return parser


def main(argv=None, out=None):
    out = out or sys.stdout
    args = build_parser().parse_args(argv)
    records, columns = load_records(args.path)
    if args.command == "export":
        out.write(get_exporter(args.format)(records, columns))
    else:
        for value, n in counts(records, args.column)[: args.n]:
            out.write(f"{n}\t{value}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
