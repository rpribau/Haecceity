"""Northline sends its own price list."""

NORTHLINE_KM = 120


def legacy_rate(km):
    """Northline's old list, not ours."""
    return km * NORTHLINE_KM


def northline_cost(km, contract):
    return legacy_rate(km) if contract == "old" else km * 110 + 250
