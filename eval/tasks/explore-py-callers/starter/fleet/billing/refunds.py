"""Refunds of late deliveries."""

from fleet.billing import rates

LATE_AFTER = 45


def share(minutes_late):
    if minutes_late < LATE_AFTER:
        return 0.0
    return min(1.0, minutes_late / 180)


def refund_amount(delivery, minutes_late):
    """Old deliveries were charged by distance only, so they are refunded so."""
    paid = rates.legacy_rate(delivery["km"], delivery["kind"])
    return round(paid * share(minutes_late))
