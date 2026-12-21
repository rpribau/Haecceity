from collections import defaultdict
from decimal import Decimal


def takings_by_currency(totals):
    out = defaultdict(lambda: Decimal("0.00"))
    for t in totals:
        out[t.currency] += t.total
    return dict(out)


def discount_rate(totals):
    gross = sum((t.subtotal for t in totals), Decimal("0"))
    given = sum((t.discount for t in totals), Decimal("0"))
    return (given / gross).quantize(Decimal("0.001")) if gross else Decimal("0")
