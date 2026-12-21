from ..catalog import unit_price
from ..models import PricedLine
from ..money import money
from .concessions import concession_price


def price_line(shop, line):
    unit = concession_price(unit_price(shop.region, line.sku), line.concession)
    return PricedLine(line, unit, money(unit * line.qty))
