from decimal import Decimal

from .base import Shop

GB = Shop(region="GB", currency="GBP", sku_suffix="", booking_fee=Decimal("1.25"), venue="ROYAL")
