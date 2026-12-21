import unittest

from shipping.models import Address
from shipping.zones import DOMESTIC, EUROPE, WORLD, is_remote, zone_for

HOME = Address("GB", "M1 1AE")


class ZonesTest(unittest.TestCase):
    def test_zone_for(self):
        self.assertEqual(zone_for(HOME, Address("GB", "SW1A 1AA")), DOMESTIC)
        self.assertEqual(zone_for(HOME, Address("DE", "10115")), EUROPE)
        self.assertEqual(zone_for(HOME, Address("US", "10001")), WORLD)

    def test_remote_highlands_and_shetland(self):
        self.assertTrue(is_remote(Address("GB", "IV2 3PB")))
        self.assertTrue(is_remote(Address("GB", "ZE1 0AA")))
        self.assertTrue(is_remote(Address("GB", "BT1 1AA")))

    def test_not_remote(self):
        self.assertFalse(is_remote(Address("GB", "M1 1AE")))
        self.assertFalse(is_remote(Address("IE", "IV")))


if __name__ == "__main__":
    unittest.main()
