"""Prices a planned route, leg by leg."""

from .tariffs import TARIFFS
from .zones import zone_of


def price_leg(leg, tariff):
    price = TARIFFS[tariff]
    if tariff == "zone":
        return price(leg["km"], leg["kind"], zone_of(leg["to"]))
    return price(leg["km"], leg["kind"])


def price_route(route):
    return sum(price_leg(leg, route.get("tariff", "zone")) for leg in route["legs"])
