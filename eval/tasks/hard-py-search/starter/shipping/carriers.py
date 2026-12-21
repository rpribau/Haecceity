"""Service levels. Each service multiplies the base rate and picks a transport mode."""

from dataclasses import dataclass

from .errors import NoService
from .zones import DOMESTIC, EUROPE, WORLD


@dataclass(frozen=True)
class Service:
    code: str
    name: str
    multiplier: str  # a Decimal string
    mode: str
    zones: tuple


SERVICES = {
    "standard": Service("standard", "Standard (3-5 days)", "1.00", "road", (DOMESTIC, EUROPE)),
    "express": Service("express", "Express (next day)", "1.60", "air", (DOMESTIC, EUROPE)),
    "international": Service("international", "International air", "1.00", "air", (WORLD,)),
}


def service_for(code, zone):
    svc = SERVICES.get(code)
    if svc is None:
        raise NoService(f"unknown service {code!r}")
    if zone not in svc.zones:
        raise NoService(f"{svc.name} does not serve the {zone} zone")
    return svc
