"""The tariffs a route may name."""

from fleet.billing import flat, rates

TARIFFS = {
    "distance": rates.legacy_rate,
    "zone": rates.zone_rate,
}

FLAT = {"contract": flat.base_rate}


def names():
    return sorted([*TARIFFS, *FLAT])
