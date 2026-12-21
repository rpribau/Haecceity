from decimal import Decimal

from ..errors import UnknownProduct

# Seat prices per shop, keyed by the shop's own SKU, VAT included.
PRICES = {
    "GB": {
        "SHOW-EVENING": "32.00",
        "SHOW-MATINEE": "24.00",
        "SHOW-PREVIEW": "18.00",
        "TOUR-BACKSTAGE": "12.00",
        "PROGRAMME": "6.00",
    },
    "IE": {
        "SHOW-EVENING-IE": "36.00",
        "SHOW-MATINEE-IE": "26.00",
        "SHOW-PREVIEW-IE": "20.00",
        "TOUR-BACKSTAGE-IE": "14.00",
        "PROGRAMME-IE": "7.00",
    },
}


def unit_price(region, sku):
    try:
        return Decimal(PRICES[region][sku])
    except KeyError:
        raise UnknownProduct(f"{sku} is not sold in the {region} shop") from None
