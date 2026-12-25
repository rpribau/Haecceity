"""How long to wait before the next try."""


def lane_cap(settings):
    """The lanes share the cap: two lanes try twice as often."""
    return settings["retry.cap"] // settings["retry.lanes"]


def wait(attempt, settings):
    return min(settings["retry.base"] * 2**attempt, lane_cap(settings))
