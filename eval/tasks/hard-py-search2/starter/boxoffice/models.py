from dataclasses import dataclass, field
from datetime import date
from decimal import Decimal
from typing import Optional


@dataclass(frozen=True)
class Line:
    sku: str  # the shop's own SKU
    qty: int
    concession: Optional[str] = None  # "senior", "student", "child" or None


@dataclass
class Basket:
    shop: str  # "GB" or "IE"
    lines: list
    on: date  # the performance date
    code: Optional[str] = None


@dataclass(frozen=True)
class PricedLine:
    line: Line
    unit: Decimal
    amount: Decimal


@dataclass
class Total:
    currency: str
    subtotal: Decimal
    discount: Decimal
    fee: Decimal
    total: Decimal
    vat: Decimal
    lines: list = field(default_factory=list)
