"""Ids of messages already taken."""


class AlreadyClaimed(KeyError):
    """The id was taken before."""


class Seen:
    def __init__(self):
        self._ids = set()

    def claim(self, message_id):
        if message_id in self._ids:
            raise AlreadyClaimed(message_id)
        self._ids.add(message_id)
