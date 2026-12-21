from decimal import Decimal

from .base import Shop

IE = Shop(region="IE", currency="EUR", sku_suffix="-IE", booking_fee=Decimal("1.50"), venue="QUAY")
