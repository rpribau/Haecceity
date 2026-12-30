"""Invoices of contract customers."""

from .flat import base_rate, is_contract


def monthly_total(customer, deliveries):
    """A flat price per delivery, whatever the distance."""
    if not is_contract(customer):
        raise ValueError(f"no contract: {customer}")
    return base_rate(customer) * len(deliveries)
