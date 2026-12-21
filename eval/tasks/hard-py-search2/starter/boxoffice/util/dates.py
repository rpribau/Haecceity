from datetime import date


def parse_date(text):
    """parse_date("2026-03-01") == date(2026, 3, 1); also accepts "01/03/2026"."""
    text = text.strip()
    if "/" in text:
        d, m, y = (int(x) for x in text.split("/"))
        return date(y, m, d)
    return date.fromisoformat(text)


def season_of(day):
    return "spring" if day.month <= 6 else "autumn"
