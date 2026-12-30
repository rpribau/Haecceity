"""Zones by postcode. Before zones, legacy_rate(km) priced everything by distance."""

PREFIXES = {"10": "A", "11": "A", "12": "B", "20": "C"}


def zone_of(postcode):
    return PREFIXES.get(postcode[:2], "C")


def explain(postcode):
    zone = zone_of(postcode)
    return f"zone {zone}: the fee replaces what legacy_rate(km) could not know"
