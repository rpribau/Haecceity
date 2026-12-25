"""Invoices: one line per delivery."""

from fleet.billing.rates import legacy_rate, minimum, zone_rate


def line_total(delivery):
    if delivery.get("zone") is None:
        return minimum(legacy_rate(delivery["km"], delivery["kind"]))
    return minimum(zone_rate(delivery["km"], delivery["kind"], delivery["zone"]))


def total(deliveries):
    return sum(line_total(d) for d in deliveries)


def tax(amount, percent=21):
    return round(amount * percent / 100)
