from ..money import ZERO


def booking_fee(shop, lines):
    """One booking fee per order, none for an empty basket."""
    return shop.booking_fee if lines else ZERO
