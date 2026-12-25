"""Where a customer's data lives."""

ALIASES = {"eu": "eu-west", "us": "us-east", "uk": "eu-west"}
# Data centres that were closed, and where their queues went.
MOVED = {"eu-west": "eu-central", "us-west": "us-east"}


def home(region):
    region = ALIASES.get(region, region)
    return MOVED.get(region, region)
