from decimal import Decimal

FUEL_PERCENT = {"road": Decimal("5"), "air": Decimal("12")}


def fuel_surcharge(ctx):
    """A percentage of the base rate that depends on the transport mode."""
    return ("fuel", ctx.base * FUEL_PERCENT[ctx.service.mode] / 100)
