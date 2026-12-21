import unittest

from billing.invoice import Invoice
from billing.money import MoneyError, format_cents, percent_of


class MoneyTest(unittest.TestCase):
    def test_percent_of_rounds_half_up(self):
        self.assertEqual(percent_of(105, 10), 11)
        self.assertEqual(percent_of(104, 10), 10)
        self.assertEqual(percent_of(-105, 10), -11)

    def test_percent_of_refuses_floats(self):
        with self.assertRaises(MoneyError):
            percent_of(10.5, 10)

    def test_format(self):
        self.assertEqual(format_cents(123456), "£1234.56")
        self.assertEqual(format_cents(-5), "-£0.05")


class InvoiceTest(unittest.TestCase):
    def test_totals(self):
        inv = Invoice()
        inv.add("TEA-1", "Green tea", 450, 2)
        inv.add("MUG-1", "Mug", 799)
        self.assertEqual(inv.subtotal(), 1699)
        self.assertEqual(inv.vat(), 340)
        self.assertEqual(inv.total(), 2039)

    def test_bad_price(self):
        with self.assertRaises(MoneyError):
            Invoice().add("X", "x", 1.5)

    def test_render(self):
        inv = Invoice()
        inv.add("MUG-1", "Mug", 799)
        self.assertEqual(inv.render().splitlines()[-1], "Total £9.59")

    def test_discount_lowers_the_total(self):
        inv = Invoice()
        inv.add("KIT-1", "Starter kit", 1000)
        inv.apply_discount(10)
        self.assertEqual(inv.subtotal(), 900)
        self.assertEqual(inv.total(), 1080)


if __name__ == "__main__":
    unittest.main()
