import unittest

from shipping import units
from shipping.rounding import money, round_up_to


class UnitsTest(unittest.TestCase):
    def test_round_trips(self):
        self.assertAlmostEqual(units.kg_to_lb(units.lb_to_kg(11.0)), 11.0)
        self.assertAlmostEqual(units.cm_to_in(units.in_to_cm(7.5)), 7.5)

    def test_round_up_to(self):
        self.assertEqual(round_up_to(2.1, 0.5), 2.5)
        self.assertEqual(round_up_to(2.5, 0.5), 2.5)
        self.assertEqual(round_up_to(0.3, 0.5), 0.5)

    def test_money(self):
        self.assertEqual(str(money("2.345")), "2.35")
        self.assertEqual(str(money(1)), "1.00")


if __name__ == "__main__":
    unittest.main()
