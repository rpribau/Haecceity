import configparser
from pathlib import Path

DEFAULTS = Path(__file__).with_name("defaults.ini")


def load(path=DEFAULTS):
    parser = configparser.ConfigParser()
    with open(path, encoding="utf-8") as f:
        parser.read_file(f)
    return parser


def allowed_formats(cfg=None):
    cfg = cfg or load()
    return [f.strip() for f in cfg["export"]["formats"].split(",") if f.strip()]


def default_format(cfg=None):
    cfg = cfg or load()
    fmt = cfg["export"]["default_format"].strip()
    if fmt not in allowed_formats(cfg):
        raise ValueError(f"default_format {fmt!r} is not in formats")
    return fmt


def summary_top(cfg=None):
    cfg = cfg or load()
    return cfg["summary"].getint("top")
