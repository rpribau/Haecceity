"""The annual table, from the monthly ones."""

from . import monthly


def build(months):
    rows = [row for deliveries in months for row in monthly.build(deliveries)]
    return {"trips": len(rows), "billed": sum(r[1] for r in rows), "old_price": sum(r[2] for r in rows)}
