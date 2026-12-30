"""The checks of a message, in order."""

from relay.store.seen import AlreadyClaimed

from .errors import Malformed, Replay, TooLarge


def size(message, settings, seen):
    if len(message.get("body", "")) > settings["ingest.max_bytes"]:
        raise TooLarge


def shape(message, settings, seen):
    if not message.get("id") or not message.get("region"):
        raise Malformed


def once(message, settings, seen):
    try:
        seen.claim(message["id"])
    except AlreadyClaimed as e:
        raise Replay from e


STAGES = [size, shape, once]
