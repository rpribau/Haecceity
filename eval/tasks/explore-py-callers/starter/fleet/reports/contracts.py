"""Contract customers, one line each."""

from fleet.billing.contracts import monthly_total
from fleet.billing.flat import base_rate


def line(customer, deliveries):
    return f"{customer}: {len(deliveries)} x {base_rate(customer)} = {monthly_total(customer, deliveries)}"
