import unittest
from decimal import Decimal

from shipping import quote
from shipping.errors import InvalidParcel, NoService
from shipping.labels import label_lines
from shipping.address import make_address
from shipping.models import Parcel

SMALL = Parcel(30, 20, 10, 1.6)    # 6000 cm3: 1 kg volumetric on road, 1.2 kg on air
BULKY = Parcel(60, 40, 40, 3.0)    # 96000 cm3: 16 kg road, 19.2 kg air


class QuoteTest(unittest.TestCase):
    def test_domestic_standard(self):
        q = quote("GB", "sw1a 1aa", SMALL)
        self.assertEqual(q.zone, "domestic")
        self.assertEqual(q.chargeable_kg, 2.0)
        self.assertEqual(q.base, Decimal("5.60"))
        self.assertEqual(q.surcharges, [("fuel", Decimal("0.28"))])
        self.assertEqual(q.gross, Decimal("7.06"))

    def test_bulky_parcel_is_charged_by_volume(self):
        q = quote("GB", "M1 1AE", BULKY)
        self.assertEqual(q.chargeable_kg, 16.0)
        self.assertEqual(q.base, Decimal("16.00"))
        self.assertEqual(q.gross, Decimal("20.16"))

    def test_express_uses_air_divisor(self):
        q = quote("GB", "M1 1AE", BULKY, service="express")
        self.assertEqual(q.chargeable_kg, 19.5)
        self.assertEqual(q.base, Decimal("25.60"))
        self.assertEqual(q.gross, Decimal("34.40"))

    def test_highlands(self):
        q = quote("GB", "IV2 3PB", SMALL)
        self.assertEqual(q.gross, Decimal("14.86"))

    def test_isle_of_lewis(self):
        q = quote("GB", "HS1 2AB", SMALL)
        self.assertEqual(q.gross, Decimal("14.86"))

    def test_europe_is_zero_rated(self):
        q = quote("DE", "10115", SMALL)
        self.assertEqual(q.zone, "europe")
        self.assertEqual(q.vat, Decimal("0.00"))
        self.assertEqual(q.gross, Decimal("12.60"))

    def test_world_needs_international(self):
        with self.assertRaises(NoService):
            quote("US", "10001", SMALL)
        q = quote("US", "10001", SMALL, service="international")
        self.assertEqual(q.gross, Decimal("24.64"))

    def test_too_heavy(self):
        with self.assertRaises(InvalidParcel):
            quote("GB", "M1 1AE", Parcel(10, 10, 10, 31))

    def test_label(self):
        q = quote("GB", "HS1 2AB", SMALL)
        lines = label_lines("Morag Macleod", make_address("GB", "hs12ab"), q)
        self.assertEqual(lines, ["MORAG MACLEOD", "HS1 2AB  GB", "STANDARD  2 KG", "PAID £14.86"])


if __name__ == "__main__":
    unittest.main()
