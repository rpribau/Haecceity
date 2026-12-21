from .base import Shop
from .gb import GB
from .ie import IE

SHOPS = {s.region: s for s in (GB, IE)}


def get_shop(region):
    return SHOPS[region]


__all__ = ["Shop", "SHOPS", "get_shop"]
