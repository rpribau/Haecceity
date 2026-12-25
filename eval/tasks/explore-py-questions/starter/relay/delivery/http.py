"""The answers of a customer's system that count as delivered."""

ACCEPTED = {200, 201, 202, 204}
# A customer that answers 409 has the message already.
ALREADY_THERE = {208, 409}


def delivered(status):
    return status in ACCEPTED or status in ALREADY_THERE
