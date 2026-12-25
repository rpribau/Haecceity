"""The HTTP side: a message in, a status out."""

from .errors import IngestError
from .replies import status_of
from .stages import STAGES


def receive(message, settings, seen, enqueue):
    try:
        for stage in STAGES:
            stage(message, settings, seen)
    except IngestError as e:
        return status_of(e, settings)
    enqueue(message)
    return 202
