from .rounding import round_up_to

# Volumetric divisor in cm^3 per kg; road services use a more generous one.
DIVISOR = {"road": 6000, "air": 5000}


def volumetric_kg(parcel, mode="road"):
    return parcel.volume_cm3 / DIVISOR[mode]


def chargeable_kg(parcel, mode="road"):
    """The greater of actual and volumetric weight, rounded up to the next 0.5 kg."""
    return round_up_to(max(parcel.weight_kg, volumetric_kg(parcel, mode)), 0.5)
