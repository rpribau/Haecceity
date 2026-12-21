import unittest
from datetime import date
from decimal import Decimal

from boxoffice import make_basket, total
from boxoffice.reports.sales import discount_rate, takings_by_currency


class ReportsTest(unittest.TestCase):
    def test_takings(self):
        totals = [
            total(make_basket("GB", [("SHOW-EVENING", 2)], date(2026, 3, 1), code="EARLYBIRD")),
            total(make_basket("GB", [("PROGRAMME", 1)], date(2026, 3, 1))),
            total(make_basket("IE", [("SHOW-PREVIEW", 1)], date(2026, 3, 1))),
        ]
        self.assertEqual(takings_by_currency(totals), {"GBP": Decimal("59.70"), "EUR": Decimal("21.50")})
        self.assertEqual(discount_rate(totals), Decimal("0.142"))


if __name__ == "__main__":
    unittest.main()
