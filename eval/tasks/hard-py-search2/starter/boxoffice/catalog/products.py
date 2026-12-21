from dataclasses import dataclass
from typing import Optional


@dataclass(frozen=True)
class Product:
    name: str
    category: str  # "show", "tour" or "merch"
    slot: Optional[str] = None  # "evening", "matinee" or "daytime"


# Keyed by catalogue SKU; the shops add their own suffix (see skus.py).
PRODUCTS = {
    "SHOW-EVENING": Product("Evening performance", "show", "evening"),
    "SHOW-MATINEE": Product("Matinee", "show", "matinee"),
    "SHOW-PREVIEW": Product("Preview", "show", "evening"),
    "TOUR-BACKSTAGE": Product("Backstage tour", "tour", "daytime"),
    "PROGRAMME": Product("Programme", "merch"),
}
