from decimal import Decimal

# Shipping to an EU or world address from the UK is zero-rated.
VAT_RATES = {"GB": Decimal("0.20")}


def vat_rate(dest_country):
    return VAT_RATES.get(dest_country, Decimal("0"))
