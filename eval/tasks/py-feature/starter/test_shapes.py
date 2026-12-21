import unittest

import registry
from shapes import Rectangle


class ShapesTest(unittest.TestCase):
    def test_existing(self):
        self.assertEqual(registry.make("square", 3).area(), 9)

    def test_rectangle(self):
        r = registry.make("rectangle", 2, 3)
        self.assertIsInstance(r, Rectangle)
        self.assertEqual(r.area(), 6)
        self.assertEqual(r.perimeter(), 10)

    def test_rectangle_negative(self):
        with self.assertRaises(ValueError):
            Rectangle(-1, 2)
        with self.assertRaises(ValueError):
            Rectangle(1, -2)

    def test_unknown(self):
        with self.assertRaises(ValueError):
            registry.make("hexagon", 1)


if __name__ == "__main__":
    unittest.main()
