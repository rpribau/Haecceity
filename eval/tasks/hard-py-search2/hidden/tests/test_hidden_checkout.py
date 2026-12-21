"""Hidden check for hard-py-search2: copied in by the eval runner only after the agent has finished."""

import unittest
from datetime import date
from decimal import Decimal

from boxoffice import make_basket, total

MARCH_1 = date(2026, 3, 1)


def discount(region, items, on=MARCH_1, code="EARLYBIRD"):
    return total(make_basket(region, items, on, code=code)).discount


class HiddenCheckoutTest(unittest.TestCase):
    def test_dublin_matinee(self):
        self.assertEqual(discount("IE", [("SHOW-MATINEE", 2)]), Decimal("10.40"))

    def test_dublin_backstage_tour_gets_tour_code(self):
        self.assertEqual(discount("IE", [("TOUR-BACKSTAGE", 2)], code="TOURS10"), Decimal("2.80"))

    def test_earlybird_is_for_shows_only(self):
        self.assertEqual(discount("IE", [("TOUR-BACKSTAGE", 1)]), Decimal("0.00"))
        self.assertEqual(discount("IE", [("PROGRAMME", 1)]), Decimal("0.00"))

    def test_dublin_concession_matinee_does_not_stack(self):
        self.assertEqual(discount("IE", [("SHOW-MATINEE", 1, "senior"), ("SHOW-MATINEE", 1)]), Decimal("5.20"))

    def test_dublin_midterm_matinee_blackout(self):
        self.assertEqual(discount("IE", [("SHOW-MATINEE", 2)], on=date(2026, 2, 17)), Decimal("0.00"))
        self.assertEqual(discount("IE", [("SHOW-EVENING", 1)], on=date(2026, 2, 17)), Decimal("7.20"))

    def test_earlybird_ends_with_march(self):
        self.assertEqual(discount("IE", [("SHOW-MATINEE", 2)], on=date(2026, 4, 1)), Decimal("0.00"))
        self.assertEqual(discount("GB", [("SHOW-MATINEE", 2)], on=date(2026, 4, 1)), Decimal("0.00"))

    def test_other_shop_skus_still_resolve(self):
        self.assertEqual(discount("IE", [("SHOW-PREVIEW", 1), ("SHOW-EVENING", 1)]), Decimal("11.20"))
        self.assertEqual(discount("GB", [("SHOW-PREVIEW", 1)]), Decimal("3.60"))


if __name__ == "__main__":
    unittest.main()
