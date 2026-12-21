import unittest

from shipping import tracking


class TrackingTest(unittest.TestCase):
    def test_make_is_valid(self):
        for serial in (0, 1, 12345678, 99999999):
            self.assertTrue(tracking.is_valid(tracking.make("RX", serial)))

    def test_rejects_bad_check_digit(self):
        good = tracking.make("RX", 12345678)
        bad = good[:10] + str((int(good[10]) + 1) % 10) + good[11:]
        self.assertFalse(tracking.is_valid(bad))


if __name__ == "__main__":
    unittest.main()
