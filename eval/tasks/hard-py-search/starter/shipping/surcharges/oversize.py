from decimal import Decimal

OVERSIZE_SIDE_CM = 100
OVERSIZE_FEE = Decimal("9.00")


def oversize_surcharge(ctx):
    if ctx.parcel.longest_side_cm > OVERSIZE_SIDE_CM:
        return ("oversize", OVERSIZE_FEE)
    return None
