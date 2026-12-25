"""Quotes given on the phone."""

from fleet.billing import base_rate, zone_rate


def quick_quote(km):
    """A price before the address is known."""
    return base_rate(km, "van")


def full_quote(km, zone):
    return zone_rate(km, "van", zone)
