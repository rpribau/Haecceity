from .products import PRODUCTS
from .skus import canonical_sku

OTHER = "other"


def _product(sku):
    return PRODUCTS.get(canonical_sku(sku))


def category_of(sku):
    p = _product(sku)
    return p.category if p else OTHER


def slot_of(sku):
    p = _product(sku)
    return p.slot if p else None


def product_name(sku):
    p = _product(sku)
    return p.name if p else sku
