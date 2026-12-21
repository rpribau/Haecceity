from .fuel import fuel_surcharge
from .oversize import oversize_surcharge
from .remote import remote_surcharge

# Order matters only for how the lines are listed on the quote.
SURCHARGES = (fuel_surcharge, remote_surcharge, oversize_surcharge)


def apply_surcharges(ctx):
    lines = []
    for surcharge in SURCHARGES:
        line = surcharge(ctx)
        if line is not None:
            lines.append(line)
    return lines
