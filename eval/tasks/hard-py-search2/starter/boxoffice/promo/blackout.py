from datetime import date

from ..catalog import slot_of

# No code discounts on matinees during the school mid-term breaks: those sell out anyway.
BLACKOUTS = {
    "GB": ((date(2026, 2, 16), date(2026, 2, 20)), (date(2026, 10, 26), date(2026, 10, 30))),
    "IE": ((date(2026, 2, 16), date(2026, 2, 20)), (date(2026, 10, 26), date(2026, 10, 30))),
}


def blacked_out(region, sku, on):
    return slot_of(sku) == "matinee" and any(a <= on <= b for a, b in BLACKOUTS.get(region, ()))
