"""Shipping zones and remote areas."""

from .address import postcode_area

DOMESTIC = "domestic"
EUROPE = "europe"
WORLD = "world"

EUROPE_COUNTRIES = frozenset({"IE", "FR", "DE", "NL", "BE", "ES", "IT"})

# UK postcode areas the carriers treat as remote: Highlands and Islands, Isle of Arran, Northern Ireland.
REMOTE_AREAS = frozenset((
    "IV", "KW", "PA", "PH", "ZE",
    "HS",
    "KA", "BT",
))


def zone_for(origin, dest):
    if dest.country == origin.country:
        return DOMESTIC
    if dest.country in EUROPE_COUNTRIES:
        return EUROPE
    return WORLD


def is_remote(address):
    return address.country == "GB" and postcode_area(address.postcode) in REMOTE_AREAS
