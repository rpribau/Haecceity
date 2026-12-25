"""Defaults, then the profile's chain, then the ceilings."""

from .defaults import DEFAULTS
from .limits import clamp
from .profiles import chain


def load(profile):
    settings = dict(DEFAULTS)
    for layer in chain(profile):
        settings.update({k: v for k, v in layer.items() if k != "parent"})
    return clamp(settings)
