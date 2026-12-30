"""Profiles, each over its parent."""

PROFILES = {
    "dev": {"parent": None, "retry.cap": 15, "retry.tries": 2},
    "cloud": {"parent": None, "ingest.strict": False, "retry.cap": 600, "dead.prefix": "relay-dead"},
    "staging": {"parent": "cloud", "ingest.strict": True, "dead.prefix": "staging-dead"},
    "prod": {"parent": "cloud", "retry.lanes": 2, "retry.tries": 9},
}


def chain(name):
    """The profile and its parents, the oldest first."""
    out = []
    while name is not None:
        out.insert(0, PROFILES[name])
        name = PROFILES[name]["parent"]
    return out
