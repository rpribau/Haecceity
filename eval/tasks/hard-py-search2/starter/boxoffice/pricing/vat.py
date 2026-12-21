from decimal import Decimal

from ..money import money

# Prices include VAT; Ireland charges the reduced rate on admissions.
VAT_RATES = {"GB": Decimal("0.20"), "IE": Decimal("0.09")}


def vat_included(gross, region):
    rate = VAT_RATES[region]
    return money(gross * rate / (1 + rate))
