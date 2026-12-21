import unittest

from boxoffice.errors import SoldOut
from boxoffice.seating import SeatPlan, best_block


class SeatingTest(unittest.TestCase):
    def test_best_block_is_central_front(self):
        plan = SeatPlan(3, 10)
        self.assertEqual(best_block(plan, 2), [("A", 5), ("A", 6)])

    def test_skips_taken(self):
        plan = SeatPlan(2, 4)
        plan.take([("A", 2), ("A", 3)])
        self.assertEqual(best_block(plan, 2), [("B", 2), ("B", 3)])
        self.assertEqual(plan.free_in_row("A"), [1, 4])

    def test_sold_out(self):
        plan = SeatPlan(1, 3)
        plan.take([("A", 2)])
        with self.assertRaises(SoldOut):
            best_block(plan, 2)


if __name__ == "__main__":
    unittest.main()
