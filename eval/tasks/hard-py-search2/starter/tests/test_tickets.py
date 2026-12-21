import unittest

from boxoffice.models import Line
from boxoffice.tickets import make_barcode, ticket_text, valid_barcode


class TicketsTest(unittest.TestCase):
    def test_barcode(self):
        code = make_barcode(42, 7)
        self.assertEqual(len(code), 11)
        self.assertTrue(valid_barcode(code))
        self.assertFalse(valid_barcode(code[:-1] + str((int(code[-1]) + 1) % 10)))

    def test_ticket_text(self):
        text = ticket_text("ROYAL", Line("SHOW-EVENING", 1), ("C", 12), "00000420071")
        self.assertEqual(text.splitlines(), ["THE ROYAL", "Evening performance", "ROW C SEAT 12", "00000420071"])


if __name__ == "__main__":
    unittest.main()
