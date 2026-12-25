"""Rates per kilometre, in cents."""

PER_KM = {"van": 95, "truck": 140, "bike": 40}
ZONE_FEE = {"A": 0, "B": 350, "C": 900}


def legacy_rate(km, kind="van"):
    """The old rate: distance only. To be deleted."""
    return round(km * PER_KM[kind])


def zone_rate(km, kind="van", zone="A"):
    """The new rate: distance and the zone's fee."""
    return round(km * PER_KM[kind]) + ZONE_FEE[zone]


def minimum(amount, floor=500):
    # legacy_rate had no minimum; this one is applied by the caller.
    return max(amount, floor)
