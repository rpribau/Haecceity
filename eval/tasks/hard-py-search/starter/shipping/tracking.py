"""Tracking numbers: 2 letters, 9 digits with a mod-11 check digit, then "GB"."""

import re

_WEIGHTS = (8, 6, 4, 2, 3, 5, 9, 7)
_FORMAT = re.compile(r"^[A-Z]{2}(\d{8})(\d)GB$")


def check_digit(serial):
    total = sum(int(d) * w for d, w in zip(serial, _WEIGHTS))
    c = 11 - total % 11
    return {10: 0, 11: 5}.get(c, c)


def is_valid(number):
    m = _FORMAT.match(number)
    return bool(m) and check_digit(m.group(1)) == int(m.group(2))


def make(prefix, serial):
    serial = f"{serial:08d}"
    return f"{prefix}{serial}{check_digit(serial)}GB"
