"""Money helpers for billing."""


class MoneyError(ValueError):
    pass


def percent_of(cents, percent):
    """`percent` % of `cents`, rounded half up to a whole cent."""
    if not isinstance(cents, int) or not isinstance(percent, int):
        raise MoneyError("cents and percent must be integers")
    sign = -1 if cents < 0 else 1
    return sign * ((abs(cents) * percent + 50) // 100)


def format_cents(cents):
    sign = "-" if cents < 0 else ""
    return f"{sign}£{abs(cents) // 100}.{abs(cents) % 100:02d}"
