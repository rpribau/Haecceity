"""Flat prices for contract customers."""

CONTRACTS = {"hospital": 1200, "school": 800}


def base_rate(customer):
    """The contract's flat price; not a rate per kilometre."""
    return CONTRACTS[customer]


def is_contract(customer):
    return customer in CONTRACTS
