from dataclasses import dataclass
from datetime import date
from decimal import Decimal

from ..errors import UnknownCode


@dataclass(frozen=True)
class PromoCode:
    code: str
    percent: Decimal
    categories: tuple
    shops: tuple
    starts: date
    ends: date  # inclusive


CODES = {
    "EARLYBIRD": PromoCode("EARLYBIRD", Decimal("20"), ("show",), ("GB", "IE"), date(2026, 1, 1), date(2026, 3, 31)),
    "TOURS10": PromoCode("TOURS10", Decimal("10"), ("tour",), ("GB", "IE"), date(2026, 1, 1), date(2026, 12, 31)),
    "FRIENDS": PromoCode("FRIENDS", Decimal("15"), ("show", "tour"), ("GB",), date(2026, 1, 1), date(2026, 12, 31)),
}


def find_code(text):
    code = CODES.get(text.strip().upper())
    if code is None:
        raise UnknownCode(f"{text!r} is not a valid code")
    return code
