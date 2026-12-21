from dataclasses import dataclass
from datetime import date, time


@dataclass(frozen=True)
class Performance:
    venue: str
    day: date
    starts: time
    slot: str


SEASON = (
    Performance("ROYAL", date(2026, 3, 1), time(14, 30), "matinee"),
    Performance("ROYAL", date(2026, 3, 1), time(19, 30), "evening"),
    Performance("QUAY", date(2026, 3, 1), time(14, 0), "matinee"),
    Performance("QUAY", date(2026, 3, 1), time(19, 45), "evening"),
    Performance("QUAY", date(2026, 3, 2), time(19, 45), "evening"),
)


def performances_on(day, venue=None):
    return [p for p in SEASON if p.day == day and (venue is None or p.venue == venue)]
