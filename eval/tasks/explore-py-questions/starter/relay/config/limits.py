"""What no profile may pass."""

CEILINGS = {"retry.cap": 180, "retry.tries": 12, "ingest.max_bytes": 1_048_576}


def clamp(settings):
    for key, ceiling in CEILINGS.items():
        settings[key] = min(settings[key], ceiling)
    return settings
