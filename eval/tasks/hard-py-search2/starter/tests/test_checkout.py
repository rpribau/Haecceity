import unittest
from datetime import date
from decimal import Decimal

from boxoffice import make_basket, total
from boxoffice.checkout.receipt import receipt_lines
from boxoffice.errors import InvalidBasket

MARCH_1 = date(2026, 3, 1)


class CheckoutTest(unittest.TestCase):
    def test_manchester_evening_earlybird(self):
        t = total(make_basket("GB", [("SHOW-EVENING", 2)], MARCH_1, code="EARLYBIRD"))
        self.assertEqual((t.subtotal, t.discount, t.fee, t.total), (Decimal("64.00"), Decimal("12.80"), Decimal("1.25"), Decimal("52.45")))

    def test_manchester_matinee_earlybird(self):
        t = total(make_basket("GB", [("SHOW-MATINEE", 2)], MARCH_1, code="EARLYBIRD"))
        self.assertEqual(t.total, Decimal("39.65"))

    def test_manchester_senior_matinee(self):
        t = total(make_basket("GB", [("SHOW-MATINEE", 1, "senior")], MARCH_1, code="EARLYBIRD"))
        self.assertEqual((t.discount, t.total), (Decimal("0.00"), Decimal("19.25")))

    def test_dublin_evening_earlybird(self):
        t = total(make_basket("IE", [("SHOW-EVENING", 2)], MARCH_1, code="EARLYBIRD"))
        self.assertEqual((t.currency, t.discount, t.total), ("EUR", Decimal("14.40"), Decimal("59.10")))

    def test_dublin_matinee_earlybird(self):
        t = total(make_basket("IE", [("SHOW-MATINEE", 2)], MARCH_1, code="EARLYBIRD"))
        self.assertEqual((t.discount, t.total), (Decimal("10.40"), Decimal("43.10")))

    def test_no_code(self):
        t = total(make_basket("IE", [("SHOW-PREVIEW", 1), ("PROGRAMME", 1)], MARCH_1))
        self.assertEqual(t.total, Decimal("28.50"))
        self.assertEqual(t.vat, Decimal("2.35"))

    def test_basket_limits(self):
        with self.assertRaises(InvalidBasket):
            make_basket("GB", [("SHOW-EVENING", 11)], MARCH_1)
        with self.assertRaises(InvalidBasket):
            make_basket("GB", [("SHOW-EVENING", 0)], MARCH_1)

    def test_receipt(self):
        t = total(make_basket("GB", [("SHOW-EVENING", 2)], MARCH_1, code="EARLYBIRD"))
        self.assertEqual(receipt_lines(t), [
            "2 x Evening performance  £64.00",
            "Discount  -£12.80",
            "Booking fee  £1.25",
            "Total  £52.45 (incl. VAT £8.74)",
        ])


if __name__ == "__main__":
    unittest.main()
