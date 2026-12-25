"""The status a sender gets for a message that was not taken."""

from .errors import Replay


def status_of(error, settings):
    # Senders that retry on any error would loop on a replay, so it can be answered as done.
    if isinstance(error, Replay) and not settings["ingest.strict"]:
        return 208
    return error.status
