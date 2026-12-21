import math
from decimal import ROUND_HALF_UP, Decimal

PENNY = Decimal("0.01")


def round_up_to(value, step):
    """Rounds up to the next multiple of step: round_up_to(2.1, 0.5) == 2.5."""
    return math.ceil(round(value / step, 9)) * step


def money(value):
    """A Decimal rounded half up to the penny."""
    return Decimal(str(value)).quantize(PENNY, rounding=ROUND_HALF_UP)
