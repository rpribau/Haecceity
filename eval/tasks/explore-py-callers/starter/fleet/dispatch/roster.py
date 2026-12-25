"""Drivers and their shifts."""

SHIFTS = {"early": (6, 14), "late": (14, 22)}


def on_shift(drivers, hour):
    return [d["name"] for d in drivers if SHIFTS[d["shift"]][0] <= hour < SHIFTS[d["shift"]][1]]
