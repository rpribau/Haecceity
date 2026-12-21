from decimal import Decimal

from ..errors import InvalidBasket
from ..money import money

# Percent off the seat price.
CONCESSIONS = {"senior": Decimal("25"), "student": Decimal("25"), "child": Decimal("50")}


def concession_price(unit, concession):
    if concession is None:
        return unit
    if concession not in CONCESSIONS:
        raise InvalidBasket(f"unknown concession {concession!r}")
    return money(unit * (100 - CONCESSIONS[concession]) / 100)
