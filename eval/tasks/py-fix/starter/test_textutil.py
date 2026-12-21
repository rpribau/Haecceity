import unittest

from textutil import slugify, truncate


class TextUtilTest(unittest.TestCase):
    def test_slugify(self):
        self.assertEqual(slugify("Hello, World!"), "hello-world")
        self.assertEqual(slugify("  Rust 2024 Edition "), "rust-2024-edition")
        self.assertEqual(slugify(""), "")

    def test_truncate(self):
        self.assertEqual(truncate("short", 10), "short")
        self.assertEqual(truncate("abcdefghij", 10), "abcdefghij")
        self.assertEqual(truncate("abcdefghijk", 10), "abcdefg...")
        self.assertEqual(len(truncate("x" * 50, 8)), 8)


if __name__ == "__main__":
    unittest.main()
