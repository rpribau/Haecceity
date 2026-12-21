import re

from .errors import InvalidAddress
from .models import Address

COUNTRIES = {"GB", "IE", "FR", "DE", "NL", "BE", "ES", "IT", "US", "CA", "AU"}

_UK_POSTCODE = re.compile(r"^([A-Z]{1,2})(\d[A-Z\d]?) ?(\d[A-Z]{2})$")


def normalize_postcode(country, postcode):
    """Uppercases and normalizes spacing. UK postcodes are validated and get one space before the inward code."""
    pc = " ".join(postcode.upper().split())
    if country != "GB":
        return pc
    m = _UK_POSTCODE.match(pc.replace(" ", ""))
    if not m:
        raise InvalidAddress(f"not a UK postcode: {postcode!r}")
    return f"{m.group(1)}{m.group(2)} {m.group(3)}"


def postcode_area(postcode):
    """The letters at the start of a UK postcode: "HS1 2AB" -> "HS", "W1A 1AA" -> "W"."""
    m = re.match(r"[A-Z]+", postcode)
    return m.group(0) if m else ""


def make_address(country, postcode):
    country = country.strip().upper()
    if country not in COUNTRIES:
        raise InvalidAddress(f"we do not ship to {country!r}")
    return Address(country, normalize_postcode(country, postcode))
