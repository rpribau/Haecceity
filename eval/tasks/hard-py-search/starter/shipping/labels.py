from .currency import format_money


def label_lines(name, address, q):
    """Text for the parcel label and the packing slip footer."""
    return [
        name.upper(),
        f"{address.postcode}  {address.country}",
        f"{q.service.upper()}  {q.chargeable_kg:g} KG",
        f"PAID {format_money(q.gross)}",
    ]
