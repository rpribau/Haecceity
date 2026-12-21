from dataclasses import dataclass


@dataclass(frozen=True)
class Address:
    country: str  # ISO 3166-1 alpha-2, e.g. "GB"
    postcode: str


@dataclass(frozen=True)
class Parcel:
    length_cm: float
    width_cm: float
    height_cm: float
    weight_kg: float

    @property
    def volume_cm3(self):
        return self.length_cm * self.width_cm * self.height_cm

    @property
    def longest_side_cm(self):
        return max(self.length_cm, self.width_cm, self.height_cm)
