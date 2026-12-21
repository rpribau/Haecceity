import unittest

from shipping.address import make_address, normalize_postcode, postcode_area
from shipping.errors import InvalidAddress


class AddressTest(unittest.TestCase):
    def test_normalize_uk(self):
        self.assertEqual(normalize_postcode("GB", "sw1a1aa"), "SW1A 1AA")
        self.assertEqual(normalize_postcode("GB", " m1   1ae "), "M1 1AE")
        with self.assertRaises(InvalidAddress):
            normalize_postcode("GB", "12345")

    def test_non_uk_kept(self):
        self.assertEqual(normalize_postcode("FR", "75001"), "75001")

    def test_area(self):
        self.assertEqual(postcode_area("IV2 3PB"), "IV")
        self.assertEqual(postcode_area("W1A 1AA"), "W")

    def test_unknown_country(self):
        with self.assertRaises(InvalidAddress):
            make_address("XX", "1")


if __name__ == "__main__":
    unittest.main()
