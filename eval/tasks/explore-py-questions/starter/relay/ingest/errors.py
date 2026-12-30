"""Why a message is not taken."""


class IngestError(Exception):
    status = 400


class Malformed(IngestError):
    status = 422


class TooLarge(IngestError):
    status = 413


class Replay(IngestError):
    status = 409
