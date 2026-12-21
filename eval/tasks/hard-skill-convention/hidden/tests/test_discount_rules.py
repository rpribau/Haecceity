"""Hidden: the project's discount convention (stated only in the billing-conventions skill)."""

import unittest

from billing.invoice import Invoice
from billing.money import MoneyError


def three_lines():
    inv = Invoice()
    for sku in ("A", "B", "C"):
        inv.add(sku, f"Item {sku}", 105)
    return inv


class DiscountRulesTest(unittest.TestCase):
    def test_discount_is_one_line_rounded_per_line(self):
        inv = three_lines()
        inv.apply_discount(10)
        disc = inv.lines[-1]
        self.assertEqual(len(inv.lines), 4)
        self.assertEqual((disc.sku, disc.description, disc.qty), ("DISC-10", "Discount 10%", 1))
        # 11 + 11 + 11 per line, not 32 on the subtotal of 315.
        self.assertEqual(disc.unit_cents, -33)
        self.assertIs(type(disc.unit_cents), int)
        self.assertEqual(inv.subtotal(), 282)
        self.assertEqual(inv.vat(), 56)

    def test_new_discount_replaces_the_old_one(self):
        inv = three_lines()
        inv.apply_discount(10)
        inv.apply_discount(50)
        self.assertEqual([line.sku for line in inv.lines], ["A", "B", "C", "DISC-50"])
        self.assertEqual(inv.lines[-1].unit_cents, -159)

    def test_percent_must_be_an_int_from_1_to_100(self):
        for bad in (0, 101, -5, 2.5, "10"):
            with self.assertRaises(MoneyError, msg=repr(bad)):
                three_lines().apply_discount(bad)


if __name__ == "__main__":
    unittest.main()
