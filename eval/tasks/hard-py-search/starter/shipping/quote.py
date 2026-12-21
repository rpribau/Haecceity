from dataclasses import dataclass, field
from decimal import Decimal

from .address import make_address
from .carriers import service_for
from .dimweight import chargeable_kg
from .models import Address, Parcel
from .rates import base_rate
from .rounding import money
from .surcharges import apply_surcharges
from .validate import validate_parcel
from .vat import vat_rate
from .zones import zone_for

WAREHOUSE = Address("GB", "M1 1AE")


@dataclass
class QuoteContext:
    dest: Address
    parcel: Parcel
    service: object
    zone: str
    kg: float
    base: Decimal


@dataclass
class Quote:
    service: str
    zone: str
    chargeable_kg: float
    base: Decimal
    surcharges: list = field(default_factory=list)
    net: Decimal = Decimal("0")
    vat: Decimal = Decimal("0")
    gross: Decimal = Decimal("0")


def quote(country, postcode, parcel, service="standard", origin=WAREHOUSE):
    dest = make_address(country, postcode)
    validate_parcel(parcel)
    zone = zone_for(origin, dest)
    svc = service_for(service, zone)
    kg = chargeable_kg(parcel, svc.mode)
    base = money(base_rate(zone, kg) * Decimal(svc.multiplier))
    ctx = QuoteContext(dest, parcel, svc, zone, kg, base)
    lines = [(name, money(amount)) for name, amount in apply_surcharges(ctx)]
    net = base + sum((amount for _, amount in lines), Decimal("0"))
    vat = money(net * vat_rate(dest.country))
    return Quote(svc.code, zone, kg, base, lines, net, vat, net + vat)
