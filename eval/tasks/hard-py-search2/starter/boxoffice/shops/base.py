from dataclasses import dataclass
from decimal import Decimal


@dataclass(frozen=True)
class Shop:
    region: str
    currency: str
    sku_suffix: str
    booking_fee: Decimal
    venue: str
