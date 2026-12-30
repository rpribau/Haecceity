"""The monthly table: what each van trip would have cost at the old price."""

from functools import partial

from fleet.billing import base_rate
from fleet.billing.invoice import line_total

_van = partial(base_rate, kind="van")


def _row(delivery):
    return delivery["id"], line_total(delivery), _van(delivery["km"])


def build(deliveries):
    return [_row(d) for d in deliveries if d["kind"] == "van"]
