from dataclasses import dataclass


@dataclass(frozen=True)
class Venue:
    name: str
    city: str
    rows: int
    seats_per_row: int

    @property
    def capacity(self):
        return self.rows * self.seats_per_row


VENUES = {
    "ROYAL": Venue("The Royal", "Manchester", 24, 30),
    "QUAY": Venue("Quay Theatre", "Dublin", 18, 26),
}
