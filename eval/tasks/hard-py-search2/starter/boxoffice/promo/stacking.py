from ..catalog import slot_of


# Matinee concession seats are already our cheapest, so a promo code never stacks with them.
def stacks(line):
    return not (slot_of(line.sku) == "matinee" and line.concession is not None)
