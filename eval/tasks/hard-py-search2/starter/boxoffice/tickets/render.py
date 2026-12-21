from ..catalog import product_name
from ..catalog.venues import VENUES


def ticket_text(venue, line, seat, barcode):
    v = VENUES[venue]
    return "\n".join([v.name.upper(), product_name(line.sku), f"ROW {seat[0]} SEAT {seat[1]}", barcode])
