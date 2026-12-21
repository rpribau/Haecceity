import unittest
from datetime import date

from boxoffice.util.dates import parse_date, season_of
from boxoffice.util.text import initials, slug


class UtilTest(unittest.TestCase):
    def test_dates(self):
        self.assertEqual(parse_date("2026-03-01"), date(2026, 3, 1))
        self.assertEqual(parse_date("01/03/2026"), date(2026, 3, 1))
        self.assertEqual(season_of(date(2026, 10, 1)), "autumn")

    def test_text(self):
        self.assertEqual(slug("The Royal, Manchester"), "the-royal-manchester")
        self.assertEqual(initials("morag  macleod"), "MM")


if __name__ == "__main__":
    unittest.main()
