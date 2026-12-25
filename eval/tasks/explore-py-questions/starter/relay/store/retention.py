"""How long dead messages are kept."""


def expired(age_days, settings):
    return age_days > settings["dead.keep_days"]
