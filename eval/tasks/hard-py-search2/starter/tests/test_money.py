import unittest
from decimal import Decimal

from boxoffice.currency import format_money
from boxoffice.money import money, percent_of
from boxoffice.pricing.vat import vat_included


class MoneyTest(unittest.TestCase):
    def test_money_rounds_half_up(self):
        self.assertEqual(money(Decimal("2.345")), Decimal("2.35"))
        self.assertEqual(money(1), Decimal("1.00"))

    def test_percent_of(self):
        self.assertEqual(money(percent_of(Decimal("52.00"), 20)), Decimal("10.40"))

    def test_format(self):
        self.assertEqual(format_money(Decimal("1234.5"), "EUR"), "€1,234.50")
        self.assertEqual(format_money(Decimal("-3"), "GBP"), "-£3.00")

    def test_vat_included(self):
        self.assertEqual(vat_included(Decimal("120.00"), "GB"), Decimal("20.00"))
        self.assertEqual(vat_included(Decimal("109.00"), "IE"), Decimal("9.00"))


if __name__ == "__main__":
    unittest.main()
