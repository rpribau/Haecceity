"""Messages that were never delivered."""

from relay.config.regions import home


def queue_for(region, settings):
    return f"{settings['dead.prefix']}.{home(region)}"
