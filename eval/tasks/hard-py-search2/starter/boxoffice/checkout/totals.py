from ..models import Total
from ..money import ZERO
from ..pricing import price_line
from ..pricing.fees import booking_fee
from ..pricing.vat import vat_included
from ..promo import discount_for
from ..shops import get_shop


def total(basket):
    shop = get_shop(basket.shop)
    priced = [price_line(shop, line) for line in basket.lines]
    subtotal = sum((p.amount for p in priced), start=ZERO)
    discount = discount_for(basket.code, priced, basket.on, shop)
    fee = booking_fee(shop, basket.lines)
    gross = subtotal - discount + fee
    return Total(shop.currency, subtotal, discount, fee, gross, vat_included(gross, shop.region), priced)
