import unittest
from datetime import date
from decimal import Decimal

from boxoffice.errors import UnknownCode
from boxoffice.models import Line
from boxoffice.promo.blackout import blacked_out
from boxoffice.promo.codes import find_code
from boxoffice.promo.eligibility import is_eligible
from boxoffice.promo.stacking import stacks
from boxoffice.promo.validity import is_valid_for


class PromoTest(unittest.TestCase):
    def test_find_code(self):
        self.assertEqual(find_code(" earlybird ").percent, Decimal("20"))
        with self.assertRaises(UnknownCode):
            find_code("HALFPRICE")

    def test_validity(self):
        code = find_code("EARLYBIRD")
        self.assertTrue(is_valid_for(code, "IE", date(2026, 3, 31)))
        self.assertFalse(is_valid_for(code, "IE", date(2026, 4, 1)))
        self.assertFalse(is_valid_for(find_code("FRIENDS"), "IE", date(2026, 3, 1)))

    def test_eligibility(self):
        code = find_code("EARLYBIRD")
        self.assertTrue(is_eligible(code, Line("SHOW-MATINEE", 1)))
        self.assertTrue(is_eligible(code, Line("SHOW-EVENING-IE", 1)))
        self.assertFalse(is_eligible(code, Line("TOUR-BACKSTAGE", 1)))

    def test_concession_matinees_do_not_stack(self):
        self.assertFalse(stacks(Line("SHOW-MATINEE", 1, "senior")))
        self.assertTrue(stacks(Line("SHOW-MATINEE", 1)))
        self.assertTrue(stacks(Line("SHOW-EVENING", 1, "senior")))

    def test_blackout(self):
        self.assertTrue(blacked_out("GB", "SHOW-MATINEE", date(2026, 2, 17)))
        self.assertFalse(blacked_out("GB", "SHOW-EVENING", date(2026, 2, 17)))
        self.assertFalse(blacked_out("GB", "SHOW-MATINEE", date(2026, 3, 1)))


if __name__ == "__main__":
    unittest.main()
