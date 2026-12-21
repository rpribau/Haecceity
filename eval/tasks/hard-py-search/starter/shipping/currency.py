from decimal import Decimal

SYMBOLS = {"GBP": "£", "EUR": "€", "USD": "$"}


def format_money(amount, currency="GBP"):
    """format_money(Decimal("1234.5")) == "£1,234.50"."""
    sign = "-" if amount < 0 else ""
    return f"{sign}{SYMBOLS[currency]}{abs(Decimal(amount)):,.2f}"
