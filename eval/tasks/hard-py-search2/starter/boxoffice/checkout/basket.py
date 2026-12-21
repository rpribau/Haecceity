from ..catalog.skus import regional_sku
from ..errors import InvalidBasket
from ..models import Basket, Line
from ..shops import get_shop

MAX_TICKETS = 10


def make_basket(region, items, on, code=None):
    """items: (catalogue SKU, qty) or (catalogue SKU, qty, concession) tuples."""
    shop = get_shop(region)
    lines = []
    for item in items:
        sku, qty, concession = (*item, None) if len(item) == 2 else item
        if qty < 1:
            raise InvalidBasket(f"quantity must be at least 1 for {sku}")
        lines.append(Line(regional_sku(sku, shop.sku_suffix), qty, concession))
    if sum(line.qty for line in lines) > MAX_TICKETS:
        raise InvalidBasket(f"at most {MAX_TICKETS} items per order")
    return Basket(region, lines, on, code)
