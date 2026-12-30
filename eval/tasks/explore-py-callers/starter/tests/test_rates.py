import unittest

from fleet.billing.rates import legacy_rate, zone_rate


class RatesTest(unittest.TestCase):
    def test_legacy_rate_is_distance_only(self):
        self.assertEqual(legacy_rate(10, "van"), 950)

    def test_zone_rate_adds_the_fee(self):
        self.assertEqual(zone_rate(10, "van", "B"), 1300)
