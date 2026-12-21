from ..money import ZERO, money, percent_of
from .blackout import blacked_out
from .codes import find_code
from .eligibility import is_eligible
from .stacking import stacks
from .validity import is_valid_for


def discount_for(code_text, priced, on, shop):
    """The discount a promo code gives on a basket's priced lines."""
    if not code_text:
        return ZERO
    code = find_code(code_text)
    if not is_valid_for(code, shop.region, on):
        return ZERO
    total = ZERO
    for p in priced:
        if not is_eligible(code, p.line) or not stacks(p.line):
            continue
        if blacked_out(shop.region, p.line.sku, on):
            continue
        total += percent_of(p.amount, code.percent)
    return money(total)
