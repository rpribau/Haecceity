import unittest
from decimal import Decimal

from boxoffice.catalog import category_of, product_name, slot_of, unit_price
from boxoffice.catalog.schedule import performances_on
from boxoffice.catalog.skus import canonical_sku, regional_sku
from boxoffice.catalog.venues import VENUES
from boxoffice.errors import UnknownProduct


class CatalogTest(unittest.TestCase):
    def test_skus(self):
        self.assertEqual(regional_sku("show-evening", "-IE"), "SHOW-EVENING-IE")
        self.assertEqual(canonical_sku("SHOW-EVENING-IE"), "SHOW-EVENING")
        self.assertEqual(canonical_sku("show-preview"), "SHOW-PREVIEW")

    def test_lookup(self):
        self.assertEqual(category_of("SHOW-MATINEE"), "show")
        self.assertEqual(slot_of("SHOW-MATINEE"), "matinee")
        self.assertEqual(category_of("SHOW-EVENING-IE"), "show")
        self.assertEqual(category_of("GIFT-CARD"), "other")
        self.assertEqual(product_name("PROGRAMME"), "Programme")

    def test_prices(self):
        self.assertEqual(unit_price("GB", "SHOW-MATINEE"), Decimal("24.00"))
        self.assertEqual(unit_price("IE", "SHOW-MATINEE-IE"), Decimal("26.00"))
        with self.assertRaises(UnknownProduct):
            unit_price("GB", "SHOW-MATINEE-IE")

    def test_schedule_and_venues(self):
        from datetime import date

        self.assertEqual(len(performances_on(date(2026, 3, 1), "QUAY")), 2)
        self.assertEqual(VENUES["QUAY"].capacity, 468)


if __name__ == "__main__":
    unittest.main()
