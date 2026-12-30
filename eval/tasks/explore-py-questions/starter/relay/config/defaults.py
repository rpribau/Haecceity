"""The settings every profile starts from."""

DEFAULTS = {
    "retry.base": 2,  # seconds
    "retry.cap": 120,  # seconds
    "retry.lanes": 1,
    "retry.tries": 6,
    "ingest.strict": True,
    "ingest.max_bytes": 262_144,
    "dead.prefix": "dlq",
    "dead.keep_days": 14,
}
