from decimal import Decimal

from ..zones import is_remote

REMOTE_FEE = Decimal("6.50")


def remote_surcharge(ctx):
    """A flat fee for remote UK postcode areas."""
    if is_remote(ctx.dest):
        return ("remote area", REMOTE_FEE)
    return None
