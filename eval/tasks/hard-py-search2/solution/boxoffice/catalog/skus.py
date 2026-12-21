"""Shop SKUs. The Irish shop sells the catalogue products under SKUs with a region suffix."""

REGION_SUFFIXES = ("-IE",)


def regional_sku(sku, suffix):
    """regional_sku("SHOW-EVENING", "-IE") == "SHOW-EVENING-IE"."""
    return f"{sku.strip().upper()}{suffix}"


def canonical_sku(sku):
    """The catalogue SKU behind a shop SKU: "SHOW-EVENING-IE" -> "SHOW-EVENING"."""
    sku = sku.strip().upper()
    for suffix in REGION_SUFFIXES:
        if sku.endswith(suffix):
            return sku[: -len(suffix)]
    return sku
