from decimal import Decimal

from ..zones import DOMESTIC, EUROPE, WORLD
from .bands import band_index

# Net prices in GBP per weight band (see bands.BANDS).
RATE_CARD = {
    DOMESTIC: ("4.20", "5.60", "7.90", "11.50", "16.00", "21.00"),
    EUROPE: ("9.50", "12.00", "17.50", "26.00", "38.00", "52.00"),
    WORLD: ("16.00", "22.00", "34.00", "55.00", "85.00", "120.00"),
}


def base_rate(zone, kg):
    return Decimal(RATE_CARD[zone][band_index(kg)])
