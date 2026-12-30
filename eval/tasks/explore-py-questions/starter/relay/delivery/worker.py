"""One message until it is delivered or given up."""

from . import backoff, deadletter


def deliver(message, send, settings, sleep, park):
    for attempt in range(settings["retry.tries"]):
        if send(message):
            return True
        sleep(backoff.wait(attempt, settings))
    park(deadletter.queue_for(message["region"], settings), message)
    return False
