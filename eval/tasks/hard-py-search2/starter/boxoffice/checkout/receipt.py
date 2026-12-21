from ..catalog import product_name
from ..currency import format_money


def receipt_lines(t):
    out = []
    for p in t.lines:
        extra = f" ({p.line.concession})" if p.line.concession else ""
        out.append(f"{p.line.qty} x {product_name(p.line.sku)}{extra}  {format_money(p.amount, t.currency)}")
    if t.discount:
        out.append(f"Discount  -{format_money(t.discount, t.currency)}")
    out.append(f"Booking fee  {format_money(t.fee, t.currency)}")
    out.append(f"Total  {format_money(t.total, t.currency)} (incl. VAT {format_money(t.vat, t.currency)})")
    return out
